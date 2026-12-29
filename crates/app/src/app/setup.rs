//! Puts settings, theme and shortcuts into effect, at the start and whenever they
//! change, touching only what is different.

use super::{App, Message, Question, Travel};
use crate::{
    config::{self, Applied, Autosave, Change, Prefs},
    paint::Style,
    strings::{self, Key, fill, plural_with, text},
    theme::{Color, Theme},
    ui::{Colors, Labels, Shell},
};
use editor_settings::{Error, Problem, Value};
use editor_text::Document;
use slint::Global;
use std::{sync::Arc, time::Duration};

/// Files that were just read need no second look when the window gets the focus.
const FRESH: Duration = Duration::from_secs(1);
/// Files save themselves this long after the last change, if the settings say so.
pub(super) const AUTOSAVE: Duration = Duration::from_secs(1);

fn rgb([r, g, b]: Color) -> slint::Color {
    slint::Color::from_rgb_u8(r, g, b)
}

pub(super) fn style(prefs: &Prefs, zoom: i32) -> Style {
    Style {
        font: prefs.font.clone(),
        size: (prefs.size + zoom as f32).clamp(6.0, 72.0),
        line_height: prefs.line_height,
        tab: prefs.tab,
    }
}

pub(super) fn set_labels(ui: &Shell) {
    let labels = Labels::get(ui);
    macro_rules! set {
        ($($set:ident: $key:ident,)*) => { $(labels.$set(text(Key::$key).into());)* };
    }
    set! {
        set_editor: EditorLabel,
        set_about: About,
        set_path_hint: PathHint,
        set_unsaved: Unsaved,
        set_close_symbol: CloseSymbol,
        set_find_hint: FindHint,
        set_project_hint: ProjectHint,
        set_replace_hint: ReplaceHint,
        set_case_symbol: CaseSymbol,
        set_case_label: CaseLabel,
        set_word_symbol: WordSymbol,
        set_word_label: WordLabel,
        set_regex_symbol: RegexSymbol,
        set_regex_label: RegexLabel,
        set_next_symbol: NextSymbol,
        set_next_label: DoFindNext,
        set_previous_symbol: PreviousSymbol,
        set_previous_label: DoFindPrevious,
        set_close_label: DoCloseSearch,
        set_replace_one: ReplaceOne,
        set_replace_all: ReplaceAll,
        set_terminal: TerminalLabel,
        set_terminal_new: TerminalNew,
        set_terminal_new_label: DoNewTerminal,
        set_terminal_hide_label: DoHideTerminal,
        set_terminal_bell: TerminalBell,
    }
    labels.set_about_text(strings::about().into());
}

fn set_colors(ui: &Shell, theme: &Theme) {
    let colors = Colors::get(ui);
    colors.set_dark(theme.dark);
    colors.set_background(rgb(theme.background));
    colors.set_active_line(rgb(theme.active_line));
    colors.set_cursor(rgb(theme.cursor));
    colors.set_panel(rgb(theme.panel));
    colors.set_panel_text(rgb(theme.panel_text));
    colors.set_panel_text_active(rgb(theme.panel_text_active));
    colors.set_muted(rgb(theme.muted));
    colors.set_raised(rgb(theme.raised));
    colors.set_accent(rgb(theme.accent));
    colors.set_selection(rgb(theme.selection));
    colors.set_focus(rgb(theme.focus));
    colors.set_divider(rgb(theme.divider));
}

impl App {
    /// The first time, everything is new.
    pub(super) fn settle_in(&mut self, ui: &Shell) {
        set_colors(ui, &self.applied.theme);
        self.size_terminal();
        self.work.set_tabs(self.applied.prefs.tab, self.applied.prefs.spaces);
        self.tell_problems();
        self.ask_for_trust();
    }

    pub(super) fn apply(&mut self, new: Applied) {
        let old = std::mem::replace(&mut self.applied, new);
        let new = &self.applied;
        if old.prefs.motion != new.prefs.motion {
            self.motion = None;
        }
        if (old.prefs.tab, old.prefs.spaces) != (new.prefs.tab, new.prefs.spaces) {
            self.work.set_tabs(new.prefs.tab, new.prefs.spaces);
        }
        if self.preview.is_none() {
            self.show_theme(self.applied.theme.clone());
        }
        self.restyle();
        if self.applied.language != old.language {
            self.speak(old.problems == self.applied.problems);
        }
        if self.applied.problems != old.problems {
            self.tell_problems();
        }
        self.ask_for_trust();
    }

    /// Says everything again, in another language.
    fn speak(&mut self, quiet: bool) {
        strings::install(self.applied.language.clone());
        if let Some(ui) = self.ui.upgrade() {
            set_labels(&ui);
        }
        // Texts made earlier would stay in the old one.
        self.close_list();
        if let Some(question) = self.question.take() {
            self.ask(question);
        }
        if quiet {
            self.status = text(Key::Ready).into();
        }
    }

    /// Takes over font and size. Lines are laid out again only if something changed.
    pub(super) fn restyle(&mut self) {
        self.size_terminal();
        let before = self.painter.font_missing();
        self.painter.set_style(style(&self.applied.prefs, self.zoom));
        if self.painter.font_missing() && !before {
            self.status = fill(Key::FontMissing, &[&self.applied.prefs.font]);
        }
    }

    /// Text keeps its layout, so this only draws again.
    pub(super) fn show_theme(&mut self, theme: Arc<Theme>) {
        if self.painter.theme != theme {
            if let Some(ui) = self.ui.upgrade() {
                set_colors(&ui, &theme);
            }
            self.painter.theme = theme;
            self.recolor_terminals();
        }
    }

    /// Mistakes in the files are mentioned, and never in the way.
    fn tell_problems(&mut self) {
        let all: &[Problem] = &self.applied.problems;
        if self.painter.font_missing() {
            self.status = fill(Key::FontMissing, &[&self.applied.prefs.font]);
        }
        if let Some(first) = all.first() {
            let first = strings::problem(first);
            self.status = match all.len() {
                1 => first,
                n => plural_with(Key::MoreProblems, n - 1, &[&first, &(n - 1).to_string()]),
            };
        }
    }

    pub(super) fn change(&mut self, change: Change) {
        self.changes.push_back(change);
        self.run_changes();
    }

    /// Files are read and written on another thread, one after the other.
    pub(super) fn run_changes(&mut self) {
        if self.changes.is_empty() {
            return;
        }
        let Some(mut config) = self.config.take() else { return };
        let changes = std::mem::take(&mut self.changes);
        self.in_background(move |send| {
            let mut error = None;
            for change in changes {
                error = config.change(change).err().or(error);
            }
            let applied = config.applied();
            send(Message::Configured { config, applied, error });
        });
    }

    pub(super) fn configured(&mut self, applied: Applied, error: Option<Error>) {
        self.config_read = self.now();
        self.apply(applied);
        if let Some(e) = error {
            let reason = match e {
                Error::Io(e) => e.to_string(),
                Error::NotEditable => text(Key::NotEditable).into(),
                Error::ChangedOnDisk => text(Key::ChangedOnDisk).into(),
                Error::NoUserFile => text(Key::NoPath).into(),
                Error::UnknownSetting | Error::InvalidValue => text(Key::BadValue).into(),
            };
            self.status = fill(Key::NotChanged, &[&reason]);
        }
        self.run_changes();
    }

    // Themes.

    /// Shows a theme from the list for now.
    pub(super) fn preview_theme(&mut self, name: String) {
        self.preview = Some(name.clone());
        let paths = self.paths.clone();
        self.in_background(move |send| {
            let theme = Arc::new(config::load_theme(&paths, &name).0);
            send(Message::Previewed { name, theme });
        });
    }

    pub(super) fn previewed(&mut self, name: &str, theme: Arc<Theme>) {
        // Another one may have been wanted since.
        if self.preview.as_deref() == Some(name) {
            self.show_theme(theme);
        }
    }

    /// Ends looking at themes: `Some` keeps this one, `None` goes back.
    pub(super) fn end_preview(&mut self, keep: Option<String>) {
        self.preview = None;
        match keep {
            Some(name) => self.change(Change::Set("appearance.theme", Value::Str(name))),
            None => self.show_theme(self.applied.theme.clone()),
        }
    }

    // Trust.

    pub(super) fn ask_for_trust(&mut self) {
        // A question that is already open goes first; this one comes after it.
        if self.applied.wants_trust && !self.trust_asked && self.question.is_none() {
            self.trust_asked = true;
            self.ask(Question::Trust);
        }
    }

    pub(super) fn trust(&mut self, trusted: bool) {
        let Some(project) = &self.project else {
            self.status = text(Key::NoProject).into();
            return;
        };
        let name = super::files::name_of(project);
        self.status = fill(if trusted { Key::Trusted } else { Key::Untrusted }, &[&name]);
        self.trust_asked = true;
        self.change(Change::Trust(trusted));
    }

    // Things that happen beside typing.

    pub(super) fn focus_changed(&mut self, active: bool) {
        if active {
            // And the settings of the system.
            self.ask_system();
            // Someone may have changed the files in another program.
            if self.now().saturating_sub(self.config_read) > FRESH {
                self.change(Change::Reload);
            }
            return;
        }
        if self.applied.prefs.autosave == Autosave::OnFocusChange {
            self.save_all(true);
        }
        self.keep_session();
    }

    fn can_autosave(&self) -> bool {
        self.work.files().any(|(id, d)| {
            d.path().is_some()
                && d.has_unsaved_changes()
                && !self.held.contains(&id)
                && !self.saving.contains(&id)
        })
    }

    /// Time until files should be saved, if any should.
    pub(super) fn autosave_wait(&self, now: Duration) -> Option<Duration> {
        let wanted = self.applied.prefs.autosave == Autosave::AfterDelay && self.can_autosave();
        wanted.then(|| (self.last_edit + AUTOSAVE).saturating_sub(now))
    }

    pub(super) fn save_all(&mut self, quiet: bool) {
        let unsaved = |(id, d): (_, &Document)| (d.path().is_some() && d.has_unsaved_changes()).then_some(id);
        let files: Vec<_> = self.work.files().filter_map(unsaved).collect();
        for file in files {
            if self.saving.contains(&file) || (quiet && self.held.contains(&file)) {
                continue;
            }
            if quiet {
                self.start_save(file, None, false, true);
            } else {
                self.held.remove(&file);
                self.save(file, None, false);
            }
        }
    }

    pub(super) fn first_drawing(&mut self) {
        let now = self.now();
        let from = self.report.end();
        self.report.add(Key::StepDraw, from, now, false);
        self.report.drawn = Some(now);
    }

    pub(super) fn show_report(&mut self) {
        let document = Document::with_text(&self.report.text(), &self.recovery);
        let id = self.add(document);
        self.names.insert(id, text(Key::ReportTitle).into());
        self.refresh(Travel::Jump);
    }
}
