//! Opening, saving, closing and recovering files, and the questions these ask.

use super::{App, Message, Question, Travel};
use crate::strings::{Key, error, fill, text};
use editor_text::{Document, Error, Pending, Recovery, Result, SaveOptions};
use editor_view::FileId;
use slint::{ModelRc, SharedString, VecModel};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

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
        path.or(self.planned.get(&file).map(PathBuf::as_path))
            .map_or_else(|| text(Key::Untitled).into(), name_of)
    }

    pub(super) fn tab(&self, n: usize) -> Option<FileId> {
        self.work.files().nth(n).map(|(id, _)| id)
    }

    pub(super) fn choose_tab(&mut self, n: usize) {
        if let Some(file) = self.tab(n) {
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
        let recovery = self.recovery.clone();
        if let Some(document) = self.work.close_file(file, || Document::new(&recovery)) {
            document.discard();
        }
    }

    /// Puts a file in a tab. An untouched empty document makes way for it.
    pub(super) fn add(&mut self, document: Document) -> FileId {
        let (old, empty, _) = self.work.focused();
        let unused = empty.path().is_none()
            && empty.text().is_empty()
            && !empty.has_unsaved_changes()
            && !self.planned.contains_key(&old);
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

    /// Runs `work` on another thread and hands its message to [`App::receive`].
    pub(super) fn in_background(&mut self, work: impl FnOnce() -> Message + Send + 'static) {
        self.jobs.retain(|j| !j.is_finished());
        let (sender, ui) = (self.sender.clone(), self.ui.clone());
        let work = Arc::new(Mutex::new(Some(work)));
        let take = move |work: &Mutex<Option<_>>| work.lock().unwrap_or_else(PoisonError::into_inner).take();
        let job = {
            let (work, sender) = (work.clone(), sender.clone());
            move || {
                let Some(work) = take(&work) else { return };
                let _ = sender.send(work());
                // Fails only when the program is closing, which waits for us anyway.
                let _ = ui.upgrade_in_event_loop(|ui| ui.invoke_messages());
            }
        };
        match std::thread::Builder::new().name("files".into()).spawn(job) {
            Ok(job) => self.jobs.push(job),
            // Without threads, a short wait is better than losing the save.
            Err(_) => {
                if let Some(work) = take(&work) {
                    let _ = sender.send(work());
                    self.receive();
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
        let name = path.as_deref().map_or_else(|| self.title(file), name_of);
        match self.work.start_save(file, SaveOptions { path: path.clone(), overwrite }) {
            Ok(job) => {
                self.status = fill(Key::Saving, &[&name]);
                self.in_background(move || Message::Saved { file, path, outcome: job.run() });
            }
            Err(e) => self.status = error(&name, &e),
        }
    }

    /// Takes in what other threads have finished.
    pub fn receive(&mut self) {
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::Opened { path, result } => self.opened(&path, result),
                Message::Saved { file, path, outcome } => {
                    let name = path.as_deref().map_or_else(|| self.title(file), name_of);
                    match self.work.finish_save(file, outcome) {
                        Ok(()) => {
                            self.planned.remove(&file);
                            self.status = fill(Key::Saved, &[&name]);
                        }
                        Err(e) => {
                            self.status = error(&name, &e);
                            if matches!(e, Error::ChangedOnDisk | Error::AlreadyExists) {
                                self.ask(Question::Overwrite(file, path));
                            }
                        }
                    }
                }
            }
        }
        self.refresh(Travel::Jump);
    }

    /// Waits for running saves, so that closing the window cannot cut one off. Unsaved
    /// changes stay in the recovery folder for the next start.
    pub fn finish(&mut self) {
        for job in self.jobs.drain(..) {
            let _ = job.join();
        }
        self.receive();
    }

    // Questions.

    pub(super) fn ask(&mut self, question: Question) {
        let Some(ui) = self.ui.upgrade() else { return };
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
        };
        let path = match &question {
            Question::SaveAs(file) => self.work.document(*file).and_then(Document::path),
            Question::Open => self.work.focused().1.path().and_then(Path::parent),
            _ => None,
        };
        let path = path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        ui.set_answer_text(path.into());
        ui.set_wants_text(wants_text);
        let answers: Vec<SharedString> = answers.iter().map(|k| text(*k).into()).collect();
        ui.set_answers(ModelRc::new(VecModel::from(answers)));
        ui.set_question(title.into());
        self.question = Some(question);
    }

    /// A button of the bar was pressed, or -1 for Escape.
    pub fn answered(&mut self, answer: i32) {
        let (Some(ui), Some(question)) = (self.ui.upgrade(), self.question.take()) else { return };
        let path = PathBuf::from(ui.get_answer_text().as_str());
        ui.set_question("".into());
        ui.invoke_focus_editor();
        match question {
            Question::Open if answer == 0 && !path.as_os_str().is_empty() => {
                let recovery = self.recovery.clone();
                self.in_background(move || {
                    let result = load(&path, &recovery);
                    Message::Opened { path, result }
                });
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
            // Dropping the recovered work keeps it for the next start.
            _ => {}
        }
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
