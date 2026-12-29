//! The panel with the terminals. The programs, their threads and their screens are in
//! `editor-terminal`; here their rows become images, and keys and the mouse go to them.
//!
//! A program can print far more than anyone can see. Whatever comes between two drawings
//! is drawn once, the pause after a drawing grows with the time it took, and terminals
//! that nobody sees do not even wake this thread for new output.

use super::{App, DOUBLE_CLICK, FRAME, Message, Place, Travel, draw::hash, draw::update};
use crate::{
    keys::{self, Press},
    paint::RowLook,
    strings::{Key, fill, text},
    ui::{RowUi, Shell, TabUi},
};
use editor_terminal::{
    self as terminal, Attrs, Closing, CommandLine, CursorShape, Error, Event, Exit, Mods, MouseButton,
    MouseEvent, MouseKind, MouseMode, Options, Scroll, SelectionKind, Side, Size, Snapshot, Terminal,
};
use slint::{
    Image, Rgb8Pixel, SharedPixelBuffer, VecModel,
    language::{KeyEvent, KeyboardModifiers, PointerEvent, PointerEventButton, PointerEventKind},
};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// The tabs and the edge above the rows, and the space around these, as in `ui.rs`.
const ABOVE: f32 = 29.0 + 4.0;
const BESIDE: f32 = 8.0;
/// What the editor keeps, however large the panel should be.
const EDITOR: f32 = 80.0;
/// The pause after a drawing is this many times as long as the drawing took. Typing in the
/// editor then waits for no more than a small part of the time.
const REST: u32 = 4;
/// The field for screen readers follows once the output pauses this long, or in the end
/// after the longer time. Slint lays out all of its text each time.
const PAUSE: Duration = Duration::from_millis(300);
const PATIENCE: Duration = Duration::from_secs(3);
/// How long closing the window may wait for programs to end. They get a moment to do so by
/// themselves and are killed then, so this is only for a system that is stuck.
const END: Duration = Duration::from_secs(1);
/// Mouse reports or arrow keys sent for one turn of the wheel.
const MOST_STEPS: i32 = 12;

/// What to run instead of the user's shell, for tests and the timed test.
#[derive(Clone, Default)]
pub struct Launch {
    pub command: Option<CommandLine>,
    pub env: Vec<(OsString, OsString)>,
}

struct Tab {
    id: u64,
    /// Not here until it has started.
    terminal: Option<Terminal>,
    /// The name of its program, and what the program calls itself.
    name: String,
    title: Option<String>,
    bell: bool,
    ended: Option<Exit>,
    /// Keys pressed before it had started.
    early: Vec<Press>,
    /// Set by its thread when there is something to look at.
    woken: Arc<AtomicBool>,
}

impl Tab {
    fn is_woken(&self) -> bool {
        self.terminal.is_some() && self.woken.load(Ordering::Acquire)
    }
}

pub(super) struct Started {
    id: u64,
    name: String,
    result: Result<Terminal, Error>,
}

/// What a pressed mouse button does until it is released.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    /// The program gets its moves.
    Program(MouseButton),
    /// It selects; this is where the pointer is, in window pixels.
    Select(f32, f32),
}

pub(super) struct Panel {
    launch: Launch,
    open: bool,
    /// Typing goes to the terminal rather than to the editor. Other fields can have the
    /// focus for a while; it comes back here from them.
    pub home: bool,
    /// As wanted, in window pixels; a small window gives less.
    height: f32,
    size: Size,
    /// Height of a row in window pixels.
    line: f32,
    tabs: Vec<Tab>,
    shown: usize,
    next_id: u64,

    snapshot: Snapshot,
    /// What each row shows, with the hash of all that decides how it looks.
    rows: Vec<(u64, Image)>,
    images: Rc<VecModel<RowUi>>,
    titles: Rc<VecModel<TabUi>>,
    /// While this is the same, only changed rows are looked at.
    basis: u64,
    cursor: Option<usize>,
    mouse: MouseMode,
    /// The wheel belongs to the program, which has no history to look at.
    wheel_taken: bool,
    /// Not drawn again before this time.
    next: Duration,
    /// Unfinished input-method text.
    compose: String,

    /// What the hidden field holds, and where its cursor is.
    page: (String, usize),
    /// First and last change since the field was filled.
    behind: Option<(Duration, Duration)>,

    held: Option<Held>,
    /// The cell of the last mouse report.
    pointer: (usize, usize),
    clicks: (Duration, u32, usize, usize),
    /// Part of a line that the wheel has turned.
    turned: f32,

    closing: Vec<Closing>,
    ending: bool,
    /// Drawings and the time they took, for tests and the timed test.
    work: (u32, Duration),
}

impl Panel {
    pub(super) fn new(launch: Launch) -> Self {
        Self {
            launch,
            open: false,
            home: false,
            height: 260.0,
            size: Size::new(10, 80),
            line: 1.0,
            tabs: Vec::new(),
            shown: 0,
            next_id: 0,
            snapshot: Snapshot::default(),
            rows: Vec::new(),
            images: Rc::default(),
            titles: Rc::default(),
            basis: 0,
            cursor: None,
            mouse: MouseMode::Off,
            wheel_taken: false,
            next: Duration::ZERO,
            compose: String::new(),
            page: (String::new(), 0),
            behind: None,
            held: None,
            pointer: (0, 0),
            clicks: (Duration::ZERO, 0, 0, 0),
            turned: 0.0,
            closing: Vec::new(),
            ending: false,
            work: (0, Duration::ZERO),
        }
    }

    pub(super) fn connect(&self, ui: &Shell) {
        ui.set_terminal_rows(self.images.clone().into());
        ui.set_terminal_tabs(self.titles.clone().into());
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.shown)
    }

    fn terminal(&self) -> Option<&Terminal> {
        self.tab()?.terminal.as_ref()
    }

    /// The pointer is above or below the rows during a selection.
    pub(super) fn outside(&self) -> bool {
        let height = self.snapshot.rows as f32 * self.line;
        matches!(self.held, Some(Held::Select(_, y)) if !(0.0..height).contains(&y))
    }

    /// Time until something must be done here, if anything must.
    pub(super) fn wait(&self, now: Duration) -> Option<Duration> {
        let woken = self.tabs.iter().any(Tab::is_woken).then(|| self.next.saturating_sub(now));
        let field = self.behind.filter(|_| self.open && self.home && self.compose.is_empty());
        let field = field.map(|(first, last)| (last + PAUSE).min(first + PATIENCE).saturating_sub(now));
        [woken, field].into_iter().flatten().min()
    }
}

/// Reads an address around a column: a link the program marked, or one in the text.
fn link_at(cells: &[terminal::Cell], at: usize) -> Option<String> {
    let cell = cells.get(at)?;
    if let Some(link) = cell.extra.as_ref().and_then(|e| e.link.as_ref()) {
        return Some(link.to_string());
    }
    let part = |c: &terminal::Cell| !c.ch.is_whitespace() && !"\"'<>`|{}".contains(c.ch);
    let from = cells[..at].iter().rposition(|c| !part(c)).map_or(0, |n| n + 1);
    let to = cells[at..].iter().position(|c| !part(c)).map_or(cells.len(), |n| at + n);
    let word: Vec<char> = cells.get(from..to)?.iter().map(|c| c.ch).collect();
    // Something can be in front, as in `(https://`.
    let starts = |n: &usize| {
        let rest: String = word[*n..].iter().take(8).collect();
        ["https://", "http://", "file://"].iter().any(|s| rest.starts_with(s))
    };
    let start = (0..word.len()).filter(starts).filter(|n| from + n <= at).last()?;
    let link: String = word[start..].iter().collect();
    Some(link.trim_end_matches(|c| ".,;:!?)]".contains(c)).into())
}

fn mods(m: &KeyboardModifiers) -> Mods {
    let mac = cfg!(target_os = "macos");
    Mods { shift: m.shift, alt: m.alt, ctrl: if mac { m.meta } else { m.control } }
}

fn status_of(exit: Exit) -> String {
    match (exit.code, exit.signal) {
        (Some(code), _) => code.to_string(),
        (_, Some(signal)) => fill(Key::TerminalSignal, &[&signal.to_string()]),
        _ => text(Key::TerminalUnknown).into(),
    }
}

fn program_name(program: &Path) -> String {
    program.file_stem().unwrap_or(program.as_os_str()).to_string_lossy().into_owned()
}

impl App {
    // Where typing goes.

    /// Takes the keyboard to the editor or the terminal.
    pub(super) fn go_home(&mut self, terminal: bool) {
        self.set_home(terminal);
        self.focus_home();
    }

    /// Back from another field to where typing went before.
    pub(super) fn focus_home(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.panel.home { ui.invoke_focus_terminal() } else { ui.invoke_focus_editor() }
    }

    pub(super) fn set_home(&mut self, terminal: bool) {
        let home = terminal && self.panel.open;
        if self.panel.home == home {
            return;
        }
        self.panel.home = home;
        self.panel.compose.clear();
        self.compose.clear();
        self.last_input = self.now();
        self.tell_focus();
        if home && let Some(ui) = self.ui.upgrade() {
            // A screen reader reads the field as soon as it has the focus.
            self.fill_field(&ui);
        }
    }

    /// Programs can ask to be told whether they have the focus.
    pub(super) fn tell_focus(&mut self) {
        let focused = self.panel.home && self.window_active;
        if let Some(terminal) = self.panel.terminal() {
            // It can only fail if the program does not read, and then it does not care.
            let _ = terminal.focus(focused);
        }
    }

    // Opening and closing.

    pub(super) fn toggle_terminal(&mut self) {
        if self.panel.open && self.panel.home {
            return self.hide_terminal();
        }
        if self.panel.tabs.is_empty() {
            return self.new_terminal();
        }
        self.show_panel();
    }

    fn show_panel(&mut self) {
        self.panel.open = true;
        self.show_terminal(self.panel.shown);
        self.go_home(true);
    }

    pub(super) fn hide_terminal(&mut self) {
        // The field must not have the focus when it becomes invisible.
        if self.panel.home {
            self.go_home(false);
        }
        self.panel.open = false;
        self.panel.held = None;
        self.watch();
    }

    /// Only the terminal that can be seen reports output.
    fn watch(&mut self) {
        let shown = self.panel.open.then_some(self.panel.shown);
        for (n, tab) in self.panel.tabs.iter_mut().enumerate() {
            if let Some(terminal) = &tab.terminal {
                terminal.watch(Some(n) == shown);
                // Looking once more makes sure that the next wake-up comes.
                tab.woken.store(true, Ordering::Release);
            }
        }
    }

    pub(super) fn show_terminal(&mut self, n: usize) {
        let n = n.min(self.panel.tabs.len().saturating_sub(1));
        if self.panel.home && n != self.panel.shown {
            let _ = self.panel.terminal().map(|t| t.focus(false));
        }
        self.panel.shown = n;
        self.panel.held = None;
        self.panel.compose.clear();
        if let Some(tab) = self.panel.tabs.get_mut(n) {
            tab.bell = false;
        }
        self.watch();
        self.fit_terminal();
        self.tell_focus();
        // It is drawn as a whole; the images of the other one are of no use.
        self.panel.basis = 0;
        self.panel.next = Duration::ZERO;
    }

    pub(super) fn new_terminal(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.panel.open = true;
        ui.set_terminal_visible(true);
        self.arrange(&ui);
        let id = self.panel.next_id;
        self.panel.next_id += 1;
        let woken = Arc::new(AtomicBool::new(false));
        self.panel.tabs.push(Tab {
            id,
            terminal: None,
            name: text(Key::TerminalStarting).into(),
            title: None,
            bell: false,
            ended: None,
            early: Vec::new(),
            woken: woken.clone(),
        });
        self.show_terminal(self.panel.tabs.len() - 1);
        self.go_home(true);

        let prefs = &self.applied.prefs;
        let shell = (!prefs.shell.is_empty()).then(|| CommandLine::new(&prefs.shell, [""; 0]));
        let options = Options {
            command: self.panel.launch.command.clone().or(shell),
            working_folder: self.terminal_folder(),
            env: self.panel.launch.env.clone(),
            size: self.panel.size,
            config: terminal::Config { scrollback: prefs.history, colors: Some(self.terminal_colors()) },
        };
        let weak = self.ui.clone();
        // Starting a program takes a few milliseconds, or longer on a busy system.
        self.in_background(move |send| {
            let program = options.command.as_ref().map(|c| c.program.clone());
            let program = program.unwrap_or_else(|| terminal::default_shell().program);
            let result = Terminal::spawn(options, move || {
                woken.store(true, Ordering::Release);
                // It fails only without an event loop, which then has nothing to draw.
                let _ = weak.upgrade_in_event_loop(|ui| ui.invoke_terminal_news());
            });
            send(Message::Started(Started { id, name: program_name(Path::new(&program)), result }));
        });
    }

    /// The project, or else the folder of the open file.
    fn terminal_folder(&self) -> Option<PathBuf> {
        let file = || self.work.focused().1.path().and_then(Path::parent).map(PathBuf::from);
        self.project.clone().or_else(file)
    }

    fn terminal_colors(&self) -> [(u8, u8, u8); 3] {
        let theme = &self.painter.theme;
        [theme.text, theme.background, theme.cursor].map(|[r, g, b]| (r, g, b))
    }

    /// Programs are told these when they ask, to choose light or dark colours.
    pub(super) fn recolor_terminals(&mut self) {
        let colors = self.terminal_colors();
        for terminal in self.panel.tabs.iter().filter_map(|t| t.terminal.as_ref()) {
            terminal.screen().set_colors(colors);
        }
    }

    /// Text of a terminal is as large as that of the editor, unless its setting says more.
    pub(super) fn size_terminal(&mut self) {
        let prefs = &self.applied.prefs;
        let size = if prefs.terminal_size > 0.0 { prefs.terminal_size } else { prefs.size };
        self.painter.set_grid_size((size + self.zoom as f32).clamp(6.0, 72.0));
    }

    pub(super) fn started(&mut self, started: Started) {
        let Started { id, name, result } = started;
        let n = self.panel.tabs.iter().position(|t| t.id == id);
        match (result, n) {
            (Ok(terminal), Some(n)) if !self.panel.ending => {
                // The panel may have changed since.
                let _ = terminal.resize(self.panel.size);
                let tab = &mut self.panel.tabs[n];
                tab.name = name;
                for press in std::mem::take(&mut tab.early) {
                    let _ = send(&terminal, press);
                }
                tab.terminal = Some(terminal);
                self.watch();
                self.tell_focus();
            }
            // Its tab was closed before it had started.
            (Ok(terminal), _) => self.end_terminal(terminal),
            (Err(e), n) => {
                self.status = match e {
                    Error::WorkingFolder(folder) => fill(Key::TerminalNoFolder, &[&folder.to_string_lossy()]),
                    Error::Pty(e) | Error::Spawn(e) => fill(Key::TerminalNotStarted, &[&e.to_string()]),
                    Error::InputFull => text(Key::TerminalBusy).into(),
                };
                if let Some(n) = n {
                    self.close_terminal(n);
                }
            }
        }
    }

    pub(super) fn close_terminal(&mut self, n: usize) {
        if n >= self.panel.tabs.len() {
            return;
        }
        let tab = self.panel.tabs.remove(n);
        if let Some(terminal) = tab.terminal {
            self.end_terminal(terminal);
        }
        if n == self.panel.shown {
            // The copy of its screen is not needed either.
            self.panel.snapshot = Snapshot::default();
        }
        if self.panel.tabs.is_empty() {
            self.hide_terminal();
            self.panel.rows = Vec::new();
            update(&self.panel.images, Vec::new());
        } else {
            let shown = self.panel.shown;
            self.show_terminal(if n < shown { shown - 1 } else { shown });
        }
    }

    pub(super) fn close_shown_terminal(&mut self) {
        if self.panel.open {
            let home = self.panel.home;
            self.close_terminal(self.panel.shown);
            if home {
                self.focus_home();
            }
        }
    }

    fn end_terminal(&mut self, terminal: Terminal) {
        self.panel.closing.retain(|c| !c.is_done());
        self.panel.closing.push(terminal.close());
    }

    /// Asks all programs to end, because the window is closing.
    pub(super) fn end_terminals(&mut self) {
        self.panel.ending = true;
        for tab in std::mem::take(&mut self.panel.tabs) {
            if let Some(terminal) = tab.terminal {
                self.end_terminal(terminal);
            }
        }
        self.panel.closing.iter().for_each(Closing::hurry);
    }

    /// Nothing may be left running once we are gone, and nobody else would see to it.
    pub(super) fn wait_for_terminals(&mut self) {
        let start = Instant::now();
        self.panel.closing.iter().for_each(Closing::hurry);
        for closing in std::mem::take(&mut self.panel.closing) {
            closing.wait(END.saturating_sub(start.elapsed()));
        }
    }

    pub(super) fn next_terminal(&mut self, step: isize) {
        let count = self.panel.tabs.len() as isize;
        if count > 0 {
            self.panel.shown = self.panel.shown.min(count as usize - 1);
            let n = (self.panel.shown as isize + step).rem_euclid(count);
            self.panel.open = true;
            self.show_terminal(n as usize);
            self.go_home(true);
        }
    }

    pub(super) fn terminal_tab_chosen(&mut self, n: usize) {
        self.show_terminal(n);
        self.go_home(true);
        self.refresh(Travel::Glide);
    }

    pub(super) fn terminal_tab_closed(&mut self, n: usize) {
        self.close_terminal(n);
        self.focus_home();
        self.refresh(Travel::Glide);
    }

    // Layout.

    /// Gives the panel its height and the terminal its size. The search bar and its results
    /// stay right below the text, because they are about it; the panel comes after them and
    /// makes room when the window is small.
    pub(super) fn arrange_terminal(&mut self, ui: &Shell) {
        if ui.get_terminal_visible() != self.panel.open {
            ui.set_terminal_visible(self.panel.open);
        }
        if !self.panel.open {
            return;
        }
        let line = self.painter.grid.line as f32 / self.scale;
        let room = ui.get_area_height() + ui.get_terminal_height();
        let height = self.panel.height.min(room - EDITOR).max(ABOVE + 2.0 * line).round();
        if height != ui.get_terminal_height() {
            ui.set_terminal_height(height);
        }
        self.panel.line = line;
        ui.set_terminal_row_height(line);
        let count = |pixels: f32, size: u32| (pixels * self.scale / size as f32) as u16;
        let grid = &self.painter.grid;
        let size = Size {
            rows: count(height - ABOVE, grid.line).max(1),
            cols: count(ui.get_area_width() - BESIDE, grid.cell).max(2),
            cell_width: grid.cell as u16,
            cell_height: grid.line as u16,
        };
        if size != self.panel.size {
            self.panel.size = size;
            self.fit_terminal();
        }
    }

    /// Only the visible terminal follows at once: each new size makes a program draw anew.
    fn fit_terminal(&mut self) {
        let size = self.panel.size;
        if let Some(terminal) = self.panel.terminal()
            && terminal.screen().size() != size
        {
            let _ = terminal.resize(size);
        }
    }

    pub fn drag_terminal(&mut self, by: f32) {
        // From what it is, not from what a small window did not allow.
        let height = self.ui.upgrade().map_or(self.panel.height, |ui| ui.get_terminal_height());
        self.panel.height = (height - by).clamp(60.0, 4000.0);
        self.refresh(Travel::Jump);
    }

    // Drawing.

    /// Does what is due now, and leaves the rest to the timer.
    pub(super) fn terminal_tick(&mut self, ui: &Shell) {
        let now = self.now();
        if self.panel.next <= now && self.panel.tabs.iter().any(Tab::is_woken) {
            for n in (0..self.panel.tabs.len()).rev() {
                let hidden = !self.panel.open || n != self.panel.shown;
                let tab = &mut self.panel.tabs[n];
                if hidden && tab.is_woken() {
                    tab.woken.store(false, Ordering::Release);
                    let events = tab.terminal.as_mut().map(Terminal::events);
                    self.terminal_events(n, events.unwrap_or_default());
                }
            }
            self.panel.next = now + FRAME;
            if self.panel.open && self.panel.tab().is_some_and(Tab::is_woken) {
                self.draw_terminal(ui);
            }
            self.draw_terminal_tabs(ui);
        }
        if self.panel.behind.is_some() && self.panel.wait(now) == Some(Duration::ZERO) {
            self.fill_field(ui);
        }
    }

    /// Part of every refresh: draws the terminal if anything but its contents changed.
    pub(super) fn refresh_terminal(&mut self, ui: &Shell) {
        self.draw_terminal_tabs(ui);
        if !self.panel.open {
            return;
        }
        let live = self.panel.home && self.window_active;
        let id = self.panel.tab().map(|t| t.id);
        let theme = &self.painter.theme.name;
        let basis =
            hash((id, self.painter.grid.version, theme, live, self.panel.size.rows, self.panel.size.cols));
        if self.panel.basis != basis {
            self.panel.basis = basis;
            ui.set_terminal_live(self.panel.home);
            self.draw_terminal_rows(ui, true);
        }
    }

    pub(super) fn draw_terminal(&mut self, ui: &Shell) {
        self.draw_terminal_rows(ui, false);
    }

    /// Takes over what the terminal shows, and draws the rows that look different.
    fn draw_terminal_rows(&mut self, ui: &Shell, all: bool) {
        let start = Instant::now();
        let n = self.panel.shown;
        let Some(tab) = self.panel.tabs.get_mut(n) else { return };
        let Some(terminal) = &mut tab.terminal else {
            // Nothing of another terminal may be seen while this one starts.
            self.panel.snapshot = Snapshot::default();
            self.panel.rows.clear();
            return update(&self.panel.images, Vec::new());
        };
        tab.woken.store(false, Ordering::Release);
        let events = terminal.update(&mut self.panel.snapshot);
        let modes = terminal.screen().modes();
        self.panel.mouse = modes.mouse;
        self.panel.wheel_taken =
            modes.mouse != MouseMode::Off || modes.alternate_screen && modes.alternate_scroll;
        let running = tab.ended.is_none();

        let live = self.panel.home && self.window_active;
        let snapshot = &self.panel.snapshot;
        let cursor = snapshot.cursor;
        let at = (cursor.visible && running).then_some(cursor.row);
        let version = (self.painter.grid.version, hash(&self.painter.theme.name));
        let all = all || self.panel.rows.len() != snapshot.rows;
        let mut wanted = vec![all; snapshot.rows];
        for row in snapshot.changed.iter().copied().chain(at).chain(self.panel.cursor) {
            wanted.get_mut(row).into_iter().for_each(|w| *w = true);
        }
        let old = std::mem::take(&mut self.panel.rows);
        let mut composed = Vec::new();
        for (row, wanted) in wanted.into_iter().enumerate() {
            if let Some(same) = old.get(row).filter(|_| !wanted) {
                self.panel.rows.push(same.clone());
                continue;
            }
            let mut cells = snapshot.row(row);
            let mut look = RowLook { selected: snapshot.selected[row], cursor: None };
            if at == Some(row) {
                let mut col = cursor.col.min(snapshot.cols.saturating_sub(1));
                if !self.panel.compose.is_empty() {
                    composed = cells.to_vec();
                    col = compose(&mut composed, col, &self.panel.compose, |c| self.painter.is_wide(c));
                    cells = &composed;
                }
                look.cursor = Some((col, if live { cursor.shape } else { CursorShape::HollowBlock }));
            }
            let key = hash((cells, look, version));
            // Scrolled output has most rows already, only elsewhere.
            let known = old.get(row).filter(|o| o.0 == key).or_else(|| old.iter().find(|o| o.0 == key));
            let known = known.or_else(|| self.panel.rows.iter().find(|r| r.0 == key));
            let image = known.map(|k| k.1.clone()).unwrap_or_else(|| {
                let pixels = self.painter.terminal_row(cells, look);
                let line = self.painter.grid.line;
                Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
                    &pixels.data,
                    pixels.width,
                    line,
                ))
            });
            self.panel.rows.push((key, image));
        }
        drop(composed);
        let rows = self.panel.rows.iter().map(|r| RowUi { source: r.1.clone(), active: false });
        update(&self.panel.images, rows.collect());

        let moved = self.panel.cursor != at || !self.panel.snapshot.changed.is_empty();
        self.panel.cursor = at;
        // Windows of input methods open at the cursor.
        ui.set_terminal_caret_x(cursor.col as f32 * self.painter.grid.cell as f32 / self.scale);
        ui.set_terminal_caret_y(cursor.row as f32 * self.painter.grid.line as f32 / self.scale);
        let now = self.now();
        if moved || all {
            let first = self.panel.behind.map_or(now, |b| b.0);
            self.panel.behind = Some((first, now));
        }
        let took = start.elapsed();
        self.panel.next = now + FRAME.max(took * REST);
        self.panel.work.0 += 1;
        self.panel.work.1 += took;
        self.terminal_events(n, events);
    }

    fn draw_terminal_tabs(&mut self, ui: &Shell) {
        let shown = self.panel.shown;
        let tabs = self.panel.tabs.iter().enumerate().map(|(n, tab)| {
            let title = tab.title.as_ref().filter(|t| !t.trim().is_empty()).unwrap_or(&tab.name);
            let title = match tab.ended {
                Some(exit) => fill(Key::TerminalExit, &[title, &status_of(exit)]),
                None => title.clone(),
            };
            TabUi {
                close_label: fill(Key::CloseTab, &[&title]).into(),
                title: title.into(),
                active: n == shown,
                unsaved: tab.bell,
            }
        });
        update(&self.panel.titles, tabs.collect());
        let note = match self.panel.snapshot.scrolled {
            0 => String::new(),
            n => fill(Key::TerminalBack, &[&n.to_string()]),
        };
        if ui.get_terminal_note() != note.as_str() {
            ui.set_terminal_note(note.into());
        }
    }

    fn terminal_events(&mut self, n: usize, events: Vec<Event>) {
        for event in events {
            let watched = self.panel.open && n == self.panel.shown;
            let Some(tab) = self.panel.tabs.get_mut(n) else { return };
            match event {
                Event::TitleChanged => {
                    tab.title = tab.terminal.as_ref().and_then(|t| t.screen().title());
                }
                Event::Bell => tab.bell = true,
                Event::Clipboard { text: new, .. } => {
                    // Whoever controls the clipboard controls what is pasted next.
                    let Some(ui) = self.ui.upgrade() else { continue };
                    if self.applied.prefs.clipboard_write {
                        ui.invoke_copy_text(new.into());
                    } else {
                        self.status = text(Key::TerminalClipboard).into();
                        self.draw_panels(&ui);
                    }
                }
                Event::Exited(exit) if exit.code == Some(0) => {
                    self.close_terminal(n);
                    // The space it leaves goes to the editor.
                    return self.refresh(Travel::Jump);
                }
                Event::Exited(exit) => {
                    tab.ended = Some(exit);
                    if watched && let Some(ui) = self.ui.upgrade() {
                        self.status = text(Key::TerminalEnded).into();
                        self.draw_panels(&ui);
                        // Without the cursor.
                        self.draw_terminal(&ui);
                    }
                }
            }
        }
    }

    /// Draws at once what the user did, such as scrolling.
    fn show_terminal_now(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.panel.open {
            self.draw_terminal(&ui);
        }
        self.draw_terminal_tabs(&ui);
        self.schedule(&ui);
    }

    // Keys and input methods.

    pub(super) fn terminal_key(&mut self, event: &KeyEvent) {
        self.set_home(true);
        let place = self.physical;
        if self.shortcut(Place::Terminal, &event.text, &event.modifiers) {
            return;
        }
        if let Some(press) = keys::to_terminal(&event.text, &event.modifiers, place) {
            self.terminal_press(press);
        }
    }

    pub(super) fn terminal_press(&mut self, press: Press) {
        let selected = self.panel.snapshot.selected.iter().any(Option::is_some);
        let (shown, scrolled) = (self.panel.shown, self.panel.snapshot.scrolled > 0);
        let Some(tab) = self.panel.tabs.get_mut(shown) else { return };
        let quiet = !std::mem::take(&mut tab.bell);
        if tab.ended.is_some() {
            if press == Press::Key(terminal::Key::Enter, Mods::NONE) {
                self.close_terminal(shown);
                self.status.clear();
                self.refresh(Travel::Jump);
            }
            return;
        }
        let Some(terminal) = &tab.terminal else { return tab.early.push(press) };
        if selected {
            terminal.screen().clear_selection();
        }
        let result = send(terminal, press);
        self.terminal_result(result);
        // Otherwise the answer of the program is what changes the screen.
        if selected || scrolled || !quiet {
            self.show_terminal_now();
        }
    }

    fn terminal_result(&mut self, result: Result<(), Error>) {
        if result.is_err() {
            self.status = text(Key::TerminalBusy).into();
            if let Some(ui) = self.ui.upgrade() {
                self.draw_panels(&ui);
            }
        }
    }

    pub(super) fn terminal_copy(&mut self) {
        let selected = self.panel.terminal().and_then(|t| t.screen().selection_text());
        if let (Some(selected), Some(ui)) = (selected, self.ui.upgrade()) {
            ui.invoke_copy_text(selected.into());
        }
    }

    pub(super) fn terminal_paste(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let new = ui.invoke_paste_text();
        if let Some(terminal) = self.panel.terminal() {
            let result = terminal.paste(&new);
            self.terminal_result(result);
        }
    }

    pub(super) fn scroll_terminal(&mut self, scroll: Scroll) {
        if let Some(terminal) = self.panel.terminal() {
            terminal.screen().scroll(scroll);
        }
        self.show_terminal_now();
    }

    pub(super) fn terminal_composing(&mut self, new: &str) {
        if self.panel.compose != new {
            self.panel.compose = new.into();
            self.show_terminal_now();
        }
    }

    /// The hidden field changed by itself: an input method finished some text, or another
    /// program typed for the user. Nothing else can be changed in a terminal.
    pub(super) fn terminal_edited(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let new = ui.get_terminal_page();
        let (old, at) = std::mem::take(&mut self.panel.page);
        self.panel.compose.clear();
        let (before, after) = old.split_at(at);
        let typed = new.strip_prefix(before).and_then(|rest| rest.strip_suffix(after)).map(str::to_owned);
        self.fill_field(&ui);
        if let Some(typed) = typed.filter(|t| !t.is_empty()) {
            self.terminal_press(Press::Text(typed));
        }
        self.show_terminal_now();
    }

    /// Copies the visible rows into the hidden field, with the cursor at its place.
    fn fill_field(&mut self, ui: &Shell) {
        self.panel.behind = None;
        let snapshot = &self.panel.snapshot;
        let (mut page, mut at) = (String::new(), 0);
        for row in 0..snapshot.rows {
            if row > 0 {
                page.push('\n');
            }
            let start = page.len();
            page.push_str(&snapshot.row_text(row));
            if row == snapshot.cursor.row {
                // The place in bytes, and spaces up to it.
                let cells = snapshot.row(row)[..snapshot.cursor.col.min(snapshot.cols)].iter();
                let cells = cells.filter(|c| !c.attrs.contains(Attrs::SPACER));
                let bytes =
                    |c: &terminal::Cell| c.ch.len_utf8() + c.extra.as_ref().map_or(0, |e| e.combining.len());
                at = start + cells.map(bytes).sum::<usize>();
                while page.len() < at {
                    page.push(' ');
                }
            }
        }
        // Empty rows below say nothing.
        let end = page.trim_end_matches('\n').len().max(at);
        page.truncate(end);
        if ui.get_terminal_page() != page.as_str() {
            ui.set_terminal_page(page.as_str().into());
        }
        if ui.get_terminal_caret() != at as i32 {
            ui.invoke_select_terminal(at as i32);
        }
        self.panel.page = (page, at);
    }

    // The mouse. Distances are in window pixels from the first cell.

    /// Row, column and half of the cell under a point, or of the nearest one.
    fn terminal_cell(&self, x: f32, y: f32) -> (usize, usize, Side) {
        let (grid, snapshot) = (&self.painter.grid, &self.panel.snapshot);
        let x = (x * self.scale / grid.cell as f32).max(0.0);
        let row = (y * self.scale / grid.line as f32).max(0.0) as usize;
        let side = if x.fract() < 0.5 { Side::Left } else { Side::Right };
        let last = snapshot.cols.saturating_sub(1);
        let side = if x as usize > last { Side::Right } else { side };
        (row.min(snapshot.rows.saturating_sub(1)), (x as usize).min(last), side)
    }

    pub(super) fn terminal_pointer(&mut self, x: f32, y: f32, event: &PointerEvent) {
        let button = match event.button {
            PointerEventButton::Left => MouseButton::Left,
            PointerEventButton::Middle => MouseButton::Middle,
            PointerEventButton::Right => MouseButton::Right,
            _ => MouseButton::None,
        };
        match event.kind {
            PointerEventKind::Down => self.terminal_pressed(x, y, button, &event.modifiers),
            PointerEventKind::Move => match self.panel.held {
                Some(Held::Select(..)) => {
                    self.panel.held = Some(Held::Select(x, y));
                    self.extend_selection();
                }
                Some(Held::Program(button)) => self.report_mouse(MouseKind::Move, button, x, y, event),
                None if self.panel.mouse == MouseMode::Motion => {
                    self.report_mouse(MouseKind::Move, MouseButton::None, x, y, event);
                }
                None => {}
            },
            _ => {
                if let Some(Held::Program(button)) = self.panel.held.take() {
                    self.report_mouse(MouseKind::Release, button, x, y, event);
                }
            }
        }
    }

    fn report_mouse(&mut self, kind: MouseKind, button: MouseButton, x: f32, y: f32, event: &PointerEvent) {
        let (row, col, _) = self.terminal_cell(x, y);
        if kind == MouseKind::Move && self.panel.pointer == (row, col) {
            return;
        }
        self.panel.pointer = (row, col);
        if let Some(terminal) = self.panel.terminal() {
            // A program that does not read loses the report, and nothing else.
            let _ = terminal.mouse(MouseEvent { kind, button, row, col, mods: mods(&event.modifiers) });
        }
    }

    fn terminal_pressed(&mut self, x: f32, y: f32, button: MouseButton, m: &KeyboardModifiers) {
        self.close_list();
        self.asked = false;
        self.set_home(true);
        let (row, col, side) = self.terminal_cell(x, y);
        if m.control && button == MouseButton::Left {
            if let Some(link) =
                (row < self.panel.snapshot.rows).then(|| link_at(self.panel.snapshot.row(row), col)).flatten()
            {
                // Untrusted, so it is only shown.
                self.status = link;
                return self.refresh(Travel::Glide);
            }
        }
        // Shift takes the mouse back from the program.
        if self.panel.mouse != MouseMode::Off && !m.shift {
            self.panel.held = Some(Held::Program(button));
            let event = MouseEvent { kind: MouseKind::Press, button, row, col, mods: mods(m) };
            let _ = self.panel.terminal().map(|t| t.mouse(event));
            self.panel.pointer = (row, col);
        } else if button == MouseButton::Left {
            let now = self.now();
            let (last, count, last_row, last_col) = self.panel.clicks;
            let again = now.saturating_sub(last) < DOUBLE_CLICK && (last_row, last_col) == (row, col);
            let count = if again && count > 0 { count % 3 + 1 } else { 1 };
            self.panel.clicks = (now, count, row, col);
            let kind = match count {
                2 => SelectionKind::Word,
                3 => SelectionKind::Line,
                _ if m.alt => SelectionKind::Block,
                _ => SelectionKind::Character,
            };
            let longer = m.shift && self.panel.snapshot.selected.iter().any(Option::is_some);
            if let Some(terminal) = self.panel.terminal() {
                let mut screen = terminal.screen();
                if longer {
                    screen.extend_selection(row, col, side);
                } else {
                    screen.start_selection(kind, row, col, side);
                }
            }
            self.panel.held = Some(Held::Select(x, y));
        }
        if let Some(tab) = self.panel.tabs.get_mut(self.panel.shown) {
            tab.bell = false;
        }
        self.refresh(Travel::Glide);
        self.show_terminal_now();
    }

    fn extend_selection(&mut self) {
        let Some(Held::Select(x, y)) = self.panel.held else { return };
        let (row, col, side) = self.terminal_cell(x, y);
        if let Some(terminal) = self.panel.terminal() {
            terminal.screen().extend_selection(row, col, side);
        }
        self.show_terminal_now();
    }

    /// Goes on selecting while the pointer is outside.
    pub(super) fn select_on(&mut self) {
        let Some(Held::Select(_, y)) = self.panel.held else { return };
        if let Some(terminal) = self.panel.terminal() {
            terminal.screen().scroll(Scroll::Lines(if y < 0.0 { 1 } else { -1 }));
        }
        let Some(Held::Select(x, y)) = self.panel.held else { return };
        let (row, col, side) = self.terminal_cell(x, y);
        if let Some(terminal) = self.panel.terminal() {
            terminal.screen().extend_selection(row, col, side);
        }
        if let Some(ui) = self.ui.upgrade() {
            self.draw_terminal(&ui);
            self.draw_terminal_tabs(&ui);
        }
    }

    pub(super) fn terminal_wheel(&mut self, x: f32, y: f32, by: f32, m: &KeyboardModifiers) {
        self.panel.turned += by * self.scale / self.painter.grid.line as f32;
        let lines = self.panel.turned as i32;
        self.panel.turned -= lines as f32;
        if lines == 0 {
            return;
        }
        if self.panel.wheel_taken && !m.shift {
            let (row, col, _) = self.terminal_cell(x, y);
            let button = if lines > 0 { MouseButton::WheelUp } else { MouseButton::WheelDown };
            let event = MouseEvent { kind: MouseKind::Press, button, row, col, mods: mods(m) };
            for _ in 0..lines.abs().min(MOST_STEPS) {
                let _ = self.panel.terminal().map(|t| t.mouse(event));
            }
            return;
        }
        self.scroll_terminal(Scroll::Lines(lines));
    }

    // For tests and the timed test.

    /// How often the terminal was drawn since the last call, and how long that took.
    pub fn terminal_work(&mut self) -> (u32, Duration) {
        std::mem::take(&mut self.panel.work)
    }

    pub fn terminal_type(&mut self, line: &str) {
        self.terminal_press(Press::Text(line.into()));
        self.terminal_press(Press::Key(terminal::Key::Enter, Mods::NONE));
    }

    pub fn terminal_interrupt(&mut self) {
        self.terminal_press(Press::Key(terminal::Key::Char('c'), Mods::CTRL));
    }
}

fn send(terminal: &Terminal, press: Press) -> Result<(), Error> {
    match press {
        Press::Key(key, mods) => terminal.key(key, mods),
        Press::Text(new) => terminal.text(&new),
    }
}

/// Puts unfinished text over the cells from `col`. Returns where the cursor is then.
fn compose(cells: &mut [terminal::Cell], col: usize, new: &str, mut wide: impl FnMut(char) -> bool) -> usize {
    let mut at = col;
    for ch in new.chars() {
        let size = if wide(ch) { 2 } else { 1 };
        if at + size > cells.len() {
            break;
        }
        let marks = Attrs(Attrs::UNDERLINE.0 | if size == 2 { Attrs::WIDE.0 } else { 0 });
        cells[at] = terminal::Cell { ch, attrs: marks, ..Default::default() };
        if size == 2 {
            cells[at + 1] = terminal::Cell { attrs: Attrs::SPACER, ..Default::default() };
        }
        at += size;
    }
    at.min(cells.len() - 1)
}

#[cfg(test)]
impl App {
    pub fn terminal_text(&self) -> String {
        let snapshot = &self.panel.snapshot;
        (0..snapshot.rows).map(|r| snapshot.row_text(r) + "\n").collect()
    }

    pub fn terminal_tabs(&self) -> Vec<String> {
        slint::Model::iter(&*self.panel.titles).map(|t| t.title.into()).collect()
    }

    pub fn terminal_cursor(&self) -> (usize, usize) {
        (self.panel.snapshot.cursor.row, self.panel.snapshot.cursor.col)
    }

    pub fn terminal_history(&self) -> usize {
        self.panel.snapshot.history
    }

    pub fn terminal_ids(&self) -> Vec<u32> {
        self.panel.tabs.iter().filter_map(|t| Some(t.terminal.as_ref()?.process_id())).collect()
    }

    pub fn terminal_is_home(&self) -> bool {
        self.panel.home
    }

    pub fn terminal_is_woken(&self) -> bool {
        self.panel.tabs.iter().any(Tab::is_woken)
    }

    /// The one of the settings, and not that of the tests.
    pub fn use_own_shell(&mut self) {
        self.panel.launch.command = None;
    }

    /// Width and height of a cell in window pixels.
    pub fn terminal_grid(&self) -> (f32, f32) {
        (self.painter.grid.cell as f32 / self.scale, self.painter.grid.line as f32 / self.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_found_in_the_text() {
        let mut screen = terminal::Screen::new(Size::new(2, 80), terminal::Config::default());
        screen.feed(
            b"see (https://example.org/a?b=1), or \x1b]8;;http://hidden.example/\x1b\\here\x1b]8;;\x1b\\ x",
        );
        let mut snapshot = Snapshot::default();
        screen.update(&mut snapshot);
        let at = |col| link_at(snapshot.row(0), col);
        assert_eq!(at(10).as_deref(), Some("https://example.org/a?b=1"));
        assert_eq!(at(30).as_deref(), Some("https://example.org/a?b=1"));
        assert_eq!(at(37).as_deref(), Some("http://hidden.example/"));
        for nothing in [0, 3, 4, 42, 79, 500] {
            assert_eq!(at(nothing), None, "{nothing}");
        }
    }
}
