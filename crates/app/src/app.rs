//! Connects the workspace to the window: input goes in, changed lines come out.

mod draw;
mod field;
mod files;
mod find;
mod list;
mod place;
mod project;
mod setup;
mod term;

use crate::{
    commands::{self, Action},
    config::{Applied, Change, Config},
    keys,
    paint::{Columns, Line, Painter},
    paths::Paths,
    report::Report,
    strings::{self, Key, error, fill, text},
    theme::Theme,
    ui::{CursorUi, DividerUi, PaneUi, RowUi, Shell, TabUi},
};
use cosmic_text::FontSystem;
use editor_search::Frecency;
use editor_settings::{Chord, Lookup};
use editor_text::{Document, Pending, Recovery, Result, SaveOutcome};
use editor_view::{Command, Divider, FileId, Outcome, PaneId, Rect, Shown, Workspace, motion::Glide};
use slint::{
    ComponentHandle, Timer, TimerMode, VecModel,
    language::{KeyEvent, KeyboardModifiers, PointerEvent, PointerEventButton},
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, mpsc},
    thread::JoinHandle,
    time::Duration,
};

const DOUBLE_CLICK: Duration = Duration::from_millis(400);
const FRAME: Duration = Duration::from_millis(16);
/// How often a mouse selection goes on scrolling while the pointer is outside.
const DRAG_SCROLL: Duration = Duration::from_millis(50);
/// Wheels turn in steps of 60; touchpads send small moves, which need no smoothing.
const WHEEL_STEP: f32 = 40.0;
const DIVIDER: f32 = 2.0;

/// What another thread has finished.
enum Message {
    Saved {
        file: FileId,
        path: Option<PathBuf>,
        outcome: SaveOutcome,
        quiet: bool,
    },
    Opened {
        path: PathBuf,
        result: Result<Document>,
        at: Option<files::Spot>,
    },
    Begun(Box<place::Begun>),
    Configured {
        config: Box<Config>,
        applied: Applied,
        error: Option<editor_settings::Error>,
    },
    /// What the system says about reduced motion.
    System(Option<bool>),
    Previewed {
        name: String,
        theme: Arc<Theme>,
    },
    Listed(list::Listed),
    Matched(list::Matched),
    Used(Frecency),
    Looked(find::Looked),
    Found(project::Found),
    Started(term::Started),
}

/// What the bar above the editor asks.
enum Question {
    Open,
    SaveAs(FileId),
    Overwrite(FileId, Option<PathBuf>),
    Recover(Vec<Pending>),
    Trust,
}

/// Where a key goes.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Editor,
    /// The path field of a question, or its buttons.
    Path,
    Answers,
    List,
    Find,
    Replace,
    Results,
    Terminal,
}

impl Place {
    /// The numbers are written in `ui.rs`.
    fn field(n: i32) -> Self {
        match n {
            0 => Place::Path,
            1 => Place::List,
            2 => Place::Find,
            3 => Place::Replace,
            4 => Place::Results,
            _ => Place::Answers,
        }
    }

    /// Its name in the conditions of the keymap.
    fn name(self) -> &'static str {
        match self {
            Place::Editor => "editor",
            Place::Path | Place::Answers => "question",
            Place::List => "list",
            Place::Find => "find",
            Place::Replace => "replace",
            Place::Results => "results",
            Place::Terminal => "terminal",
        }
    }
}

/// How the view gets to its new place.
#[derive(Clone, Copy, PartialEq)]
pub enum Travel {
    /// At once, as after typing.
    Jump,
    Glide,
}

struct Row {
    line: Line,
    /// Hashes of what the layout and the image were made from.
    text: u64,
    look: u64,
}

struct Pane {
    id: PaneId,
    file: FileId,
    rect: Rect,
    columns: Columns,
    /// The line of the first row.
    first: usize,
    rows: VecDeque<Option<Row>>,
    images: Rc<VecModel<RowUi>>,
    /// While this is the same, rows need not be read again.
    basis: u64,
    /// What decides where columns are; when it changes, nothing glides.
    grid: (u64, i32),
    /// Search results in the visible lines, and what they were made from.
    found: (u64, Vec<std::ops::Range<usize>>),
    /// In lines, like the view's own; this one moves smoothly.
    top: Glide,
    drawn_top: f64,
    /// Main cursor: pixels from the left edge, and line.
    cursor: (Glide, Glide),
}

impl Pane {
    fn new(id: PaneId, file: FileId) -> Self {
        let rect = Rect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 };
        Self {
            id,
            file,
            rect,
            columns: Columns { width: 0, text: 0, left: 0.0 },
            first: 0,
            rows: VecDeque::new(),
            images: Rc::new(VecModel::default()),
            basis: 0,
            grid: (0, 0),
            found: (0, Vec::new()),
            top: Glide::still(0.0),
            drawn_top: 0.0,
            cursor: (Glide::still(0.0), Glide::still(0.0)),
        }
    }

    fn finished(&self, now: Duration) -> bool {
        self.top.finished(now) && self.cursor.0.finished(now) && self.cursor.1.finished(now)
    }

    /// Ends all movement where it was going.
    fn finish(&mut self) {
        for glide in [&mut self.top, &mut self.cursor.0, &mut self.cursor.1] {
            *glide = Glide::still(glide.target());
        }
    }

    /// Makes the rows start at `first`, keeping those that stay visible.
    fn move_rows(&mut self, first: usize, count: usize) {
        if first.abs_diff(self.first) >= self.rows.len() {
            self.rows.iter_mut().for_each(|r| *r = None);
        } else {
            for _ in self.first..first {
                self.rows.pop_front();
                self.images.remove(0);
            }
            for _ in first..self.first {
                self.rows.push_front(None);
                self.images.insert(0, RowUi::default());
            }
        }
        self.first = first;
        while self.rows.len() > count {
            self.rows.pop_back();
            self.images.remove(self.rows.len());
        }
        while self.rows.len() < count {
            self.rows.push_back(None);
            self.images.push(RowUi::default());
        }
    }

    fn row(&self, line: usize) -> Option<&Row> {
        self.rows.get(line.checked_sub(self.first)?)?.as_ref()
    }

    /// The visible row that covers a position, and its line number.
    fn row_of(&self, position: usize) -> Option<(usize, &Row)> {
        let n = self.rows.partition_point(|r| r.as_ref().is_some_and(|r| r.line.clip.line.end < position));
        let row = self.rows.get(n)?.as_ref()?;
        (row.line.clip.line.start <= position).then_some((self.first + n, row))
    }
}

struct Models {
    tabs: Rc<VecModel<TabUi>>,
    panes: Rc<VecModel<PaneUi>>,
    cursors: Rc<VecModel<CursorUi>>,
    dividers: Rc<VecModel<DividerUi>>,
}

pub struct App {
    ui: slint::Weak<Shell>,
    models: Models,
    pub work: Workspace,
    recovery: Recovery,
    painter: Painter,
    scale: f32,
    panes: Vec<Pane>,
    dividers: Vec<Divider>,
    /// Paths of files that do not exist yet.
    planned: HashMap<FileId, PathBuf>,
    /// Titles of tabs with text of our own.
    names: HashMap<FileId, String>,
    /// Closed files, to open again.
    closed: Vec<PathBuf>,
    question: Option<Question>,
    /// Nothing was typed since the question came, so the Tab key can reach it.
    asked: bool,
    status: String,

    paths: Paths,
    project: Option<PathBuf>,
    applied: Applied,
    /// Not here while another thread works with it.
    config: Option<Box<Config>>,
    changes: VecDeque<Change>,
    config_read: Duration,
    /// Shown instead of the chosen theme while someone looks through the list.
    preview: Option<String>,
    trust_asked: bool,
    zoom: i32,
    /// Files that save themselves only after a save by hand, because one failed.
    held: HashSet<FileId>,
    saving: HashSet<FileId>,
    last_edit: Duration,
    pub report: Report,
    /// Written last, to write only what changed. `None` until the old one was read.
    session: Option<String>,

    /// Keys of an unfinished shortcut.
    pressed: Vec<Chord>,
    /// The place of the pressed key on a US keyboard.
    physical: Option<char>,
    list: Option<list::List>,
    files: list::Files,
    /// How often commands were chosen; not here while it is being saved.
    used: Option<Frecency>,
    search: find::Search,
    results: project::Results,
    lines: LineModels,
    panel: term::Panel,

    /// A second request to close this file discards its changes.
    close_again: Option<FileId>,
    /// What the hidden field holds: where each line starts in it.
    page: Vec<(usize, Shown)>,
    /// Ends of the selection in the field.
    page_ends: (usize, usize),
    page_synced: Option<Duration>,
    /// The field is behind the document.
    page_due: bool,
    compose: String,
    clock: Clock,
    /// Added to the clock, to look as if time had passed.
    ahead: Duration,
    last_input: Duration,
    /// Set by the command or the start option; the setting counts otherwise.
    motion: Option<bool>,
    /// How to ask the system about reduced motion, and what it said last.
    system: Option<fn() -> Option<bool>>,
    reduced: bool,
    window_active: bool,
    clicks: (Duration, u32, f32, f32),
    /// Pane and pointer position of a mouse selection.
    drag: Option<(usize, f32, f32)>,
    /// When a selection last scrolled by itself.
    dragged: Duration,
    timer: Timer,
    jobs: Vec<JoinHandle<()>>,
    sender: mpsc::Sender<Message>,
    receiver: mpsc::Receiver<Message>,
    /// Time spent on each refresh; kept only for the timed test.
    pub timings: Option<Vec<Duration>>,
}

pub use term::Launch;

pub type Shared = Rc<RefCell<App>>;

/// Tests set the time themselves.
pub type Clock = Box<dyn Fn() -> Duration>;

/// What the window needs to start.
pub struct Setup {
    pub paths: Paths,
    pub project: Option<PathBuf>,
    pub config: Config,
    pub applied: Applied,
    pub fonts: FontSystem,
    pub recovery: Recovery,
    pub files: Vec<PathBuf>,
    pub motion: Option<bool>,
    /// Counts from the start of the program.
    pub clock: Clock,
    /// How long to wait for the files before the window shows without them.
    pub patience: Duration,
    pub report: Report,
    pub launch: term::Launch,
}

/// The lines of the lists, with what they were made from.
#[derive(Default)]
struct LineModels {
    list: list::Lines,
    results: list::Lines,
    next_keys: list::Lines,
}

impl App {
    /// Fills the window and connects it.
    pub fn start(ui: &Shell, setup: Setup) -> Shared {
        let models = Models {
            tabs: Rc::default(),
            panes: Rc::default(),
            cursors: Rc::default(),
            dividers: Rc::default(),
        };
        ui.set_tabs(models.tabs.clone().into());
        ui.set_panes(models.panes.clone().into());
        ui.set_cursors(models.cursors.clone().into());
        ui.set_dividers(models.dividers.clone().into());
        let lines = LineModels::default();
        ui.set_list_lines(lines.list.model.clone().into());
        ui.set_result_lines(lines.results.model.clone().into());
        ui.set_next_keys(lines.next_keys.model.clone().into());
        strings::install(setup.applied.language.clone());
        setup::set_labels(ui);

        let Setup {
            paths,
            project,
            config,
            applied,
            fonts,
            recovery,
            files,
            motion,
            clock,
            patience,
            report,
            launch,
        } = setup;
        let (sender, receiver) = mpsc::channel();
        let mut app = Self {
            ui: ui.as_weak(),
            models,
            work: Workspace::new(Document::new(&recovery)),
            painter: Painter::new(fonts, applied.theme.clone(), setup::style(&applied.prefs, 0)),
            recovery,
            scale: 1.0,
            panes: Vec::new(),
            dividers: Vec::new(),
            planned: HashMap::new(),
            names: HashMap::new(),
            closed: Vec::new(),
            question: None,
            asked: false,
            status: text(Key::Ready).into(),
            paths,
            project,
            applied,
            config: Some(Box::new(config)),
            changes: VecDeque::new(),
            config_read: clock(),
            preview: None,
            trust_asked: false,
            zoom: 0,
            held: HashSet::new(),
            saving: HashSet::new(),
            last_edit: Duration::ZERO,
            report,
            session: None,
            pressed: Vec::new(),
            physical: None,
            list: None,
            files: list::Files::default(),
            used: None,
            search: find::Search::default(),
            results: project::Results::default(),
            lines,
            panel: term::Panel::new(launch),
            close_again: None,
            page: Vec::new(),
            page_ends: (0, 0),
            page_synced: None,
            page_due: false,
            compose: String::new(),
            clock,
            ahead: Duration::ZERO,
            last_input: Duration::ZERO,
            motion,
            system: None,
            reduced: false,
            window_active: true,
            clicks: (Duration::ZERO, 0, 0.0, 0.0),
            drag: None,
            dragged: Duration::ZERO,
            timer: Timer::default(),
            jobs: Vec::new(),
            sender,
            receiver,
            timings: None,
        };
        app.panel.connect(ui);
        app.settle_in(ui);
        app.begin(files, patience);
        let app = Rc::new(RefCell::new(app));
        Self::connect(&app, ui);
        app.borrow_mut().refresh(Travel::Jump);
        ui.invoke_focus_editor();
        app
    }

    fn connect(app: &Shared, ui: &Shell) {
        /// Runs `f`, unless the call came from inside the app itself: setting the
        /// hidden field's text, for example, reports a moved cursor.
        fn with<T>(app: &std::rc::Weak<RefCell<App>>, f: impl FnOnce(&mut App) -> T) -> Option<T> {
            Some(f(&mut *app.upgrade()?.try_borrow_mut().ok()?))
        }
        macro_rules! on {
            ($register:ident, |$app:ident $(, $arg:ident)*| $body:expr) => {
                let weak = Rc::downgrade(app);
                ui.$register(move |$($arg),*| { with(&weak, |$app| $body); });
            };
        }
        on!(on_key, |app, event| app.key(&event.text, &event.modifiers));
        let weak = Rc::downgrade(app);
        ui.on_field_key(move |field, event| {
            with(&weak, |app| app.field_key(Place::field(field), &event)).unwrap_or(false)
        });
        on!(on_resized, |app| app.refresh(Travel::Jump));
        on!(on_edited, |app| app.edited());
        on!(on_caret_moved, |app| app.caret_moved());
        on!(on_press, |app, pane, x, y, event| app.press(pane as usize, x, y, event));
        on!(on_drag, |app, pane, x, y| app.drag(pane as usize, x, y));
        on!(on_release, |app| app.release());
        on!(on_scroll, |app, pane, x, y| app.scroll(pane as usize, x, y));
        on!(on_divider_moved, |app, n, x, y| app.move_divider(n as usize, x, y));
        on!(on_tab_chosen, |app, n| app.choose_tab(n as usize));
        on!(on_tab_closed, |app, n| app.close_tab(n as usize));
        on!(on_answered, |app, n| app.answered(n));
        on!(on_list_edited, |app| app.list_edited());
        on!(on_list_clicked, |app, n| app.list_clicked(n as usize));
        on!(on_list_scrolled, |app, y| app.scroll_list(y));
        on!(on_find_edited, |app| app.find_edited());
        on!(on_result_clicked, |app, n| app.result_clicked(n as usize));
        on!(on_results_scrolled, |app, y| app.scroll_results(y));
        let weak = Rc::downgrade(app);
        ui.on_command(move |id: slint::SharedString| {
            with(&weak, |app| app.run(Place::Editor, &id));
        });
        on!(on_messages, |app| app.receive());
        on!(on_terminal_key, |app, event| app.terminal_key(&event));
        on!(on_terminal_edited, |app| app.terminal_edited());
        on!(on_terminal_pointer, |app, x, y, event| app.terminal_pointer(x, y, &event));
        on!(on_terminal_wheel, |app, x, y, by, modifiers| app.terminal_wheel(x, y, by, &modifiers));
        on!(on_terminal_dragged, |app, by| app.drag_terminal(by));
        on!(on_terminal_chosen, |app, n| app.terminal_tab_chosen(n as usize));
        on!(on_terminal_closed, |app, n| app.terminal_tab_closed(n as usize));
        on!(on_terminal_news, |app| app.tick());

        use slint::winit_030::{
            EventResult as Pass, WinitWindowAccessor,
            winit::event::{ElementState, Ime, WindowEvent},
        };
        let weak = Rc::downgrade(app);
        let drawn = Cell::new(false);
        ui.window().on_winit_window_event(move |_, event| {
            match event {
                // Some systems send the same empty text with every key.
                WindowEvent::Ime(Ime::Preedit(new, _)) => {
                    with(&weak, |app| app.composing(new));
                }
                WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                    with(&weak, |app| app.physical = keys::us_key(event.physical_key));
                }
                WindowEvent::RedrawRequested if !drawn.replace(true) => {
                    // The drawing itself comes after this returns.
                    let weak = weak.clone();
                    Timer::single_shot(Duration::ZERO, move || {
                        with(&weak, |app| app.first_drawing());
                    });
                }
                WindowEvent::Focused(active) => {
                    with(&weak, |app| app.set_window_active(*active));
                }
                WindowEvent::ScaleFactorChanged { .. } => {
                    // Slint has the new scale only after this returns.
                    let weak = weak.clone();
                    Timer::single_shot(Duration::ZERO, move || {
                        with(&weak, |app| app.refresh(Travel::Jump));
                    });
                }
                _ => {}
            }
            Pass::Propagate
        });

        let weak = Rc::downgrade(app);
        // `schedule` restarts it with the right delay each time.
        app.borrow().timer.start(TimerMode::SingleShot, Duration::ZERO, move || {
            with(&weak, |app| app.tick());
        });
    }

    fn now(&self) -> Duration {
        (self.clock)() + self.ahead
    }

    /// Acts as if the last key press was this long ago.
    pub fn rest(&mut self, idle: Duration) {
        self.last_input = self.now();
        self.ahead += idle;
        self.window_active = true;
        self.refresh(Travel::Jump);
    }

    /// Left edge of the text and width of a column in the first pane, in window pixels.
    #[cfg(test)]
    pub fn text_grid(&self) -> (f32, f32) {
        (self.panes[0].columns.text as f32 / self.scale, self.painter.column / self.scale)
    }

    #[cfg(test)]
    pub fn shown_top(&self) -> f64 {
        self.panes[0].top.position(self.now())
    }

    #[cfg(test)]
    pub fn open(&mut self, path: PathBuf) {
        self.open_path(path, None);
    }

    #[cfg(test)]
    pub fn press_at(&mut self, place: char) {
        self.physical = Some(place);
    }

    #[cfg(test)]
    pub fn setting(&self, id: &str) -> String {
        self.config.as_ref().unwrap().text(id)
    }

    /// Whether anything will still change by itself.
    #[cfg(test)]
    pub fn waiting(&self) -> bool {
        self.timer.running()
    }

    pub fn warn(&mut self, warning: String) {
        self.status = warning;
        self.refresh(Travel::Jump);
    }

    /// Shows an error in the status line and returns `None`.
    fn check<T>(&mut self, result: Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(e) => {
                self.status = error(&self.title(self.work.focused().0), &e);
                None
            }
        }
    }

    // Input.

    pub fn key(&mut self, key: &str, modifiers: &KeyboardModifiers) {
        // The keyboard is in the editor, however it came there.
        self.set_home(false);
        // Typing always wins: whatever still moves is done now.
        self.panes.iter_mut().for_each(Pane::finish);
        if self.shortcut(Place::Editor, key, modifiers) {
            return;
        }
        if let Some(new) = keys::typed(key, modifiers) {
            self.last_input = self.now();
            self.act(Action::Edit(Command::Insert(new.into())));
        }
    }

    /// A key on its way to one of the other fields. Returns whether it was used here.
    fn field_key(&mut self, place: Place, event: &KeyEvent) -> bool {
        let used = self.shortcut(place, &event.text, &event.modifiers);
        if used || place != Place::Answers || keys::is_modifier(&event.text) {
            return used;
        }
        // Buttons have no use for text, but the editor and the terminal have.
        self.focus_home();
        if self.panel.home {
            self.terminal_key(event);
            return true;
        }
        self.key(&event.text, &event.modifiers);
        true
    }

    fn context(&self, place: Place, name: &str) -> bool {
        match name {
            "question" => self.question.is_some(),
            "asked" => self.question.is_some() && self.asked,
            "search" => self.search.open.is_some(),
            _ => keys::system(name).unwrap_or(place.name() == name),
        }
    }

    fn shortcut(&mut self, place: Place, key: &str, modifiers: &KeyboardModifiers) -> bool {
        if keys::is_modifier(key) {
            return false;
        }
        let chords = keys::chords(key, modifiers, self.physical.take());
        let keymap = self.applied.keymap.clone();
        let mut pressed = std::mem::take(&mut self.pressed);
        let waiting = !pressed.is_empty();
        let mut command = None;
        for chord in &chords {
            pressed.push(*chord);
            let is = |name: &str| self.context(place, name);
            let found = match place {
                Place::Terminal => keymap.lookup_in(place.name(), &pressed, is),
                _ => keymap.lookup(&pressed, is),
            };
            match found {
                Lookup::Unbound => {
                    pressed.pop();
                    continue;
                }
                Lookup::Pending(next) => {
                    self.show_next_keys(&next, pressed.len());
                    self.pressed = pressed;
                    return true;
                }
                Lookup::Command(found) => command = Some(&found.command),
            }
            break;
        }
        if waiting {
            self.show_next_keys(&[], 0);
        }
        match command {
            Some(id) => self.run(place, id),
            None if waiting => {
                pressed.extend(chords.first().copied());
                let shown = |c: &Chord| c.display(keymap.platform());
                let shown = pressed.iter().map(shown).collect::<Vec<_>>().join(" ");
                self.status = fill(Key::NoShortcut, &[&shown]);
                self.refresh(Travel::Glide);
                true
            }
            None => false,
        }
    }

    /// Returns false for what a text field does better by itself.
    fn run(&mut self, place: Place, id: &str) -> bool {
        let Some(command) = commands::find(id) else {
            self.status = fill(Key::NotYet, &[id]);
            self.refresh(Travel::Glide);
            return true;
        };
        match (place, &command.action) {
            (Place::Editor, _) => {}
            (Place::Terminal, Action::Copy) => self.terminal_copy(),
            (Place::Terminal, Action::Paste) => self.terminal_paste(),
            _ if command.action.is_for_text() => return false,
            _ => {}
        }
        if place == Place::Terminal && command.action.is_for_text() {
            return true;
        }
        self.last_input = self.now();
        self.act(command.action.clone());
        true
    }

    fn animate(&self) -> bool {
        let prefs = &self.applied.prefs;
        // What someone chose here wins over what the system says.
        self.motion.unwrap_or(prefs.motion && (prefs.motion_chosen || !self.reduced))
    }

    /// Asks the system from now on, without ever waiting for the answer.
    pub fn follow_system(&mut self, ask: fn() -> Option<bool>) {
        self.system = Some(ask);
        self.ask_system();
    }

    /// A thread of its own that nobody waits for: a system that never answers must not
    /// keep the window from closing.
    pub(crate) fn ask_system(&self) {
        let Some(ask) = self.system else { return };
        let (sender, ui) = (self.sender.clone(), self.ui.clone());
        let job = move || {
            if sender.send(Message::System(ask())).is_ok() {
                let _ = ui.upgrade_in_event_loop(|ui| ui.invoke_messages());
            }
        };
        // Without a thread the settings alone decide.
        let _ = std::thread::Builder::new().name("system".into()).spawn(job);
    }

    pub fn act(&mut self, action: Action) {
        self.status.clear();
        if action != Action::CloseFile {
            self.close_again = None;
        }
        if self.panel.home && action.is_for_editor() {
            self.go_home(false);
        }
        let mut travel = Travel::Jump;
        let follow = matches!(action, Action::Edit(_) | Action::Paste | Action::Cut);
        let before = self.work.focused().1.revision();
        if follow {
            self.asked = false;
        }
        match action {
            Action::Edit(command) => {
                if matches!(command, Command::Move(_) | Command::Extend(_) | Command::AddNextMatch) {
                    travel = Travel::Glide;
                }
                let outcome = self.work.run(command);
                match self.check(outcome) {
                    Some(Outcome::NoMatch) => self.status = text(Key::NoMoreMatches).into(),
                    Some(Outcome::StoppedLooking) => self.status = text(Key::StoppedLooking).into(),
                    _ => {}
                }
            }
            // From a list, these are about where typing goes.
            Action::Copy if self.panel.home => self.terminal_copy(),
            Action::Paste if self.panel.home => self.terminal_paste(),
            Action::Copy => {
                let copied = self.work.copy();
                self.put_on_clipboard(copied);
            }
            Action::Cut => {
                let copied = self.work.cut();
                self.put_on_clipboard(copied);
            }
            Action::Paste => {
                if let Some(ui) = self.ui.upgrade() {
                    let result = self.work.paste(&ui.invoke_paste_text());
                    self.check(result);
                }
            }
            Action::NewFile => drop(self.work.open(Document::new(&self.recovery))),
            Action::OpenFile => self.ask(Question::Open),
            Action::Save => {
                let file = self.work.focused().0;
                self.held.remove(&file);
                self.save(file, None, false);
            }
            Action::SaveAll => self.save_all(false),
            Action::SaveAs => self.ask(Question::SaveAs(self.work.focused().0)),
            Action::CloseFile => self.close(self.work.focused().0),
            Action::ReopenFile => self.reopen(),
            Action::NextFile(step) => {
                let files: Vec<_> = self.work.files().map(|f| f.0).collect();
                let at = files.iter().position(|f| *f == self.work.focused().0).unwrap_or(0) as isize;
                self.work.show(files[(at + step).rem_euclid(files.len() as isize) as usize]);
            }
            Action::Split(axis) => drop(self.work.split(axis)),
            Action::ClosePane => drop(self.work.close_pane()),
            Action::NextPane(step) => self.work.focus_next(step),
            Action::ToggleMotion => {
                self.motion = Some(!self.animate());
                self.status = text(if self.animate() { Key::MotionOn } else { Key::MotionOff }).into();
            }
            Action::Zoom(step) => {
                self.zoom = if step == 0 { 0 } else { (self.zoom + step).clamp(-60, 60) };
                self.restyle();
            }
            Action::Quit => drop(slint::quit_event_loop()),
            Action::Report => self.show_report(),
            Action::Find | Action::Replace | Action::FindInProject => self.open_search(&action),
            Action::FindNext => self.look(find::Goal::Next),
            Action::FindPrevious => self.look(find::Goal::Previous),
            Action::ReplaceOne | Action::ReplaceAll => self.replace(action == Action::ReplaceAll),
            Action::ToggleCase | Action::ToggleWord | Action::ToggleRegex => self.toggle_search(&action),
            Action::CloseSearch => self.close_search(),
            Action::Commands => self.open_list(list::Kind::Commands),
            Action::Files => self.open_list(list::Kind::Files),
            Action::GoToLine => self.open_list(list::Kind::Line),
            Action::Themes => self.open_list(list::Kind::Themes),
            Action::Presets => self.open_list(list::Kind::Presets),
            Action::ConfigFiles => self.open_list(list::Kind::Config),
            Action::Problems => self.open_list(list::Kind::Problems),
            Action::Step(by) if self.list.is_some() => self.step_list(by),
            Action::Page(by) if self.list.is_some() => self.step_list(by * list::ROWS as isize),
            Action::Step(by) => self.step_results(by),
            Action::Page(by) => self.step_results(by * (self.results.rows as isize - 1).max(1)),
            Action::Accept if self.list.is_some() => return self.accept_list(),
            Action::Accept => self.accept_result(),
            Action::CloseList => self.close_list(),
            Action::FocusQuestion => {
                if let Some(ui) = self.ui.upgrade().filter(|_| self.question.is_some()) {
                    ui.invoke_focus_answers();
                }
            }
            Action::CloseQuestion => return self.answered(-1),
            Action::OpenSettings => self.open_path(self.paths.settings(), None),
            Action::OpenKeys => self.open_path(self.paths.keys(), None),
            Action::Trust(trusted) => self.trust(trusted),
            Action::Terminal => self.toggle_terminal(),
            Action::Editor => self.go_home(false),
            Action::HideTerminal => self.hide_terminal(),
            Action::NewTerminal => self.new_terminal(),
            Action::CloseTerminal => self.close_shown_terminal(),
            Action::NextTerminal(step) => self.next_terminal(step),
            Action::ScrollTerminal(scroll) => self.scroll_terminal(scroll),
            Action::About => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_about_visible(!ui.get_about_visible());
                }
            }
        }
        if self.work.focused().1.revision() != before {
            self.last_edit = self.now();
        }
        self.refresh(travel);
        if follow {
            self.show_cursor();
        }
    }

    fn put_on_clipboard(&mut self, copied: Result<Option<String>>) {
        match (self.check(copied), self.ui.upgrade()) {
            (Some(Some(copied)), Some(ui)) => ui.invoke_copy_text(copied.into()),
            (Some(None), _) => self.status = text(Key::TooMuchToCopy).into(),
            _ => {}
        }
    }

    pub fn set_window_active(&mut self, active: bool) {
        self.window_active = active;
        self.last_input = self.now();
        self.focus_changed(active);
        self.tell_focus();
        if let Some(ui) = self.ui.upgrade() {
            self.refresh_terminal(&ui);
        }
        self.tick();
    }

    // The mouse.

    /// The text position under a point, relative to the pane.
    fn hit(&mut self, pane: usize, x: f32, y: f32) -> Result<usize> {
        let now = self.now();
        let Some(p) = self.panes.get(pane) else { return Ok(0) };
        let Some((_, document, view)) = self.work.pane(p.id) else { return Ok(0) };
        let text = document.text();
        let line = p.top.position(now) + (y * self.scale / self.painter.line as f32) as f64;
        if line >= text.line_count() as f64 {
            return Ok(text.len());
        }
        let line = line.max(0.0) as usize;
        let read;
        let row = match p.row(line) {
            Some(row) => &row.line,
            // Above or below the pane.
            None => {
                read = self.painter.layout(view.clip(text, line)?, None);
                &read
            }
        };
        let columns = Columns { left: view.left(), ..p.columns };
        Ok(row.clip.shown.to_source(row.hit(x * self.scale, columns, self.painter.column)))
    }

    pub fn press(&mut self, pane: usize, x: f32, y: f32, event: PointerEvent) {
        if event.button != PointerEventButton::Left {
            return;
        }
        let Some(id) = self.panes.get(pane).map(|p| p.id) else { return };
        self.set_home(false);
        // Whatever was open for a choice is not wanted any more.
        self.close_list();
        self.asked = false;
        let now = self.now();
        let (last, count, last_x, last_y) = self.clicks;
        let near = (x - last_x).abs() < 4.0 && (y - last_y).abs() < 4.0;
        let again = near && now - last < DOUBLE_CLICK && self.work.focus() == id;
        let count = if again { count % 3 + 1 } else { 1 };
        self.clicks = (now, count, x, y);
        self.last_input = now;
        self.status.clear();
        let at = self.hit(pane, x, y);
        self.work.set_focus(id);
        if let Some(at) = self.check(at) {
            let result = self.work.press(at, count, event.modifiers.shift, event.modifiers.alt);
            self.check(result);
            self.drag = Some((pane, x, y));
        }
        self.search.origin = self.work.focused().2.main().start();
        self.refresh(Travel::Glide);
    }

    pub fn drag(&mut self, pane: usize, x: f32, y: f32) {
        if self.drag.is_none_or(|d| d == (pane, x, y)) {
            return;
        }
        self.drag = Some((pane, x, y));
        self.drag_on();
        self.refresh(Travel::Jump);
    }

    fn drag_on(&mut self) {
        let Some((pane, x, y)) = self.drag else { return };
        self.last_input = self.now();
        let at = self.hit(pane, x, y);
        if let Some(at) = self.check(at) {
            let result = self.work.drag(at);
            self.check(result);
        }
    }

    /// The pointer is above or below the pane during a mouse selection.
    fn drag_outside(&self) -> bool {
        self.drag.is_some_and(|(pane, _, y)| {
            self.panes.get(pane).is_some_and(|p| !(0.0..p.rect.height).contains(&y))
        })
    }

    pub fn release(&mut self) {
        if self.drag.take().is_some() {
            self.work.release();
            self.refresh(Travel::Jump);
        }
    }

    /// Distances are in window pixels, as the wheel or touchpad gave them.
    pub fn scroll(&mut self, pane: usize, x: f32, y: f32) {
        let Some(id) = self.panes.get(pane).map(|p| p.id) else { return };
        let lines = -(y * self.scale) as f64 / self.painter.line as f64;
        let columns = -(x * self.scale / self.painter.column) as f64;
        let result = self.work.scroll(id, lines, columns);
        self.check(result);
        self.refresh(if y.abs() >= WHEEL_STEP { Travel::Glide } else { Travel::Jump });
    }

    fn move_divider(&mut self, n: usize, x: f32, y: f32) {
        if let Some(divider) = self.dividers.get(n) {
            self.work.layout_mut().drag(*divider, x, y);
            self.refresh(Travel::Jump);
        }
    }
}
