//! Saving and crash recovery against a real file system.

use editor_text::{Document, Edit, EditKind, Error, Pending, Recovery, SaveOptions};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
use tempfile::TempDir;

struct Place {
    dir: TempDir,
    recovery: Recovery,
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let recovery = Recovery::open(dir.path().join("recovery")).unwrap();
        Self { dir, recovery }
    }

    fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::write(&path, content).unwrap();
        path
    }

    fn open(&self, path: &Path) -> Document {
        Document::open(path, &self.recovery).unwrap()
    }

    /// Takes the only journal, waiting for the background thread to let go of it.
    fn crashed(&self) -> Pending {
        let limit = Instant::now() + Duration::from_secs(10);
        loop {
            let mut pending = self.recovery.pending().unwrap();
            if let Some(found) = pending.pop() {
                assert!(pending.is_empty());
                return found;
            }
            assert!(Instant::now() < limit, "no journal appeared");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn insert(document: &mut Document, at: usize, text: &str) {
    document.edit(vec![Edit::new(at..at, text)], EditKind::Step).unwrap();
}

fn content(document: &Document) -> String {
    document.text().string(0..document.text().len()).unwrap()
}

fn large() -> String {
    (0..600_000).map(|n| format!("{n:09}\n")).collect()
}

fn overwrite() -> SaveOptions {
    SaveOptions { overwrite: true, ..Default::default() }
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> =
        fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn untouched_bytes_are_kept() {
    let place = Place::new();
    let path = place.file("mixed", b"\xEF\xBB\xBFone\r\ntwo\n\xFF\x80 bad\r\n");
    let mut document = place.open(&path);
    assert_eq!(document.line_ending().unwrap(), "\r\n");
    assert_eq!(document.text().line(0).unwrap(), "one");
    assert_eq!(document.text().line(2).unwrap(), "\u{FFFD}\u{FFFD} bad");
    insert(&mut document, 0, "!");
    document.save(SaveOptions::default()).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBF!one\r\ntwo\n\xFF\x80 bad\r\n");
}

#[test]
fn undo_back_to_the_saved_text_is_not_a_change() {
    let place = Place::new();
    let mut document = place.open(&place.file("a", "text"));
    insert(&mut document, 0, "1");
    document.save(SaveOptions::default()).unwrap();
    assert!(!document.has_unsaved_changes());
    insert(&mut document, 0, "2");
    document.undo().unwrap();
    assert!(!document.has_unsaved_changes());
    document.undo().unwrap();
    assert!(document.has_unsaved_changes());
}

#[test]
fn changes_by_other_programs_are_not_overwritten() {
    let place = Place::new();
    let path = place.file("a", "text");
    let mut document = place.open(&path);
    insert(&mut document, 0, "my ");
    // Same content, new time: no conflict.
    let later = std::time::SystemTime::now() + Duration::from_secs(5);
    fs::File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
    document.save(SaveOptions::default()).unwrap();

    insert(&mut document, 0, "again ");
    fs::write(&path, "theirs").unwrap();
    assert!(matches!(document.save(SaveOptions::default()), Err(Error::ChangedOnDisk)));
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs");
    assert!(document.has_unsaved_changes());
    document.save(overwrite()).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "again my text");
    assert_eq!(names(place.dir.path()), ["a", "recovery"]);
}

#[test]
fn new_document_needs_a_free_path() {
    let place = Place::new();
    let taken = place.file("taken", "theirs");
    let mut document = Document::new(&place.recovery);
    insert(&mut document, 0, "mine");
    assert!(matches!(document.save(SaveOptions::default()), Err(Error::NoPath)));
    let options = SaveOptions { path: Some(taken.clone()), overwrite: false };
    assert!(matches!(document.save(options), Err(Error::AlreadyExists)));
    let free = place.dir.path().join("free");
    document.save(SaveOptions { path: Some(free.clone()), overwrite: false }).unwrap();
    assert_eq!(document.path(), Some(free.as_path()));
    assert_eq!(fs::read_to_string(free).unwrap(), "mine");
    assert_eq!(fs::read_to_string(taken).unwrap(), "theirs");
}

#[test]
fn refuses_what_it_cannot_edit() {
    let place = Place::new();
    let utf16 = place.file("utf16", b"\xFF\xFEa\0");
    assert!(matches!(Document::open(utf16, &place.recovery), Err(Error::UnsupportedEncoding)));
    assert!(matches!(Document::open(place.dir.path(), &place.recovery), Err(Error::NotAFile)));
}

#[test]
fn large_file_changed_in_place_is_an_error_not_wrong_text() {
    let place = Place::new();
    let path = place.file("large", large());
    let document = place.open(&path);
    assert_eq!(document.text().line(0).unwrap(), "000000000");
    fs::write(&path, large().replace('9', "8")).unwrap();
    assert!(matches!(document.text().line(300_009), Err(Error::SourceChanged)));
}

#[cfg(unix)]
#[test]
fn links_and_permissions_survive_saving() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    let place = Place::new();
    let real = place.file("real", "text");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o750)).unwrap();
    let link = place.dir.path().join("link");
    symlink(&real, &link).unwrap();
    let mut document = place.open(&link);
    insert(&mut document, 0, "1");
    document.save(SaveOptions::default()).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&real).unwrap(), "1text");
    assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o750);

    // A large file with a second name is overwritten in place, and what the editor
    // still needs from the old content stays readable.
    let path = place.file("large", large());
    let twin = place.dir.path().join("twin");
    fs::hard_link(&path, &twin).unwrap();
    let mut document = place.open(&path);
    document.edit(vec![Edit::new(10..5_000_000, "")], EditKind::Step).unwrap();
    document.save(SaveOptions::default()).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().nlink(), 2);
    assert_eq!(fs::read(&twin).unwrap().len(), 1_000_010);
    document.undo().unwrap();
    assert!(content(&document) == large());
    document.save(SaveOptions::default()).unwrap();
    assert!(fs::read_to_string(&twin).unwrap() == large());
}

#[cfg(unix)]
#[test]
fn read_only_files_are_respected() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new();
    let path = place.file("locked", "text");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    if fs::File::options().write(true).open(&path).is_ok() {
        return; // Running as root, where nothing is read-only.
    }
    let mut document = place.open(&path);
    insert(&mut document, 0, "1");
    assert!(matches!(document.save(overwrite()), Err(Error::Io(_))));
    assert_eq!(fs::read_to_string(&path).unwrap(), "text");
}

#[test]
fn unsaved_work_comes_back_with_undo() {
    for text in ["base".to_string(), large()] {
        let place = Place::new();
        let path = place.file("a", &text);
        let mut document = place.open(&path);
        insert(&mut document, 0, "one ");
        insert(&mut document, 4, "two ");
        document.undo().unwrap();
        insert(&mut document, 4, "three ");
        let expected = content(&document);
        assert!(place.recovery.pending().unwrap().is_empty(), "in use, so not offered");
        drop(document);

        let pending = place.crashed();
        assert_eq!(pending.original.as_deref(), Some(path.as_path()));
        let restored = Document::restore(pending, &place.recovery).unwrap();
        assert!(!restored.changed_on_disk);
        let mut document = restored.document;
        assert!(content(&document) == expected);
        document.undo().unwrap();
        // A crash right after recovery is covered too.
        drop(document);
        let mut document = Document::restore(place.crashed(), &place.recovery).unwrap().document;
        assert!(content(&document) == format!("one {text}"));
        document.save(SaveOptions::default()).unwrap();
        drop(document);
        assert!(place.recovery.pending().unwrap().is_empty());
        assert!(fs::read_to_string(&path).unwrap() == format!("one {text}"));
    }
}

#[test]
fn recovery_when_the_file_changed_meanwhile() {
    let place = Place::new();
    let path = place.file("a", "base");
    let mut document = place.open(&path);
    insert(&mut document, 0, "my ");
    drop(document);
    fs::write(&path, "theirs").unwrap();
    let restored = Document::restore(place.crashed(), &place.recovery).unwrap();
    assert!(restored.changed_on_disk);
    let mut document = restored.document;
    assert_eq!(content(&document), "my base");
    assert!(matches!(document.save(SaveOptions::default()), Err(Error::ChangedOnDisk)));
    document.undo().unwrap();
    assert!(document.has_unsaved_changes(), "the old text is no longer in the file");
    document.discard();
}

#[test]
fn untitled_document_is_recovered() {
    let place = Place::new();
    let mut document = Document::new(&place.recovery);
    insert(&mut document, 0, "note");
    drop(document);
    let pending = place.crashed();
    assert!(pending.original.is_none());
    let document = Document::restore(pending, &place.recovery).unwrap().document;
    assert_eq!((content(&document).as_str(), document.path()), ("note", None));
    document.discard();
}

#[test]
fn editing_during_a_save() {
    let place = Place::new();
    let path = place.file("a", "base");
    let mut document = place.open(&path);
    insert(&mut document, 0, "1 ");
    let job = document.start_save(SaveOptions::default()).unwrap();
    assert!(matches!(document.start_save(SaveOptions::default()), Err(Error::SaveInProgress)));
    insert(&mut document, 0, "2 ");
    let outcome = std::thread::spawn(|| job.run()).join().unwrap();
    document.finish_save(outcome).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "1 base");
    assert!(document.has_unsaved_changes());
    drop(document);
    let restored = Document::restore(place.crashed(), &place.recovery).unwrap();
    assert!(!restored.changed_on_disk);
    assert_eq!(content(&restored.document), "2 1 base");
    restored.document.discard();
}

#[test]
fn crash_between_saving_and_noting_it() {
    for (text, later) in [("base".into(), true), ("base".into(), false), (large(), true)] {
        let place = Place::new();
        let path = place.file("a", &text);
        let mut document = place.open(&path);
        insert(&mut document, 0, "1 ");
        let job = document.start_save(SaveOptions::default()).unwrap();
        let _ = job.run();
        if later {
            insert(&mut document, 0, "2 ");
        }
        let expected = content(&document);
        drop(document);
        let restored = Document::restore(place.crashed(), &place.recovery).unwrap();
        assert!(!restored.changed_on_disk);
        assert!(content(&restored.document) == expected);
        assert_eq!(restored.document.has_unsaved_changes(), later);
        restored.document.discard();
    }
}

#[test]
fn crash_while_a_large_file_is_overwritten_in_place() {
    let place = Place::new();
    let path = place.file("a", large());
    let mut document = place.open(&path);
    insert(&mut document, 0, "1 ");
    let _ = document.start_save(SaveOptions::default()).unwrap().run();
    let expected = content(&document);
    drop(document);
    let pending = place.crashed();
    let recovery_dir = place.dir.path().join("recovery");
    let journal = names(&recovery_dir).pop().unwrap();
    // Recreate the state halfway: a complete copy, and a cut-off file.
    fs::write(recovery_dir.join(journal).with_extension("full"), &expected).unwrap();
    fs::write(&path, &expected[..1000]).unwrap();
    let restored = Document::restore(pending, &place.recovery).unwrap();
    assert!(restored.changed_on_disk);
    let mut document = restored.document;
    assert!(content(&document) == expected);
    // The new journal must not depend on the damaged file either.
    drop(document);
    document = Document::restore(place.crashed(), &place.recovery).unwrap().document;
    assert!(content(&document) == expected);
    document.save(overwrite()).unwrap();
    assert!(fs::read_to_string(&path).unwrap() == expected);
}

#[test]
fn journal_cut_at_any_byte_gives_an_earlier_text() {
    let place = Place::new();
    let mut document = Document::new(&place.recovery);
    let mut states = vec![String::new()];
    for word in ["alpha ", "beta ", "gamma "] {
        let end = document.text().len();
        insert(&mut document, end, word);
        states.push(content(&document));
    }
    drop(document);
    drop(place.crashed());
    let dir = place.dir.path().join("recovery");
    let journal = fs::read(dir.join(&names(&dir)[0])).unwrap();

    let mut seen = Vec::new();
    for cut in 0..=journal.len() {
        let place = Place::new();
        fs::write(place.dir.path().join("recovery/old.journal"), &journal[..cut]).unwrap();
        match Document::restore(place.crashed(), &place.recovery) {
            Ok(restored) => {
                seen.push(content(&restored.document));
                restored.document.discard();
            }
            // The first part is written completely before the journal gets its name.
            Err(e) => assert!(matches!(e, Error::BadJournal) && seen.is_empty()),
        }
    }
    seen.dedup();
    assert_eq!(seen, states);
}

#[test]
fn journal_problems_are_reported_and_retried() {
    let place = Place::new();
    let dir = place.dir.path().join("recovery");
    fs::remove_dir(&dir).unwrap();
    let mut document = Document::new(&place.recovery);
    insert(&mut document, 0, "a");
    assert!(!document.flush_recovery());
    assert!(place.recovery.problem().is_some());
    insert(&mut document, 1, "b");
    fs::create_dir(&dir).unwrap();
    assert!(document.flush_recovery());
    assert!(place.recovery.problem().is_none());
    drop(document);
    let document = Document::restore(place.crashed(), &place.recovery).unwrap().document;
    assert_eq!(content(&document), "ab");
    document.discard();
}

/// Kills a real process while it types, many times over. Not a test by itself: the
/// test below starts it as a separate process.
#[test]
fn typing_process() {
    let Ok(dir) = std::env::var("TYPING_PROCESS") else { return };
    let dir = PathBuf::from(dir);
    let recovery = Recovery::open(dir.join("recovery")).unwrap();
    let mut document = Document::open(dir.join("a"), &recovery).unwrap();
    for n in 1.. {
        let end = document.text().len();
        insert(&mut document, end, &format!("{n}\n"));
        if n % 50 == 0 {
            document.save(SaveOptions::default()).unwrap();
        } else if n % 7 == 0 {
            assert!(document.flush_recovery());
            fs::write(dir.join("safe.tmp"), n.to_string()).unwrap();
            fs::rename(dir.join("safe.tmp"), dir.join("safe")).unwrap();
        }
    }
}

#[test]
fn killed_process_loses_nothing_confirmed() {
    let mut recovered = 0;
    for round in 0..25 {
        let place = Place::new();
        let path = place.file("a", "");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["typing_process", "--exact"])
            .env("TYPING_PROCESS", place.dir.path())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let limit = Instant::now() + Duration::from_secs(20);
        while !place.dir.path().join("safe").exists() && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(round * 7));
        child.kill().unwrap();
        child.wait().unwrap();

        let safe: usize = fs::read_to_string(place.dir.path().join("safe")).unwrap().parse().unwrap();
        let document = match place.recovery.pending().unwrap().pop() {
            Some(pending) => {
                recovered += 1;
                let restored = Document::restore(pending, &place.recovery).unwrap();
                assert!(!restored.changed_on_disk);
                restored.document
            }
            None => place.open(&path),
        };
        let text = content(&document);
        let last = text.lines().count();
        assert!(last >= safe, "round {round}: {last} lines, but {safe} were confirmed");
        assert_eq!(text, (1..=last).map(|n| format!("{n}\n")).collect::<String>());
        document.discard();
    }
    assert!(recovered > 0);
}

#[test]
fn a_document_can_start_with_text() {
    let dir = tempfile::tempdir().unwrap();
    let recovery = Recovery::open(dir.path()).unwrap();
    let document = Document::with_text("one\ntwo", &recovery);
    assert_eq!(document.text().line(1).unwrap(), "two");
    assert!(document.path().is_none() && !document.has_unsaved_changes());
}
