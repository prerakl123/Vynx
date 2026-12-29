//! Search in all files of the project. The results come in while the search goes on, and
//! are kept in the order of their paths whatever order they come in.

use super::{
    App, Message,
    files::{Spot, name_of},
    list::{Row, cut},
};
use crate::strings::{Key, fill, plural, plural_with, text};
use editor_search::{Batch, Cancel, Error, FileMatches, LineMatch, Options, Pattern, Summary, search_files};
use editor_text::Text;
use std::{
    ops::ControlFlow,
    path::PathBuf,
    time::{Duration, Instant},
};

/// More than anyone reads; the search stops there.
const MOST: usize = 10_000;
/// How often new results are handed over.
const REPORT: Duration = Duration::from_millis(30);
const LINE: f32 = 24.0;

#[derive(Default)]
pub(super) struct Results {
    /// How many lines are visible.
    pub rows: usize,
    files: Vec<FileMatches>,
    /// Every line of the panel: the number of a file, and one of its matches.
    lines: Vec<(usize, Option<usize>)>,
    chosen: usize,
    /// Chosen by hand, so new results must not change it.
    pinned: bool,
    top: usize,
    running: Option<Cancel>,
    /// The query has changed during the search.
    again: bool,
    /// The query that the results are for.
    version: u64,
    summary: Option<Summary>,
    failed: Option<String>,
}

pub(super) struct Found {
    version: u64,
    step: Step,
}

enum Step {
    Pattern(Option<Pattern>),
    Some(Vec<FileMatches>),
    End(Result<Summary, Error>),
}

impl Results {
    pub(super) fn stop(&mut self) {
        self.again = false;
        self.running.iter().for_each(Cancel::cancel);
    }

    /// Makes room for the results of another query.
    fn start(&mut self, version: u64) {
        if self.version != version {
            *self = Self {
                rows: self.rows,
                running: self.running.take(),
                again: self.again,
                version,
                ..Self::default()
            };
        }
    }

    /// `new` must be in the order of the paths.
    fn add(&mut self, new: Vec<FileMatches>) {
        let chosen = self.lines.get(self.chosen).filter(|_| self.pinned);
        let chosen = chosen.map(|(file, line)| (self.files[*file].path.clone(), *line));
        // Both are in order, so one pass is enough even for thousands of files.
        let mut old = std::mem::take(&mut self.files).into_iter().peekable();
        let mut new = new.into_iter().peekable();
        loop {
            let first = match (old.peek(), new.peek()) {
                (Some(a), Some(b)) if a.path <= b.path => old.next(),
                (Some(_), None) => old.next(),
                _ => new.next(),
            };
            let Some(file) = first else { break };
            match self.files.last_mut() {
                Some(last) if last.path == file.path => last.lines.extend(file.lines),
                _ => self.files.push(file),
            }
        }
        self.lines.clear();
        for (n, file) in self.files.iter().enumerate() {
            self.lines.push((n, None));
            self.lines.extend((0..file.lines.len()).map(|line| (n, Some(line))));
        }
        // The first match, not the name of its file.
        self.chosen = 1.min(self.lines.len().saturating_sub(1));
        if let Some((path, line)) = chosen {
            let same = |&(file, l): &(usize, Option<usize>)| l == line && self.files[file].path == path;
            let old = self.chosen;
            self.chosen = self.lines.iter().position(same).unwrap_or(old);
        }
    }
}

impl App {
    /// Starts over with the present query, stopping a search that still runs.
    pub(super) fn search_project(&mut self) {
        if let Some(running) = &self.results.running {
            running.cancel();
            self.results.again = true;
            return;
        }
        let Some(root) = self.project.clone() else { return };
        let (version, query) = (self.search.version, self.search.query.clone());
        if query.pattern.is_empty() {
            self.results.start(version);
            return;
        }
        // What is in the editor counts, not what is on disk.
        let changed = |(id, d): (_, &editor_text::Document)| {
            let path = d.path().map(PathBuf::from).or_else(|| self.planned.get(&id).cloned())?;
            (d.has_unsaved_changes() && path.starts_with(&root)).then(|| (path, d.text().clone()))
        };
        let open: Vec<(PathBuf, Text)> = self.work.files().filter_map(changed).collect();
        let cancel = Cancel::default();
        self.results.running = Some(cancel.clone());
        self.results.summary = None;
        self.in_background(move |send| {
            let send = |step| send(Message::Found(Found { version, step }));
            let pattern = match Pattern::new(&query) {
                Ok(pattern) => pattern,
                Err(e) => {
                    send(Step::Pattern(None));
                    return send(Step::End(Err(e)));
                }
            };
            send(Step::Pattern(Some(pattern.clone())));
            let options = Options { limit: MOST, ..Options::default() };
            let (mut found, mut last) = (Vec::new(), None::<Instant>);
            let send_found = |found: &mut Vec<FileMatches>| {
                let mut found = std::mem::take(found);
                found.sort_by(|a, b| a.path.cmp(&b.path));
                send(Step::Some(found));
            };
            let end = search_files(&root, &pattern, &options, &open, &cancel, |batch| {
                if let Batch::Found(new) = batch {
                    found.extend(new);
                }
                // The first ones at once.
                if !found.is_empty() && last.is_none_or(|l| l.elapsed() > REPORT) {
                    send_found(&mut found);
                    last = Some(Instant::now());
                }
                ControlFlow::Continue(())
            });
            if !found.is_empty() {
                send_found(&mut found);
            }
            send(Step::End(end));
        });
    }

    pub(super) fn found(&mut self, found: Found) {
        let Found { version, step } = found;
        let wanted = version == self.search.version;
        match step {
            Step::Pattern(pattern) => self.search.take_pattern(version, pattern),
            Step::Some(files) if wanted => {
                // Old results stay until there are new ones, to avoid flicker.
                self.results.start(version);
                self.results.add(files);
            }
            Step::Some(_) => {}
            Step::End(end) => {
                self.results.running = None;
                if std::mem::take(&mut self.results.again) {
                    return self.search_project();
                }
                if wanted {
                    self.results.start(version);
                    match end {
                        Ok(summary) => self.results.summary = Some(summary),
                        Err(Error::Io(e)) => self.results.failed = Some(e.to_string()),
                        // A stopped search, or a pattern that is not finished yet.
                        Err(_) => {}
                    }
                }
            }
        }
    }

    pub(super) fn results_note(&self) -> String {
        let r = &self.results;
        if let Some(e) = &r.failed {
            return fill(Key::ListFailed, &[e]);
        }
        let count = |f: &FileMatches| f.lines.iter().map(|l| l.ranges.len()).sum::<usize>();
        let matches: usize = r.files.iter().map(count).sum();
        let files = plural(Key::ListCount, r.files.len());
        let Some(summary) = r.summary else { return plural(Key::Searching, matches) };
        let note = if summary.found == 0 {
            text(Key::NoMatches).into()
        } else if summary.capped {
            plural_with(Key::FoundMany, summary.found, &[&summary.found.to_string(), &files])
        } else {
            fill(Key::FoundIn, &[&plural(Key::Matches, summary.found), &files])
        };
        match summary.problems {
            0 => note,
            n => plural_with(Key::SomeUnread, n, &[&note, &n.to_string()]),
        }
    }

    pub(super) fn step_results(&mut self, by: isize) {
        let r = &mut self.results;
        let Some(last) = r.lines.len().checked_sub(1) else { return };
        r.pinned = true;
        r.chosen = r.chosen.saturating_add_signed(by).min(last);
        let rows = r.rows.max(1);
        // The name of the file stays visible above its first match.
        let above = r.chosen.saturating_sub(usize::from(r.chosen == 1));
        r.top = r.top.min(above).max((r.chosen + 1).saturating_sub(rows));
    }

    pub(super) fn scroll_results(&mut self, y: f32) {
        let r = &mut self.results;
        let end = r.lines.len().saturating_sub(r.rows);
        r.top = r.top.saturating_add_signed((-y / LINE).round() as isize).min(end);
        self.draw_results();
    }

    pub(super) fn result_clicked(&mut self, line: usize) {
        let at = self.results.top + line;
        if at < self.results.lines.len() {
            (self.results.chosen, self.results.pinned) = (at, true);
            self.accept_result();
            self.refresh(super::Travel::Jump);
        }
    }

    pub(super) fn accept_result(&mut self) {
        let r = &self.results;
        let (Some(root), Some((file, line))) = (&self.project, r.lines.get(r.chosen)) else { return };
        let file = &r.files[*file];
        let path = root.join(&file.path);
        let spot = |m: &LineMatch| {
            let len = m.ranges.first().map_or(0, |r| r.len());
            Spot { line: m.line, column: m.column, len }
        };
        let at = file.lines.get(line.unwrap_or(0)).map(spot);
        self.results.pinned = true;
        self.open_path(path, at);
        self.go_home(false);
    }

    pub(super) fn draw_results(&mut self) {
        let r = &self.results;
        let row = |(n, (file, line)): (usize, &(usize, Option<usize>))| {
            let file = &r.files[*file];
            let chosen = n == r.chosen;
            let Some(m) = line.and_then(|l| file.lines.get(l)) else {
                let mut parts = vec![(name_of(&file.path), false, false)];
                if let Some(folder) = file.path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    parts.push((format!("   {}", folder.display()), false, true));
                }
                let count = file.lines.iter().map(|l| l.ranges.len()).sum::<usize>();
                return Row { parts, hint: count.to_string(), indent: 0.0, chosen };
            };
            // Leading spaces say nothing here.
            let from = m.preview.len() - m.preview.trim_start().len();
            let from = m.ranges.first().map_or(from, |r| from.min(r.start));
            let letters: Vec<usize> = m.ranges.iter().cloned().flatten().collect();
            let mut parts = vec![(format!("{}   ", m.line + 1), false, true)];
            if m.clipped_start {
                parts.push(("…".into(), false, true));
            }
            // A tab would be drawn as a box.
            let preview = m.preview.replace('\t', " ");
            parts.extend(cut(&preview, from, preview.len(), &letters, false));
            Row { parts, hint: String::new(), indent: 16.0, chosen }
        };
        let mut rows: Vec<Row> = r.lines.iter().enumerate().skip(r.top).take(r.rows).map(row).collect();
        // The panel keeps its height.
        rows.resize_with(r.rows, Row::default);
        self.lines.results.show(rows);
    }

    #[cfg(test)]
    pub fn result_lines(&self) -> Vec<String> {
        self.lines.results.text()
    }
}
