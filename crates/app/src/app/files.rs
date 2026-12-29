//! Opening, saving, closing and recovering files, and the questions these ask.

use super::{App, Message, Question, Travel};
use crate::{
    config::Change,
    paths::project_settings,
    strings::{Key, error, fill, text},
};
use editor_text::{Document, Error, Pending, Recovery, Result, SaveOptions, SaveOutcome};
use editor_view::FileId;
use slint::{ModelRc, SharedString, VecModel};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

/// Closed files that can be opened again.
const CLOSED: usize = 50;

/// A place to go to in a file: line, bytes into it, and how much to select.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub line: usize,
    pub column: usize,
    pub len: usize,
}

pub(super) fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// Reads a file, or makes an empty document if there is none yet.
pub(super) fn load(path: &Path, recovery: &Recovery) -> Result<Document> {
    match Document::open(path, recovery) {
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(Document::new(recovery)),
        result => result,
    }
}

impl App {
    pub(super) fn title(&self, file: FileId) -> String {
        let path = self.work.document(file).and_then(Document::path);
        let path = path.or(self.planned.get(&file).map(PathBuf::as_path));
        let ours = || self.names.get(&file).cloned();
        path.map(name_of).or_else(ours).unwrap_or_else(|| text(Key::Untitled).into())
    }

    pub(super) fn tab(&self, n: usize) -> Option<FileId> {
        self.work.files().nth(n).map(|(id, _)| id)
    }

    pub(super) fn choose_tab(&mut self, n: usize) {
        if let Some(file) = self.tab(n) {
            self.go_home(false);
            self.work.show(file);
            self.last_input = self.now();
            self.refresh(Travel::Jump);
        }
    }

    pub(super) fn close_tab(&mut self, n: usize) {
        if let Some(file) = self.tab(n) {
            self.close(file);
            self.refresh(Travel::Jump);
        }
    }

    pub(super) fn close(&mut self, file: FileId) {
        let unsaved = self.work.document(file).is_some_and(Document::has_unsaved_changes);
        if unsaved && self.close_again != Some(file) {
            self.close_again = Some(file);
            self.status = fill(Key::CloseAgain, &[&self.title(file)]);
            return;
        }
        self.close_again = None;
        self.planned.remove(&file);
        self.names.remove(&file);
        self.held.remove(&file);
        if let Some(path) = self.work.document(file).and_then(Document::path) {
            self.closed.push(path.into());
            if self.closed.len() > CLOSED {
                self.closed.remove(0);
            }
        }
        let recovery = self.recovery.clone();
        if let Some(document) = self.work.close_file(file, || Document::new(&recovery)) {
            document.discard();
        }
    }

    pub(super) fn reopen(&mut self) {
        if let Some(path) = self.closed.pop() {
            self.open_path(path, None);
        }
    }

    /// Shows a file, reading it on another thread if it is not open yet.
    pub(super) fn open_path(&mut self, path: PathBuf, at: Option<Spot>) {
        self.go_home(false);
        let path = std::path::absolute(&path).unwrap_or(path);
        let open = self.work.files().find(|(id, d)| {
            d.path() == Some(&path) || self.planned.get(id).is_some_and(|planned| *planned == path)
        });
        if let Some(open) = open.map(|(id, _)| id) {
            self.work.show(open);
            return self.go_to(at);
        }
        let recovery = self.recovery.clone();
        self.in_background(move |send| {
            let result = load(&path, &recovery);
            send(Message::Opened { path, result, at });
        });
    }

    pub(super) fn go_to(&mut self, at: Option<Spot>) {
        let Some(at) = at else { return };
        let text = self.work.focused().1.text();
        // The text may have changed since the place was found.
        let range = text.line_range(at.line.min(text.line_count() - 1));
        if let Some(range) = self.check(range) {
            let from = (range.start + at.column).min(range.end);
            let result = self.work.select(from, from + at.len);
            if self.check(result).is_some() {
                let result = self.work.center();
                self.check(result);
            }
        }
    }

    /// Puts a file in a tab. An untouched empty document makes way for it.
    pub(super) fn add(&mut self, document: Document) -> FileId {
        let (old, empty, _) = self.work.focused();
        let unused = empty.path().is_none()
            && empty.text().is_empty()
            && !empty.has_unsaved_changes()
            && !self.planned.contains_key(&old)
            && !self.names.contains_key(&old);
        let id = self.work.open(document);
        if unused {
            let recovery = self.recovery.clone();
            self.work.close_file(old, || Document::new(&recovery));
        }
        id
    }

    pub(super) fn opened(&mut self, path: &Path, result: Result<Document>) {
        match result {
            Ok(document) => {
                let new = document.path().is_none();
                let same = |d: &Document| d.path().is_some() && d.path() == document.path();
                let open = self.work.files().find(|(_, d)| same(d)).map(|(id, _)| id);
                if let Some(open) = open {
                    return self.work.show(open);
                }
                let id = self.add(document);
                if new {
                    self.planned.insert(id, path.into());
                }
                self.status = fill(Key::Opened, &[&name_of(path)]);
            }
            Err(e) => self.status = error(&name_of(path), &e),
        }
    }

    /// Runs `work` on another thread. It gets a function that hands messages to
    /// [`App::receive`].
    pub(super) fn in_background(&mut self, work: impl FnOnce(&dyn Fn(Message)) + Send + 'static) {
        self.jobs.retain(|j| !j.is_finished());
        let (sender, ui) = (self.sender.clone(), self.ui.clone());
        let work = Arc::new(Mutex::new(Some(work)));
        let take = move |work: &Mutex<Option<_>>| work.lock().unwrap_or_else(PoisonError::into_inner).take();
        let job = {
            let (work, sender) = (work.clone(), sender.clone());
            move || {
                let Some(work) = take(&work) else { return };
                work(&|message| {
                    let _ = sender.send(message);
                    // Fails only when the program is closing, which waits for us anyway.
                    let _ = ui.upgrade_in_event_loop(|ui| ui.invoke_messages());
                });
            }
        };
        match std::thread::Builder::new().name("work".into()).spawn(job) {
            Ok(job) => self.jobs.push(job),
            // Without threads, a short wait is better than losing the save.
            Err(_) => {
                if let Some(work) = take(&work) {
                    work(&|message| drop(sender.send(message)));
                    let ui = self.ui.clone();
                    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                        if let Some(ui) = ui.upgrade() {
                            ui.invoke_messages();
                        }
                    });
                }
            }
        }
    }

    pub fn save(&mut self, file: FileId, path: Option<PathBuf>, overwrite: bool) {
        let named = self.work.document(file).is_some_and(|d| d.path().is_some());
        let path = path.or_else(|| self.planned.get(&file).filter(|_| !named).cloned());
        if path.is_none() && !named {
            return self.ask(Question::SaveAs(file));
        }
        self.start_save(file, path, overwrite, false);
    }

    /// A `quiet` save says nothing unless it fails.
    pub(super) fn start_save(&mut self, file: FileId, path: Option<PathBuf>, overwrite: bool, quiet: bool) {
        let name = path.as_deref().map_or_else(|| self.title(file), name_of);
        if self.applied.prefs.trailing_newline {
            let result = self.work.end_last_line(file);
            self.check(result);
        }
        // Our own folder may not exist before the first settings are saved.
        let folder = path.as_deref().filter(|p| self.is_config(p)).and_then(Path::parent).map(PathBuf::from);
        match self.work.start_save(file, SaveOptions { path: path.clone(), overwrite }) {
            Ok(job) => {
                self.saving.insert(file);
                if !quiet {
                    self.status = fill(Key::Saving, &[&name]);
                }
                self.in_background(move |send| {
                    if let Some(folder) = folder {
                        // If this fails, so does the save, with a better message.
                        let _ = std::fs::create_dir_all(folder);
                    }
                    send(Message::Saved { file, path, outcome: job.run(), quiet });
                });
            }
            Err(e) => {
                self.held.insert(file);
                self.status = error(&name, &e);
            }
        }
    }

    fn saved(&mut self, file: FileId, path: Option<PathBuf>, outcome: SaveOutcome, quiet: bool) {
        let name = path.as_deref().map_or_else(|| self.title(file), name_of);
        self.saving.remove(&file);
        match self.work.finish_save(file, outcome) {
            Ok(()) => {
                self.planned.remove(&file);
                self.names.remove(&file);
                self.held.remove(&file);
                if !quiet {
                    self.status = fill(Key::Saved, &[&name]);
                }
                if self.work.document(file).and_then(Document::path).is_some_and(|p| self.is_config(p)) {
                    self.change(Change::Reload);
                }
            }
            Err(e) => {
                self.held.insert(file);
                self.status = error(&name, &e);
                if matches!(e, Error::ChangedOnDisk | Error::AlreadyExists) {
                    self.ask(Question::Overwrite(file, path));
                }
            }
        }
    }

    /// Whether a file is one of those that the settings are read from.
    fn is_config(&self, path: &Path) -> bool {
        let paths = &self.paths;
        [paths.settings(), paths.machine(), paths.keys()].iter().any(|p| p == path)
            || path.parent() == Some(&paths.themes())
            || self.project.as_deref().is_some_and(|p| project_settings(p) == path)
    }

    /// Takes in what other threads have finished.
    pub fn receive(&mut self) {
        // What moves goes on moving, unless something else is shown.
        let mut travel = Travel::Glide;
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::Opened { path, result, at } => {
                    travel = Travel::Jump;
                    let worked = result.is_ok();
                    self.opened(&path, result);
                    if worked {
                        self.go_to(at);
                    }
                }
                Message::Begun(begun) => {
                    travel = Travel::Jump;
                    self.begun(*begun);
                }
                Message::Saved { file, path, outcome, quiet } => self.saved(file, path, outcome, quiet),
                Message::Configured { config, applied, error } => {
                    self.config = Some(config);
                    self.configured(applied, error);
                }
                Message::Previewed { name, theme } => self.previewed(&name, theme),
                Message::Listed(listed) => self.listed(listed),
                Message::Matched(matched) => self.matched(matched),
                Message::Used(used) => self.used = Some(used),
                Message::System(reduced) => self.reduced = reduced == Some(true),
                Message::Looked(looked) => self.looked(looked),
                Message::Found(found) => self.found(found),
                Message::Started(started) => {
                    travel = Travel::Jump;
                    self.started(started);
                }
            }
        }
        self.refresh(travel);
    }

    /// Waits until other threads have nothing left to do.
    pub fn settle(&mut self) {
        while !self.jobs.is_empty() {
            for job in std::mem::take(&mut self.jobs) {
                let _ = job.join();
            }
            // This can start more work.
            self.receive();
        }
    }

    /// Waits for running saves, so that closing the window cannot cut one off. Unsaved
    /// changes stay in the recovery folder for the next start.
    pub fn finish(&mut self) {
        self.end_terminals();
        self.files.stop();
        self.search.stop();
        self.results.stop();
        self.settle();
        self.keep_session();
        self.settle();
        self.wait_for_terminals();
    }

    // Questions.

    pub(super) fn ask(&mut self, question: Question) {
        let Some(ui) = self.ui.upgrade() else { return };
        if matches!(self.question, Some(Question::Trust)) {
            self.trust_asked = false;
        }
        let (title, answers, wants_text): (String, &[Key], bool) = match &question {
            Question::Open => (text(Key::OpenPrompt).into(), &[Key::Accept, Key::Cancel], true),
            Question::SaveAs(_) => (text(Key::SavePrompt).into(), &[Key::Accept, Key::Cancel], true),
            Question::Overwrite(file, path) => {
                let name = path.as_deref().map_or_else(|| self.title(*file), name_of);
                // A path means a new place, where something was in the way.
                let key = if path.is_some() { Key::ExistsPrompt } else { Key::ConflictPrompt };
                (fill(key, &[&name]), &[Key::Overwrite, Key::Cancel], false)
            }
            Question::Recover(found) => {
                let name = |p: &Pending| {
                    p.original.as_deref().map_or_else(|| text(Key::Untitled).to_owned(), name_of)
                };
                let names: Vec<_> = found.iter().map(name).collect();
                let title = fill(Key::RecoveryFound, &[&names.join(", ")]);
                (title, &[Key::Restore, Key::Discard, Key::Later], false)
            }
            Question::Trust => {
                let name = self.project.as_deref().map(name_of).unwrap_or_default();
                (fill(Key::TrustPrompt, &[&name]), &[Key::Trust, Key::NotNow], false)
            }
        };
        let path = match &question {
            Question::SaveAs(file) => self.work.document(*file).and_then(Document::path),
            Question::Open => self.work.focused().1.path().and_then(Path::parent).or(self.project.as_deref()),
            _ => None,
        };
        let path = path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        ui.set_answer_text(path.into());
        ui.set_wants_text(wants_text);
        let answers: Vec<SharedString> = answers.iter().map(|k| text(*k).into()).collect();
        ui.set_answers(ModelRc::new(VecModel::from(answers)));
        ui.set_question(title.into());
        self.question = Some(question);
        self.asked = true;
        if wants_text {
            self.close_list();
            ui.invoke_focus_path();
        }
    }

    /// A button of the bar was pressed, or -1 for Escape.
    pub fn answered(&mut self, answer: i32) {
        let (Some(ui), Some(question)) = (self.ui.upgrade(), self.question.take()) else { return };
        let path = PathBuf::from(ui.get_answer_text().as_str());
        ui.set_question("".into());
        ui.set_answers(ModelRc::default());
        self.focus_home();
        match question {
            Question::Open if answer == 0 && !path.as_os_str().is_empty() => {
                self.open_path(path, None);
            }
            Question::SaveAs(file) if answer == 0 && !path.as_os_str().is_empty() => {
                let same = std::path::absolute(&path).ok();
                let old = self.work.document(file).and_then(Document::path);
                let moved = old.is_none() || same.as_deref() != old;
                self.save(file, moved.then_some(path), false);
            }
            Question::Overwrite(file, path) if answer == 0 => self.save(file, path, true),
            Question::Recover(found) if answer == 0 => found.into_iter().for_each(|p| self.restore(p)),
            Question::Recover(found) if answer == 1 => {
                for pending in found {
                    let result = pending.discard();
                    self.check(result);
                }
            }
            Question::Trust if answer == 0 => self.trust(true),
            // Dropping the recovered work keeps it for the next start.
            _ => {}
        }
        self.ask_for_trust();
        self.refresh(Travel::Jump);
    }

    pub(super) fn restore(&mut self, pending: Pending) {
        let name = pending.original.as_deref().map(name_of);
        match Document::restore(pending, &self.recovery) {
            Ok(restored) => {
                let path = restored.document.path().map(Path::to_path_buf);
                // The same file may be open already, without the changes.
                let old = self
                    .work
                    .files()
                    .find(|(_, d)| path.is_some() && d.path() == path.as_deref() && !d.has_unsaved_changes())
                    .map(|(id, _)| id);
                self.add(restored.document);
                if let Some(old) = old {
                    self.close(old);
                }
                self.status = if restored.changed_on_disk {
                    fill(Key::RestoredChanged, &[&name.unwrap_or_default()])
                } else {
                    text(Key::Restored).into()
                };
            }
            Err(e) => self.status = error(name.as_deref().unwrap_or(text(Key::Untitled)), &e),
        }
    }
}
