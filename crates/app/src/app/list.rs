//! The list for choosing: commands, files, themes, and whatever else has names.
//!
//! Short lists are searched at once. Files are listed and matched on other threads: one
//! of each at a time, and always with what was typed last.

use super::{App, Message, Travel, files::Spot};
use crate::NAME;
use crate::{
    commands,
    config::Change,
    keys,
    paths::project_settings,
    strings::{self, Key, fill, text},
    ui::{LineUi, PartUi},
};
use editor_search::{Batch, Cancel, Finder, Frecency, Options, Summary, list_files};
use editor_settings::{Binding, Keymap, Value};
use slint::{ModelRc, SharedString, VecModel};
use std::{
    ops::ControlFlow,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Lines shown at once, if the window is tall enough.
pub(super) const ROWS: usize = 12;
/// Matches kept; nobody scrolls further than this.
const KEPT: usize = 200;
/// How often the first listing of a project adds to what is shown.
const REPORT: Duration = Duration::from_millis(40);
const LINE: f32 = 24.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    Commands,
    Files,
    Themes,
    Presets,
    Line,
    Config,
    Problems,
}

#[derive(Clone, PartialEq, Debug)]
enum Target {
    Command(&'static str),
    File(PathBuf, Option<usize>),
    Theme(String),
    Preset(&'static str),
}

struct Item {
    name: String,
    hint: String,
    target: Target,
}

/// A match, with the positions of its matched letters.
pub(super) struct Entry {
    name: String,
    letters: Vec<usize>,
    /// For short lists, the number of the item.
    item: usize,
}

pub(super) struct List {
    kind: Kind,
    items: Vec<Item>,
    finder: Finder,
    found: Vec<Entry>,
    chosen: usize,
    /// The first line shown.
    top: usize,
}

/// The names of the project's files, kept between uses of the list.
#[derive(Default)]
pub(super) struct Files {
    /// Not here while another thread searches in it.
    finder: Option<Box<Finder>>,
    /// Found since then.
    new: Vec<String>,
    count: usize,
    /// All files have been listed at least once.
    complete: bool,
    failed: Option<String>,
    listing: Option<Cancel>,
    matching: Option<Cancel>,
    /// What is wanted has changed during the search.
    again: bool,
}

impl Files {
    pub(super) fn stop(&mut self) {
        self.again = false;
        self.listing.iter().chain(&self.matching).for_each(Cancel::cancel);
    }
}

pub(super) enum Listed {
    Some(Vec<String>),
    /// A whole new list, to take the place of the old one.
    All(Box<Finder>),
    End(editor_search::Result<Summary>),
}

pub(super) struct Matched {
    finder: Box<Finder>,
    /// `None` if it was stopped.
    found: Option<Vec<Entry>>,
}

/// A line of a list, before it becomes a part of the window.
#[derive(Clone, PartialEq, Default)]
pub(super) struct Row {
    /// Text, matched, quiet.
    pub parts: Vec<(String, bool, bool)>,
    pub hint: String,
    pub indent: f32,
    pub chosen: bool,
}

#[derive(Default)]
pub(super) struct Lines {
    pub model: Rc<VecModel<LineUi>>,
    shown: Vec<Row>,
}

impl Lines {
    /// Replaces only the lines that differ.
    pub(super) fn show(&mut self, rows: Vec<Row>) {
        while self.shown.len() > rows.len() {
            self.shown.pop();
            self.model.remove(self.shown.len());
        }
        for (n, row) in rows.into_iter().enumerate() {
            if self.shown.get(n) == Some(&row) {
                continue;
            }
            let label: String = row.parts.iter().map(|p| p.0.as_str()).collect::<String>() + " " + &row.hint;
            let parts = row.parts.iter().map(|(text, hit, quiet)| PartUi {
                text: SharedString::from(text),
                hit: *hit,
                quiet: *quiet,
            });
            let ui = LineUi {
                parts: ModelRc::new(VecModel::from_iter(parts)),
                hint: SharedString::from(&row.hint),
                label: label.trim().into(),
                indent: row.indent,
                chosen: row.chosen,
            };
            if n < self.shown.len() {
                slint::Model::set_row_data(&*self.model, n, ui);
                self.shown[n] = row;
            } else {
                self.model.push(ui);
                self.shown.push(row);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn text(&self) -> Vec<String> {
        let line = |r: &Row| r.parts.iter().map(|p| p.0.as_str()).collect::<String>();
        self.shown.iter().map(line).collect()
    }
}

/// Cuts a part of a text where matched letters begin and end.
pub(super) fn cut(
    text: &str,
    from: usize,
    to: usize,
    letters: &[usize],
    quiet: bool,
) -> Vec<(String, bool, bool)> {
    let mut out: Vec<(String, bool, bool)> = Vec::new();
    for (at, c) in text[from..to].char_indices() {
        let hit = letters.binary_search(&(from + at)).is_ok();
        match out.last_mut() {
            Some(last) if last.1 == hit => last.0.push(c),
            _ => out.push((c.into(), hit, quiet)),
        }
    }
    out
}

/// Names of other editors are theirs, but stand among the translated texts all the same.
fn preset_title(id: &str) -> String {
    let key = match id {
        "vscode" => Key::PresetVsCode,
        "jetbrains" => Key::PresetJetBrains,
        "sublime" => Key::PresetSublime,
        "emacs" => Key::PresetEmacs,
        "vim" => Key::PresetVim,
        _ => return NAME.into(),
    };
    text(key).into()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl App {
    pub(super) fn open_list(&mut self, kind: Kind) {
        self.close_list();
        let item = |name: String, hint: &str, target| Item { name, hint: hint.into(), target };
        let items: Vec<Item> = match kind {
            Kind::Commands => commands::offered()
                .map(|c| Item {
                    name: text(c.name).into(),
                    hint: keys::shown(&self.applied.keymap, c.id),
                    target: Target::Command(c.id),
                })
                .collect(),
            Kind::Themes => {
                let current = &self.applied.theme.name;
                let themes = self.applied.themes.iter().cloned();
                themes
                    .map(|name| {
                        let hint = if name == *current { text(Key::CurrentTheme) } else { "" };
                        item(name.clone(), hint, Target::Theme(name))
                    })
                    .collect()
            }
            Kind::Presets => Keymap::preset_names()
                .map(|id| {
                    let hint = if id == self.applied.preset { text(Key::CurrentTheme) } else { "" };
                    item(preset_title(id), hint, Target::Preset(id))
                })
                .collect(),
            Kind::Config => {
                let mut files = vec![
                    (Key::UserSettings, self.paths.settings()),
                    (Key::MachineSettings, self.paths.machine()),
                ];
                files.extend(self.project.as_deref().map(|p| (Key::ProjectSettings, project_settings(p))));
                files.push((Key::Shortcuts, self.paths.keys()));
                let missing = &self.applied.missing;
                let new = |path: &PathBuf| if missing.contains(path) { text(Key::NotCreated) } else { "" };
                files
                    .into_iter()
                    .map(|(name, path)| item(text(name).into(), new(&path), Target::File(path, None)))
                    .collect()
            }
            Kind::Problems => {
                let all = self.applied.problems.iter();
                all.map(|p| {
                    let line = Some(p.line.saturating_sub(1) as usize);
                    item(strings::problem(p), "", Target::File(p.file.clone(), line))
                })
                .collect()
            }
            // Without a project there are still the open files.
            Kind::Files if self.project.is_none() => {
                let paths = self.work.files().filter_map(|(_, d)| d.path().map(PathBuf::from));
                paths.map(|p| item(p.to_string_lossy().into_owned(), "", Target::File(p, None))).collect()
            }
            Kind::Files | Kind::Line => Vec::new(),
        };
        let mut finder = Finder::new(1);
        for item in &items {
            finder.push(&item.name);
        }
        let mut list = List { kind, items, finder, found: Vec::new(), chosen: 0, top: 0 };
        if kind == Kind::Commands
            && let Some(used) = &self.used
        {
            // The store has ids, because names depend on the language.
            let now = now();
            let boost = |i: &Item| match i.target {
                Target::Command(id) => used.boost(id, now),
                _ => 0,
            };
            // The most used come first while nothing is typed.
            list.items.sort_by_key(|i| std::cmp::Reverse(boost(i)));
            list.finder = Finder::new(1);
            for item in &list.items {
                list.finder.push(&item.name);
            }
        }
        self.list = Some(list);
        if let Some(ui) = self.ui.upgrade() {
            let hint = match kind {
                Kind::Commands => text(Key::ListCommands).into(),
                Kind::Files => text(Key::ListFiles).into(),
                Kind::Themes => text(Key::ListThemes).into(),
                Kind::Presets => text(Key::ListPresets).into(),
                Kind::Config => text(Key::ListConfig).into(),
                Kind::Problems => text(Key::ListProblems).into(),
                Kind::Line => fill(Key::ListLine, &[&self.work.focused().1.text().line_count().to_string()]),
            };
            ui.set_list_hint(hint.into());
            ui.set_list_text("".into());
            ui.set_list_visible(true);
            ui.invoke_focus_list();
        }
        if kind == Kind::Files {
            self.list_project();
        }
        self.list_edited();
        // Start at the theme in use, so that moving away from it is a choice.
        if kind == Kind::Themes
            && let Some(list) = &mut self.list
        {
            let current = &self.applied.theme.name;
            list.chosen = list.items.iter().position(|i| i.name == *current).unwrap_or(0);
        }
        self.show_list();
    }

    pub(super) fn close_list(&mut self) {
        let Some(list) = self.list.take() else { return };
        self.files.again = false;
        self.files.matching.iter().for_each(Cancel::cancel);
        if self.preview.is_some() {
            self.end_preview(None);
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_list_visible(false);
            ui.invoke_focus_editor();
        }
        drop(list);
        self.lines.list.show(Vec::new());
    }

    fn typed_in_list(&self) -> String {
        self.ui.upgrade().map(|ui| ui.get_list_text().into()).unwrap_or_default()
    }

    /// Something else was typed.
    pub(super) fn list_edited(&mut self) {
        let typed = self.typed_in_list();
        let Some(list) = &mut self.list else { return };
        if list.kind == Kind::Files && self.project.is_some() {
            return self.match_files();
        }
        (list.chosen, list.top) = (0, 0);
        // Never cancelled, so it cannot fail.
        let found = list.finder.search(&typed, KEPT.max(list.items.len()), &Cancel::default());
        list.found = found
            .unwrap_or_default()
            .into_iter()
            .map(|m| Entry { name: list.items[m.index].name.clone(), letters: m.positions, item: m.index })
            .collect();
        self.show_list();
        if !typed.is_empty() {
            self.look_at_theme();
        }
    }

    /// Lists the files again, because some may be new or gone. The old list goes on
    /// working until then.
    fn list_project(&mut self) {
        let Some(root) = self.project.clone() else { return };
        if self.files.listing.is_some() {
            return;
        }
        let cancel = Cancel::default();
        self.files.listing = Some(cancel.clone());
        let used = self.paths.used_files(&root);
        let stream = !self.files.complete;
        if stream {
            self.files.finder = Some(Box::default());
            self.files.count = 0;
        }
        self.in_background(move |send| {
            let used = Frecency::load(used);
            let mut whole = Box::<Finder>::default();
            let (mut names, mut last) = (Vec::new(), Instant::now());
            let end = list_files(&root, &Options::default(), &cancel, |batch| {
                if let Batch::Found(paths) = batch {
                    // The names are written with `/` everywhere, and opened the same way.
                    let name = |p: PathBuf| p.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
                    let new = paths.into_iter().map(name);
                    if stream {
                        names.extend(new);
                    } else {
                        for name in new {
                            whole.push(&name);
                        }
                    }
                }
                if stream && last.elapsed() > REPORT {
                    send(Message::Listed(Listed::Some(std::mem::take(&mut names))));
                    last = Instant::now();
                }
                ControlFlow::Continue(())
            });
            if stream {
                send(Message::Listed(Listed::Some(names)));
            } else if end.is_ok() {
                whole.set_boosts(&used, now());
                send(Message::Listed(Listed::All(whole)));
            }
            send(Message::Listed(Listed::End(end)));
        });
    }

    pub(super) fn listed(&mut self, listed: Listed) {
        let files = &mut self.files;
        match listed {
            Listed::Some(names) => {
                files.count += names.len();
                files.new.extend(names);
            }
            Listed::All(finder) => {
                files.count = finder.len();
                files.new.clear();
                // A search that still runs brings back the old one; see `matched`.
                files.matching.iter().for_each(Cancel::cancel);
                files.finder = Some(finder);
            }
            Listed::End(end) => {
                files.listing = None;
                files.failed = match end {
                    Ok(_) => {
                        files.complete = true;
                        None
                    }
                    Err(editor_search::Error::Cancelled) => None,
                    Err(e) => Some(e.to_string()),
                };
            }
        }
        if self.list.as_ref().is_some_and(|l| l.kind == Kind::Files) {
            self.match_files();
        }
    }

    fn match_files(&mut self) {
        let typed = self.typed_in_list();
        let files = &mut self.files;
        if let Some(running) = &files.matching {
            running.cancel();
            files.again = true;
            return;
        }
        let Some(mut finder) = files.finder.take() else { return };
        let new = std::mem::take(&mut files.new);
        let cancel = Cancel::default();
        files.matching = Some(cancel.clone());
        self.in_background(move |send| {
            for name in new {
                finder.push(&name);
            }
            let found = finder.search(&typed, KEPT, &cancel).ok().map(|found| {
                let entry = |m: editor_search::Match| Entry {
                    name: finder.item(m.index).unwrap_or_default().into(),
                    letters: m.positions,
                    item: m.index,
                };
                found.into_iter().map(entry).collect()
            });
            send(Message::Matched(Matched { finder, found }));
        });
    }

    pub(super) fn matched(&mut self, matched: Matched) {
        let files = &mut self.files;
        files.matching = None;
        // There is a newer list if one came during the search.
        if files.finder.is_none() {
            files.finder = Some(matched.finder);
        }
        let again = std::mem::take(&mut files.again) || matched.found.is_none();
        let typing = again && self.list.as_ref().is_some_and(|l| l.kind == Kind::Files);
        if let (Some(found), Some(list)) = (matched.found, &mut self.list)
            && list.kind == Kind::Files
        {
            // New files must not move the choice away from what was chosen by hand.
            let kept = list.found.get(list.chosen).filter(|_| list.chosen > 0).map(|e| e.name.clone());
            list.chosen = kept.and_then(|k| found.iter().position(|e| e.name == k)).unwrap_or(0);
            list.found = found;
            self.show_list();
        }
        if typing {
            self.match_files();
        }
    }

    pub(super) fn step_list(&mut self, by: isize) {
        let Some(list) = &mut self.list else { return };
        let last = list.found.len() as isize - 1;
        if last < 0 {
            return;
        }
        let at = list.chosen as isize;
        // One step goes round at the ends; a page stops there.
        let to = if by.abs() == 1 { (at + by).rem_euclid(last + 1) } else { (at + by).clamp(0, last) };
        list.chosen = to as usize;
        self.show_list();
        self.look_at_theme();
    }

    /// Shows the chosen theme while the list is open.
    fn look_at_theme(&mut self) {
        let Some(list) = self.list.as_ref().filter(|l| l.kind == Kind::Themes) else { return };
        if let Some(entry) = list.found.get(list.chosen)
            && self.preview.as_ref() != Some(&entry.name)
        {
            self.preview_theme(entry.name.clone());
        }
    }

    /// The wheel moves the lines, not the choice.
    pub(super) fn scroll_list(&mut self, y: f32) {
        let rows = self.list_rows();
        let Some(list) = &mut self.list else { return };
        let end = list.found.len().saturating_sub(rows);
        let by = (-y / LINE).round() as isize;
        list.top = list.top.saturating_add_signed(by).min(end);
        self.draw_list();
    }

    pub(super) fn list_clicked(&mut self, line: usize) {
        if let Some(list) = &mut self.list {
            list.chosen = list.top + line;
            self.accept_list();
        }
    }

    pub(super) fn accept_list(&mut self) {
        let typed = self.typed_in_list();
        let Some(list) = &self.list else { return };
        if list.kind == Kind::Line {
            self.close_list();
            self.go_to_line(&typed);
            return self.refresh(Travel::Jump);
        }
        let Some(entry) = list.found.get(list.chosen) else { return };
        let target = if list.kind == Kind::Files && self.project.is_some() {
            let (root, name) = (self.project.clone().unwrap_or_default(), entry.name.clone());
            let path = root.join(&name);
            self.count_file(&root, name);
            Target::File(path, None)
        } else {
            list.items[entry.item].target.clone()
        };
        if let Target::Theme(name) = &target {
            self.end_preview(Some(name.clone()));
        }
        self.close_list();
        match target {
            Target::Command(id) => {
                self.count_command(id);
                // It may open another list, and gives the last word on the status line.
                if let Some(command) = commands::find(id) {
                    return self.act(command.action.clone());
                }
            }
            Target::File(path, line) if !path.as_os_str().is_empty() => {
                self.open_path(path, line.map(|line| Spot { line, column: 0, len: 0 }));
            }
            Target::Preset(id) => self.change(Change::Set("keys.preset", Value::Str(id.into()))),
            Target::File(..) | Target::Theme(_) => {}
        }
        self.refresh(Travel::Jump);
    }

    fn count_command(&mut self, id: &str) {
        let Some(mut used) = self.used.take() else { return };
        used.record(id, now());
        self.in_background(move |send| {
            // Only the order of the list depends on it.
            let _ = used.save();
            send(Message::Used(used));
        });
    }

    fn count_file(&mut self, root: &Path, name: String) {
        let path = self.paths.used_files(root);
        self.in_background(move |_| {
            let mut used = Frecency::load(path);
            used.record(&name, now());
            let _ = used.save();
        });
    }

    /// `12`, or `12:5` for a column.
    fn go_to_line(&mut self, typed: &str) {
        let mut numbers = typed.split([':', ',']).map(|n| n.trim().parse::<usize>());
        let Some(Ok(line)) = numbers.next() else { return };
        let column = numbers.next().and_then(|c| c.ok()).unwrap_or(1).max(1) - 1;
        let text = self.work.focused().1.text();
        let line = line.max(1).min(text.line_count()) - 1;
        // Columns are letters here. Very long lines are not read whole.
        let bytes = text.line_range(line).and_then(|r| {
            let end = r.end.min(r.start + column.saturating_mul(4));
            let start = text.bytes(r.start..end)?;
            let start = String::from_utf8_lossy(&start);
            Ok(start.char_indices().nth(column).map_or(start.len(), |(at, _)| at))
        });
        if let Some(column) = self.check(bytes) {
            self.go_to(Some(Spot { line, column, len: 0 }));
        }
    }

    /// How many lines fit.
    fn list_rows(&self) -> usize {
        let height = self.ui.upgrade().map_or(0.0, |ui| ui.get_area_height());
        (((height - 80.0) / LINE) as usize).clamp(3, ROWS)
    }

    /// Scrolls to the chosen line, and draws.
    fn show_list(&mut self) {
        let rows = self.list_rows();
        let Some(list) = &mut self.list else { return };
        list.top = list.top.min(list.chosen).max((list.chosen + 1).saturating_sub(rows));
        self.draw_list();
    }

    fn draw_list(&mut self) {
        let rows = self.list_rows();
        let (Some(list), Some(ui)) = (&self.list, self.ui.upgrade()) else { return };
        let paths = list.kind == Kind::Files;
        let entries = list.found.iter().enumerate().skip(list.top).take(rows);
        let rows = entries.map(|(n, e)| {
            // The file's own name first, then its folder.
            let folder = if paths { e.name.rfind(['/', std::path::MAIN_SEPARATOR]) } else { None };
            let from = folder.map_or(0, |f| f + 1);
            let mut parts = cut(&e.name, from, e.name.len(), &e.letters, false);
            if let Some(folder) = folder {
                parts.push(("   ".into(), false, true));
                parts.extend(cut(&e.name, 0, folder, &e.letters, true));
            }
            let hint = list.items.get(e.item).filter(|_| !paths).map(|i| i.hint.clone());
            Row { parts, hint: hint.unwrap_or_default(), indent: 0.0, chosen: n == list.chosen }
        });
        let rows = rows.collect();
        let files = &self.files;
        let project = paths && self.project.is_some();
        let note = if let Some(e) = files.failed.as_ref().filter(|_| project) {
            fill(Key::ListFailed, &[e])
        } else if project && files.listing.is_some() && !files.complete {
            fill(Key::ListLoading, &[&files.count.to_string()])
        } else if list.kind == Kind::Problems && list.items.is_empty() {
            text(Key::NoProblems).into()
        } else if list.kind != Kind::Line && list.found.is_empty() && files.matching.is_none() {
            text(Key::ListNone).into()
        } else if project {
            fill(Key::ListCount, &[&files.count.to_string()])
        } else if paths {
            text(Key::NoProject).into()
        } else {
            String::new()
        };
        ui.set_list_note(note.into());
        self.lines.list.show(rows);
    }

    /// The panel with the keys that can follow, after the first of a sequence.
    pub(super) fn show_next_keys(&mut self, next: &[&Binding], pressed: usize) {
        let platform = self.applied.keymap.platform();
        let row = |b: &&Binding| {
            let keys: Vec<_> = b.keys[pressed..].iter().map(|k| k.display(platform)).collect();
            let name = commands::find(&b.command).map_or(b.command.as_str(), |c| text(c.name));
            let parts = vec![(name.to_owned(), false, false)];
            Row { parts, hint: keys.join(" "), ..Row::default() }
        };
        self.lines.next_keys.show(next.iter().take(ROWS).map(row).collect());
    }

    #[cfg(test)]
    pub fn list_lines(&self) -> Vec<String> {
        self.lines.list.text()
    }
}
