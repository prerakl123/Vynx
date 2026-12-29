//! Opens the files of the start, and keeps the workspace of a project for the next one.

use super::{App, Message, Question, files::load};
use crate::{
    config::write_whole,
    session::{Pane, Session},
    strings::{Key, error, fill},
};
use editor_search::Frecency;
use editor_text::{Document, Pending, Result};
use editor_view::{FileId, PaneState, Tree};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// What the start has read on another thread.
pub(super) struct Begun {
    files: Vec<(PathBuf, Result<Document>)>,
    session: Option<(Session, Vec<Option<Document>>)>,
    /// The kept workspace as it is on disk.
    written: String,
    pending: Result<Vec<Pending>>,
    used: Frecency,
    time: (Duration, Duration),
}

impl App {
    /// Reads the files, and waits only a moment: usually they are part of the first
    /// drawing, but a slow disk must not keep the window away.
    pub(super) fn begin(&mut self, files: Vec<PathBuf>, patience: Duration) {
        let recovery = self.recovery.clone();
        let place = self.project.as_deref().map(|p| self.paths.workspace(p));
        let used = self.paths.used_commands();
        let from = (self.clock)();
        self.in_background(move |send| {
            let start = Instant::now();
            let written = place.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
            // Files that are gone are left out.
            let open = |path: &PathBuf| Document::open(path, &recovery).ok();
            let session = Session::read(&written).map(|s| {
                let documents = s.files.iter().map(open).collect();
                (s, documents)
            });
            let files = files
                .into_iter()
                .map(|path| {
                    let result = load(&path, &recovery);
                    (path, result)
                })
                .collect();
            let (pending, used) = (recovery.pending(), Frecency::load(used));
            let time = (from, start.elapsed());
            send(Message::Begun(Box::new(Begun { files, session, written, pending, used, time })));
        });
        let start = Instant::now();
        while self.session.is_none() {
            let Some(left) = patience.checked_sub(start.elapsed()) else { return };
            match self.receiver.recv_timeout(left) {
                Ok(Message::Begun(begun)) => self.begun(*begun),
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }

    pub(super) fn begun(&mut self, begun: Begun) {
        let Begun { files, session, written, pending, used, time } = begun;
        self.report.add(Key::StepFiles, time.0, time.0 + time.1, true);
        self.used = Some(used);
        self.session = Some(written);
        // If someone has begun to work already, everything goes beside that.
        let (_, document, _) = self.work.focused();
        let untouched = self.work.files().count() == 1
            && self.work.layout().panes().len() == 1
            && document.path().is_none()
            && document.revision() == 0;
        if let Some((session, documents)) = session {
            self.restore_session(session, documents, untouched);
        }
        let mut first = None;
        for (path, result) in files {
            let worked = result.is_ok();
            self.opened(&path, result);
            first = first.or(worked.then(|| self.work.focused().0));
        }
        if let Some(first) = first {
            self.work.show(first);
        }
        match pending {
            Ok(pending) if !pending.is_empty() => self.ask(Question::Recover(pending)),
            Ok(_) => {}
            Err(e) => self.status = fill(Key::RecoveryBroken, &[&error("", &e)]),
        }
    }

    fn restore_session(&mut self, session: Session, documents: Vec<Option<Document>>, untouched: bool) {
        let ids: Vec<Option<FileId>> = documents.into_iter().map(|d| Some(self.add(d?))).collect();
        let Some(spare) = ids.iter().flatten().next().copied() else { return };
        if !untouched {
            return;
        }
        let tree = session.tree.map(&mut |pane: Pane| PaneState {
            file: ids[pane.file].unwrap_or(spare),
            places: pane.places.into_iter().filter_map(|(file, place)| Some((ids[file]?, place))).collect(),
            focused: pane.focused,
        });
        // If it fails, the files are open anyway.
        let result = self.work.arrange(tree);
        self.check(result);
    }

    /// Writes down the open files and where everything is, if that has changed.
    pub(super) fn keep_session(&mut self) {
        // Nothing may be written before the old one was read.
        let (Some(project), Some(written)) = (&self.project, &self.session) else { return };
        let path = self.paths.workspace(project);
        let new = self.session_text();
        if new == *written {
            return;
        }
        self.session = Some(new.clone());
        self.in_background(move |_| {
            // Losing this costs little, so it is not worth a message.
            let _ = write_whole(&path, &new);
        });
    }

    fn session_text(&self) -> String {
        // Paths go on lines of their own.
        let fits = |path: &Path| path.to_str().is_some_and(|p| !p.contains(['\n', '\r']));
        let files: Vec<(FileId, PathBuf)> = self
            .work
            .files()
            .filter_map(|(id, d)| Some((id, d.path().filter(|p| fits(p))?.into())))
            .collect();
        if files.is_empty() {
            return String::new();
        }
        let number = |id: FileId| files.iter().position(|f| f.0 == id);
        let tree: Tree<Pane> = self.work.arrangement().map(&mut |pane: PaneState| Pane {
            file: number(pane.file).unwrap_or(0),
            places: pane.places.into_iter().filter_map(|(id, place)| Some((number(id)?, place))).collect(),
            focused: pane.focused,
        });
        Session { files: files.into_iter().map(|f| f.1).collect(), tree }.write()
    }
}
