//! A buffer tied to a file: opening, saving without data loss, and recovery.

use crate::{
    Applied, Buffer, Change, Edit, EditKind, Error, Pending, Recovery, Result, Text,
    journal::{self, Base, Hashing, Op, Reader, Record, sync_dir},
    source::{BLOCK, FileSource, IN_MEMORY, Identity, count_newlines},
};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Quick check for changes; the identity decides when it differs.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(meta: &Metadata) -> Self {
        Self { len: meta.len(), modified: meta.modified().ok() }
    }
}

/// The file as we last read or wrote it.
#[derive(Clone)]
struct Disk {
    path: PathBuf,
    /// `None` when the file is known to hold something else.
    stamp: Option<Stamp>,
    identity: Identity,
}

struct Loaded {
    text: Text,
    bom: bool,
    stamp: Stamp,
    identity: Identity,
    source: Option<Arc<FileSource>>,
}

fn load(path: &Path) -> Result<Loaded> {
    // Checked before opening, because opening a pipe can wait forever.
    if !fs::metadata(path)?.is_file() {
        return Err(Error::NotAFile);
    }
    let mut file = File::open(path)?;
    let stamp = Stamp::of(&file.metadata()?);
    let large = stamp.len > IN_MEMORY as u64;
    let mut data = Vec::with_capacity(if large { 0 } else { stamp.len as usize });
    let (mut checksums, mut newlines) = (Vec::new(), Vec::new());
    let (mut whole, mut len) = (crc32fast::Hasher::new(), 0);
    let mut block = Vec::with_capacity(BLOCK);
    let mut bom = false;
    loop {
        block.clear();
        (&mut file).take(BLOCK as u64).read_to_end(&mut block)?;
        if len == 0 {
            if block.starts_with(b"\xFF\xFE") || block.starts_with(b"\xFE\xFF") {
                return Err(Error::UnsupportedEncoding);
            }
            bom = block.starts_with(BOM);
        }
        if block.is_empty() {
            break;
        }
        let mut hash = crc32fast::Hasher::new();
        hash.update(&block);
        whole.combine(&hash);
        if large {
            checksums.push(hash.finalize());
            newlines.push(count_newlines(&block));
        } else {
            data.extend_from_slice(&block);
        }
        len += block.len();
        if block.len() < BLOCK {
            break;
        }
    }
    let identity = Identity { len: len as u64, crc: whole.finalize() };
    let skip = if bom { BOM.len() } else { 0 };
    let (text, source) = if large {
        let source = Arc::new(FileSource::new(file, checksums, len));
        (Text::from_file(source.clone(), len, skip, &newlines), Some(source))
    } else {
        (Text::from_shared(data.into(), skip), None)
    };
    Ok(Loaded { text, bom, stamp, identity, source })
}

/// Identity of a file on disk, or `None` if there is no file.
fn identity_of(path: &Path) -> Result<Option<Identity>> {
    let mut file = match File::open(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        file => file?,
    };
    let mut hashing = Hashing { inner: io::sink(), hash: crc32fast::Hasher::new() };
    let len = io::copy(&mut file, &mut hashing)?;
    Ok(Some(Identity { len, crc: hashing.hash.finalize() }))
}

/// An open file, or a new document that has none yet.
///
/// Dropping a document with unsaved changes keeps its journal, exactly like a crash.
/// Call [`Document::discard`] when the user chooses not to save.
pub struct Document {
    buffer: Buffer,
    recovery: Recovery,
    id: u64,
    disk: Option<Disk>,
    bom: bool,
    source: Option<Arc<FileSource>>,
    saved_state: Option<u64>,
    saved_text: Text,
    journaling: bool,
    /// Edits made since a save started, while it runs.
    saving: Option<Vec<Vec<Change>>>,
}

/// Result of [`Document::restore`].
pub struct Restored {
    pub document: Document,
    /// The file changed after the crash. Saving will report [`Error::ChangedOnDisk`]
    /// unless told to overwrite, so the user can compare first.
    pub changed_on_disk: bool,
}

#[derive(Clone, Default)]
pub struct SaveOptions {
    /// Save under this path; `None` keeps the current one.
    pub path: Option<PathBuf>,
    /// Replace the target even if another program changed it, or if it exists.
    pub overwrite: bool,
}

impl Document {
    pub fn new(recovery: &Recovery) -> Self {
        Self::build(recovery, Text::default(), None, false, None)
    }

    /// A document without a file that starts with this text and counts as unchanged.
    pub fn with_text(text: &str, recovery: &Recovery) -> Self {
        Self::build(recovery, Text::from_bytes(text.as_bytes()), None, false, None)
    }

    pub fn open(path: impl AsRef<Path>, recovery: &Recovery) -> Result<Self> {
        let path = std::path::absolute(path)?;
        let Loaded { text, bom, stamp, identity, source } = load(&path)?;
        let disk = Disk { path, stamp: Some(stamp), identity };
        Ok(Self::build(recovery, text, Some(disk), bom, source))
    }

    fn build(
        recovery: &Recovery,
        text: Text,
        disk: Option<Disk>,
        bom: bool,
        source: Option<Arc<FileSource>>,
    ) -> Self {
        Self {
            buffer: Buffer::new(text.clone()),
            recovery: recovery.clone(),
            id: recovery.new_id(),
            disk,
            bom,
            source,
            saved_state: Some(0),
            saved_text: text,
            journaling: false,
            saving: None,
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.disk.as_ref().map(|d| d.path.as_path())
    }

    pub fn text(&self) -> &Text {
        self.buffer.text()
    }

    pub fn revision(&self) -> u64 {
        self.buffer.revision()
    }

    /// Names the current content. A new edit gives a new name, and undo and redo return
    /// to earlier ones, so cursors can be remembered for each.
    pub fn content_id(&self) -> u64 {
        self.buffer.state()
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.saved_state != Some(self.buffer.state())
    }

    /// What the Enter key should insert: the ending of the first line, or `\n`.
    pub fn line_ending(&self) -> Result<&'static str> {
        let text = self.text();
        if text.line_count() > 1 {
            let end = text.line_range(0)?.end;
            if text.bytes(end..end + 1)? == b"\r" {
                return Ok("\r\n");
            }
        }
        Ok("\n")
    }

    /// See [`Buffer::edit`].
    pub fn edit(&mut self, edits: Vec<Edit>, kind: EditKind) -> Result<Applied> {
        let applied = self.buffer.edit(edits, kind)?;
        self.record(&applied);
        Ok(applied)
    }

    /// See [`Buffer::end_undo_step`].
    pub fn end_undo_step(&mut self) {
        self.buffer.end_undo_step();
    }

    pub fn undo(&mut self) -> Result<Option<Applied>> {
        let applied = self.buffer.undo()?;
        applied.iter().for_each(|a| self.record(a));
        Ok(applied)
    }

    pub fn redo(&mut self) -> Result<Option<Applied>> {
        let applied = self.buffer.redo()?;
        applied.iter().for_each(|a| self.record(a));
        Ok(applied)
    }

    fn record(&mut self, applied: &Applied) {
        if applied.changes.is_empty() {
            return;
        }
        if let Some(edits) = &mut self.saving {
            edits.push(applied.changes.clone());
        }
        if self.journaling {
            self.recovery.send(self.id, Op::Edit(applied.changes.clone()));
        } else {
            self.begin_journal(vec![applied.changes.clone()]);
        }
    }

    fn begin_journal(&mut self, edits: Vec<Vec<Change>>) {
        // A large base is read from the file again, unless the file no longer has it.
        let on_disk = self.disk.as_ref().is_some_and(|d| d.stamp.is_some());
        let embed = !on_disk || self.saved_text.len() <= IN_MEMORY;
        let base = Base {
            path: self.path().map(Path::to_path_buf),
            bom: self.bom,
            disk: self.disk.as_ref().map(|d| d.identity),
            text: embed.then(|| self.saved_text.clone()),
        };
        self.recovery.send(self.id, Op::Begin(base, edits));
        self.journaling = true;
    }

    /// Saves and waits. An interface should use [`Document::start_save`], because a
    /// slow disk can take seconds.
    pub fn save(&mut self, options: SaveOptions) -> Result<()> {
        let outcome = self.start_save(options)?.run();
        self.finish_save(outcome)
    }

    /// Prepares a save of the current text. Run the job on any thread, then pass its
    /// outcome to [`Document::finish_save`]. Editing can continue meanwhile.
    pub fn start_save(&mut self, options: SaveOptions) -> Result<SaveJob> {
        if self.saving.is_some() {
            return Err(Error::SaveInProgress);
        }
        let path = match options.path {
            Some(path) => std::path::absolute(path)?,
            None => self.path().ok_or(Error::NoPath)?.to_path_buf(),
        };
        self.buffer.end_undo_step();
        self.saving = Some(Vec::new());
        Ok(SaveJob {
            known: self.disk.clone().filter(|d| d.path == path),
            path,
            overwrite: options.overwrite,
            text: self.text().clone(),
            state: self.buffer.state(),
            bom: self.bom,
            source: self.source.clone(),
            journal: self.journaling.then_some(self.id),
            full_copy: self.recovery.full_copy(self.id),
            recovery: self.recovery.clone(),
        })
    }

    /// On an error the document still has its unsaved changes and its old path.
    pub fn finish_save(&mut self, outcome: SaveOutcome) -> Result<()> {
        let later = self.saving.take().unwrap_or_default();
        self.disk = Some(outcome.result?);
        self.saved_state = Some(outcome.state);
        self.saved_text = outcome.text;
        if later.is_empty() {
            self.recovery.send(self.id, Op::Remove);
            self.journaling = false;
        } else {
            self.begin_journal(later);
        }
        Ok(())
    }

    /// Closes the document and deletes its unsaved changes.
    pub fn discard(mut self) {
        self.saved_state = Some(self.buffer.state());
    }

    /// Waits until all edits so far would survive a power cut. False if the journal
    /// cannot be written; see [`Recovery::problem`].
    pub fn flush_recovery(&self) -> bool {
        self.recovery.sync(self.id)
    }

    /// Reopens a document with the unsaved work from a crash, including its undo
    /// steps. The old journal is deleted only once a new one is safely written.
    pub fn restore(mut pending: Pending, recovery: &Recovery) -> Result<Restored> {
        let mut reader = Reader::new(&mut pending.file)?;
        let head = reader.head()?;
        let embedded = reader.base(&head)?;
        let records = reader.records()?;
        // The last time the file was about to be saved with exactly this content.
        let saved_at = |id: Identity| {
            records.iter().rposition(|r| matches!(r, Record::Intent(i) if *i == id)).map(|n| n + 1)
        };
        let current = match &head.path {
            Some(path) => identity_of(path)?,
            None => None,
        };

        let full_copy = pending.journal.with_extension("full");
        let (loaded, from, changed) = if let Some(from) = current.and_then(saved_at) {
            // The crash came just after a save.
            (None, from, false)
        } else if embedded.is_some() || (current.is_some() && current == head.disk) {
            (None, 0, head.path.is_some() && current != head.disk)
        } else {
            // The crash came while a large file was being overwritten in place.
            let from = identity_of(&full_copy)?.and_then(saved_at).ok_or(Error::RecoveryBaseChanged)?;
            (Some(load(&full_copy)?), from, true)
        };

        let mut document = match (loaded, embedded, &head.path) {
            (Some(full), _, Some(path)) => {
                let disk = Disk { path: path.clone(), stamp: None, identity: full.identity };
                Self::build(recovery, full.text, Some(disk), full.bom, full.source)
            }
            (None, Some(text), path) if from == 0 => {
                let stamp = match path {
                    Some(path) if !changed => Some(Stamp::of(&fs::metadata(path)?)),
                    _ => None,
                };
                let disk = path.clone().zip(head.disk);
                let disk = disk.map(|(path, identity)| Disk { path, stamp, identity });
                Self::build(recovery, text, disk, head.bom, None)
            }
            (_, _, Some(path)) => Self::open(path, recovery)?,
            (_, _, None) => return Err(Error::BadJournal),
        };
        if changed {
            // Even without edits, this text is nowhere else.
            document.saved_state = None;
            document.begin_journal(Vec::new());
        }
        for record in &records[from..] {
            let Record::Edit(changes) = record else { continue };
            let edits = changes
                .iter()
                .map(|(start, removed, inserted)| {
                    let end = start.checked_add(*removed).ok_or(Error::BadJournal)?;
                    Ok((*start..end, Text::from_bytes(inserted)))
                })
                .collect::<Result<_>>()?;
            let applied = document.buffer.edit_text(edits, EditKind::Step)?;
            document.record(&applied);
        }
        if !document.has_unsaved_changes() || document.flush_recovery() {
            journal::remove(&pending.journal)?;
        }
        Ok(Restored { document, changed_on_disk: changed })
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        if self.journaling {
            let op = if self.has_unsaved_changes() { Op::Close } else { Op::Remove };
            self.recovery.send(self.id, op);
        }
    }
}

/// A save in progress; see [`Document::start_save`].
#[must_use = "run the job and pass its outcome to Document::finish_save"]
pub struct SaveJob {
    path: PathBuf,
    /// What we expect to find at `path`, if it is the document's own file.
    known: Option<Disk>,
    overwrite: bool,
    text: Text,
    state: u64,
    bom: bool,
    source: Option<Arc<FileSource>>,
    journal: Option<u64>,
    full_copy: PathBuf,
    recovery: Recovery,
}

#[must_use = "pass this to Document::finish_save"]
pub struct SaveOutcome {
    result: Result<Disk>,
    state: u64,
    text: Text,
}

impl SaveJob {
    pub fn run(self) -> SaveOutcome {
        let result = self.write();
        SaveOutcome { result, state: self.state, text: self.text }
    }

    fn write(&self) -> Result<Disk> {
        // Follow links, so that a linked file is updated rather than the link replaced.
        let (target, broken_link) = match fs::canonicalize(&self.path) {
            Ok(target) => (target, false),
            Err(_) => (self.path.clone(), fs::symlink_metadata(&self.path).is_ok()),
        };
        let old = self.check(&target)?;
        if old.is_some() {
            // Replacing a file needs no permission on the file itself, so ask first.
            OpenOptions::new().write(true).open(&target)?;
        }
        let identity = match self.replacement(&target, old.as_ref(), broken_link)? {
            Some((temp, identity)) => {
                self.announce(identity);
                self.check(&target)?;
                let (_, temp) = temp.keep().map_err(|e| e.error)?;
                // Not tempfile's own rename: on Windows it fails if the target is open.
                if let Err(e) = fs::rename(&temp, &target) {
                    let _ = fs::remove_file(&temp);
                    return Err(e.into());
                }
                if let Some(dir) = target.parent() {
                    // The content is safe; some network drives refuse this step.
                    let _ = sync_dir(dir);
                }
                identity
            }
            None => self.write_in_place(&target)?,
        };
        let stamp = Some(Stamp::of(&fs::metadata(&target)?));
        Ok(Disk { path: self.path.clone(), stamp, identity })
    }

    fn check(&self, target: &Path) -> Result<Option<Metadata>> {
        let meta = match fs::metadata(target) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            meta => meta?,
        };
        if !meta.is_file() {
            return Err(Error::NotAFile);
        }
        if !self.overwrite {
            let Some(known) = &self.known else { return Err(Error::AlreadyExists) };
            // A new time with the same content is not a conflict.
            if known.stamp != Some(Stamp::of(&meta)) && identity_of(target)? != Some(known.identity) {
                return Err(Error::ChangedOnDisk);
            }
        }
        Ok(Some(meta))
    }

    /// Writes a complete new file next to the target. `None` if the target must be
    /// overwritten in place instead.
    fn replacement(
        &self,
        target: &Path,
        old: Option<&Metadata>,
        broken_link: bool,
    ) -> Result<Option<(tempfile::NamedTempFile, Identity)>> {
        if broken_link || old.is_some_and(has_other_names) {
            return Ok(None);
        }
        let mut builder = tempfile::Builder::new();
        builder.prefix(".saving-");
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
        let temp = match builder.tempfile_in(target.parent().unwrap_or(target)) {
            Ok(temp) => temp,
            Err(e) if old.is_some() && e.kind() == io::ErrorKind::PermissionDenied => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        if let Some(old) = old {
            if !copy_owner(old, temp.as_file())? {
                return Ok(None);
            }
            temp.as_file().set_permissions(old.permissions())?;
        }
        let identity = self.write_to(temp.as_file())?;
        Ok(Some((temp, identity)))
    }

    fn write_in_place(&self, target: &Path) -> Result<Identity> {
        // A crash halfway would damage the file, so a complete copy exists first.
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let identity = self.write_to(&options.open(&self.full_copy)?)?;
        if let Some(source) = &self.source {
            source.move_to(tempfile::tempfile_in(self.recovery.dir())?)?;
        }
        self.announce(identity);
        self.check(target)?;
        let mut file = OpenOptions::new().write(true).create(true).truncate(true).open(target)?;
        io::copy(&mut File::open(&self.full_copy)?, &mut file)?;
        file.sync_all()?;
        let _ = fs::remove_file(&self.full_copy);
        Ok(identity)
    }

    fn write_to(&self, file: &File) -> Result<Identity> {
        let mut out = Hashing { inner: BufWriter::new(file), hash: crc32fast::Hasher::new() };
        let mut len = self.text.len();
        if self.bom {
            out.write_all(BOM)?;
            len += BOM.len();
        }
        self.text.read(0..self.text.len(), |part| out.write_all(part).map_err(Error::Io))?;
        out.flush()?;
        file.sync_all()?;
        Ok(Identity { len: len as u64, crc: out.hash.finalize() })
    }

    /// Tells the journal which content the file is about to get. If the journal
    /// cannot be written the save goes on, because saving is what protects the work.
    fn announce(&self, identity: Identity) {
        if let Some(id) = self.journal {
            self.recovery.send(id, Op::Intent(identity));
            self.recovery.sync(id);
        }
    }
}

/// Hard links: replacing the file would separate it from its other names.
#[cfg(unix)]
fn has_other_names(meta: &Metadata) -> bool {
    std::os::unix::fs::MetadataExt::nlink(meta) > 1
}

#[cfg(not(unix))]
fn has_other_names(_: &Metadata) -> bool {
    false
}

/// False if the new file cannot be given the old one's owner and group.
#[cfg(unix)]
fn copy_owner(old: &Metadata, new: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let meta = new.metadata()?;
    let same = (meta.uid(), meta.gid()) == (old.uid(), old.gid());
    Ok(same || std::os::unix::fs::fchown(new, Some(old.uid()), Some(old.gid())).is_ok())
}

#[cfg(not(unix))]
fn copy_owner(_: &Metadata, _: &File) -> io::Result<bool> {
    Ok(true)
}
