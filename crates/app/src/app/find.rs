//! Find and replace in the open file, and the bar that the project search shares.
//!
//! Searching runs on another thread with a copy of the text (which costs nothing), and
//! its answer counts only while the text is still the same. Only the results in the
//! visible lines are found while drawing, because those must never lag behind.

use super::{App, Message};
use crate::{
    commands::Action,
    strings::{Key, fill, text},
};
use editor_search::{Cancel, Error, Hit, Pattern, Query};
use editor_text::Edit;
use editor_view::FileId;
use std::{collections::VecDeque, ops::ControlFlow, time::Duration};

/// Matches counted, and replaced at once.
const MOST: usize = 100_000;
/// The matches are counted again when typing in the file has paused for this long.
const PAUSE: Duration = Duration::from_millis(150);
/// A longer selection is hardly meant as a search.
const LONGEST: usize = 200;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Mode {
    File,
    Project,
}

pub(super) enum Goal {
    /// Only counts.
    Count,
    /// The first match from where the search began, while the pattern is typed.
    Here,
    Next,
    Previous,
    One(String),
    All(String),
}

/// All matches in one state of a file.
struct Counted {
    file: FileId,
    revision: u64,
    version: u64,
    starts: Vec<usize>,
    more: bool,
}

#[derive(Default)]
pub(super) struct Search {
    pub open: Option<Mode>,
    replace: bool,
    pub query: Query,
    /// Goes up with each change of the query.
    pub version: u64,
    /// The newest one that is ready, so the marks stay until better ones come.
    pub pattern: Option<Pattern>,
    ready: u64,
    pub broken: bool,
    pub origin: usize,
    counted: Option<Counted>,
    goals: VecDeque<Goal>,
    /// Stops the running search, and its counting.
    running: Option<(Cancel, Cancel)>,
}

impl Search {
    pub(super) fn stop(&mut self) {
        self.goals.clear();
        if let Some((look, count)) = &self.running {
            look.cancel();
            count.cancel();
        }
    }

    pub(super) fn take_pattern(&mut self, version: u64, pattern: Option<Pattern>) {
        if version == self.version {
            self.broken = pattern.is_none();
            self.pattern = pattern;
            self.ready = version;
        }
    }

    /// Names the marks that should be visible.
    pub(super) fn marks(&self) -> Option<u64> {
        (self.open.is_some() && self.pattern.is_some()).then_some(self.ready + 1)
    }
}

pub(super) struct Looked {
    version: u64,
    file: FileId,
    revision: u64,
    step: Step,
}

enum Step {
    Pattern(Option<Pattern>),
    Hit(Option<Hit>),
    Edits(Vec<Edit>, bool),
    Failed(Error),
    Count(Vec<usize>, bool),
    End,
}

impl App {
    pub(super) fn open_search(&mut self, action: &Action) {
        let mode = if *action == Action::FindInProject { Mode::Project } else { Mode::File };
        if mode == Mode::Project && self.project.is_none() {
            self.status = text(Key::NoProject).into();
            return;
        }
        let Some(ui) = self.ui.upgrade() else { return };
        let main = self.work.focused().2.main();
        let selected = (!main.is_empty() && main.range().len() <= LONGEST)
            .then(|| self.work.focused().1.text().string(main.range()).ok())
            .flatten()
            .filter(|s| !s.contains('\n'));
        let ready = self.search.open == Some(mode) || selected.is_some();
        self.close_list();
        self.search.open = Some(mode);
        self.search.replace = *action == Action::Replace;
        self.search.origin = main.start();
        ui.set_results_visible(mode == Mode::Project);
        ui.set_replace_visible(self.search.replace);
        ui.set_search_visible(true);
        if let Some(selected) = selected.filter(|s| *s != self.search.query.pattern) {
            ui.set_find_text(selected.into());
            self.find_edited();
        } else if mode == Mode::Project {
            self.search_project();
        }
        if self.search.replace && ready && !self.search.query.pattern.is_empty() {
            ui.invoke_focus_replace();
        } else {
            ui.invoke_focus_find();
        }
    }

    pub(super) fn close_search(&mut self) {
        if self.search.open.take().is_some() {
            self.search.stop();
            self.results.stop();
            if let Some(ui) = self.ui.upgrade() {
                ui.set_search_visible(false);
                ui.set_replace_visible(false);
                ui.set_results_visible(false);
                ui.invoke_focus_editor();
            }
        }
    }

    pub(super) fn toggle_search(&mut self, action: &Action) {
        let query = &mut self.search.query;
        let (on, set): (_, fn(&crate::ui::Shell, bool)) = match action {
            Action::ToggleCase => (&mut query.case_sensitive, |ui, on| ui.set_find_case(on)),
            Action::ToggleWord => (&mut query.whole_word, |ui, on| ui.set_find_word(on)),
            _ => (&mut query.regex, |ui, on| ui.set_find_regex(on)),
        };
        *on = !*on;
        let on = *on;
        if let Some(ui) = self.ui.upgrade() {
            set(&ui, on);
        }
        self.new_query();
    }

    pub(super) fn find_edited(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.search.query.pattern = ui.get_find_text().into();
        self.new_query();
        self.refresh(super::Travel::Glide);
    }

    fn new_query(&mut self) {
        self.search.version += 1;
        if self.search.query.pattern.is_empty() {
            let version = self.search.version;
            self.search.take_pattern(version, None);
            self.search.broken = false;
            self.search.counted = None;
        }
        match self.search.open {
            Some(Mode::Project) => self.search_project(),
            Some(Mode::File) => {
                // Whatever the old pattern was looking for is not wanted.
                self.search.stop();
                self.look(Goal::Here);
            }
            None => {}
        }
    }

    pub(super) fn replace(&mut self, all: bool) {
        if self.search.open != Some(Mode::File) || !self.search.replace {
            return self.open_search(&Action::Replace);
        }
        let with = self.ui.upgrade().map(|ui| ui.get_replace_text().into()).unwrap_or_default();
        self.look(if all { Goal::All(with) } else { Goal::One(with) });
    }

    /// Looks for something, after what was asked for before.
    pub(super) fn look(&mut self, goal: Goal) {
        if self.search.query.pattern.is_empty() {
            if !matches!(goal, Goal::Here | Goal::Count) {
                self.open_search(&Action::Find);
            }
            return;
        }
        self.search.goals.push_back(goal);
        if let Some((_, count)) = &self.search.running {
            count.cancel();
        }
        self.next_goal();
    }

    fn next_goal(&mut self) {
        if self.search.running.is_some() {
            return;
        }
        let Some(goal) = self.search.goals.pop_front() else { return };
        let (file, document, view) = self.work.focused();
        let (text, revision) = (document.text().clone(), document.revision());
        let (selection, origin) = (view.main().range(), self.search.origin.min(text.len()));
        let search = &mut self.search;
        let (version, query) = (search.version, search.query.clone());
        let ready = search.pattern.clone().filter(|_| search.ready == version);
        let known = search
            .counted
            .as_ref()
            .is_some_and(|c| (c.file, c.revision, c.version) == (file, revision, version));
        let (cancel, stop_count) = (Cancel::default(), Cancel::default());
        search.running = Some((cancel.clone(), stop_count.clone()));
        self.in_background(move |send| {
            let send = |step| send(Message::Looked(Looked { version, file, revision, step }));
            let compiled = ready.is_none();
            let pattern = ready.or_else(|| Pattern::new(&query).ok());
            if compiled {
                send(Step::Pattern(pattern.clone()));
            }
            let Some(pattern) = pattern else { return send(Step::End) };
            let next = || pattern.next(&text, selection.clone(), &cancel).map(Step::Hit);
            let step = match &goal {
                Goal::Count => None,
                Goal::Here => Some(pattern.next(&text, origin..origin, &cancel).map(Step::Hit)),
                Goal::Next => Some(next()),
                Goal::Previous => Some(pattern.previous(&text, selection.clone(), &cancel).map(Step::Hit)),
                Goal::One(with) => {
                    let edit = pattern.replacement(&text, selection.clone(), with, &cancel);
                    Some(match edit {
                        Ok(Some(edit)) => Ok(Step::Edits(vec![edit], false)),
                        // The cursor is not at a match yet.
                        Ok(None) => next(),
                        Err(e) => Err(e),
                    })
                }
                Goal::All(with) => {
                    Some(pattern.replace_all(&text, with, MOST, &cancel).map(|e| Step::Edits(e, true)))
                }
            };
            match step {
                Some(Ok(step)) => send(step),
                Some(Err(Error::Cancelled)) | None => {}
                Some(Err(e)) => send(Step::Failed(e)),
            }
            if !known && !cancel.is_cancelled() {
                let (mut starts, mut more) = (Vec::new(), false);
                let counted = pattern.for_each(&text, &stop_count, |found| {
                    more = starts.len() == MOST;
                    if more {
                        return ControlFlow::Break(());
                    }
                    starts.push(found.start);
                    ControlFlow::Continue(())
                });
                // After an error, what was found is all there is.
                if !matches!(counted, Err(Error::Cancelled)) {
                    send(Step::Count(starts, more));
                }
            }
            send(Step::End);
        });
    }

    pub(super) fn looked(&mut self, looked: Looked) {
        let Looked { version, file, revision, step } = looked;
        let (now_file, document, _) = self.work.focused();
        let same = version == self.search.version && (now_file, document.revision()) == (file, revision);
        match step {
            Step::Pattern(pattern) => self.search.take_pattern(version, pattern),
            Step::Count(starts, more) => {
                self.search.counted = Some(Counted { file, revision, version, starts, more });
            }
            Step::End => {
                self.search.running = None;
                self.next_goal();
            }
            Step::Failed(e) => {
                self.status = match e {
                    Error::TooMany => text(Key::TooManyMatches).into(),
                    e => e.to_string(),
                }
            }
            Step::Hit(Some(hit)) if same => {
                self.search.origin = hit.range.start;
                let result = self.work.select(hit.range.start, hit.range.end);
                self.check(result);
            }
            Step::Edits(edits, all) if same => {
                let count = edits.len();
                if count > 0 {
                    let result = self.work.change(edits);
                    self.check(result);
                    self.last_edit = self.now();
                }
                if all {
                    self.status = fill(Key::Replaced, &[&count.to_string()]);
                } else {
                    self.search.goals.push_front(Goal::Next);
                }
            }
            Step::Edits(..) => self.status = text(Key::TextChanged).into(),
            Step::Hit(_) => {}
        }
    }

    /// Time until the matches should be counted again, if they should.
    pub(super) fn count_wait(&self, now: Duration) -> Option<Duration> {
        let search = &self.search;
        if search.open != Some(Mode::File) || search.pattern.is_none() || search.running.is_some() {
            return None;
        }
        let (file, document, _) = self.work.focused();
        let now_is = (file, document.revision(), search.version);
        let known = search.counted.as_ref().is_some_and(|c| (c.file, c.revision, c.version) == now_is);
        (!known).then(|| (self.last_edit + PAUSE).saturating_sub(now))
    }

    /// What the bar says about the matches.
    pub(super) fn draw_search(&mut self, ui: &crate::ui::Shell) {
        let search = &self.search;
        let note = match search.open {
            None => return,
            Some(_) if search.query.pattern.is_empty() => String::new(),
            Some(_) if search.broken => text(Key::BadPattern).into(),
            Some(Mode::Project) => self.results_note(),
            Some(Mode::File) => {
                // Until the count is there, the old one is a good guess.
                let Some(counted) = &search.counted else { return };
                let main = self.work.focused().2.main();
                let count = counted.starts.len();
                let at = counted.starts.binary_search(&main.start()).ok().filter(|_| !main.is_empty());
                match (count, at) {
                    (0, _) => text(Key::NoMatches).into(),
                    (n, _) if counted.more => fill(Key::ManyMatches, &[&n.to_string()]),
                    (n, Some(at)) => fill(Key::MatchOf, &[&(at + 1).to_string(), &n.to_string()]),
                    (1, None) => text(Key::OneMatch).into(),
                    (n, None) => fill(Key::Matches, &[&n.to_string()]),
                }
            }
        };
        ui.set_find_note(note.into());
    }
}
