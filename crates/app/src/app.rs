//! Connects the workspace to the window: input goes in, changed lines come out.

mod draw;
mod field;
mod files;

use crate::{
    keymap::{self, Action},
    paint::{Columns, Line, Painter},
    strings::{self, Key, error, fill, text},
    theme::{Color, Theme},
    ui::{Colors, CursorUi, DividerUi, Labels, PaneUi, RowUi, Shell, TabUi},
};
use editor_text::{Document, Pending, Recovery, Result, SaveOutcome};
use editor_view::{Command, Divider, FileId, Outcome, PaneId, Rect, Shown, Workspace, motion::Glide};
use files::load;
use slint::{
    ComponentHandle, Global, ModelRc, Timer, TimerMode, VecModel,
    language::{KeyboardModifiers, PointerEvent, PointerEventButton},
};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::mpsc,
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
    Saved { file: FileId, path: Option<PathBuf>, outcome: SaveOutcome },
    Opened { path: PathBuf, result: Result<Document> },
}

/// What the bar above the editor asks.
enum Question {
    Open,
    SaveAs(FileId),
    Overwrite(FileId, Option<PathBuf>),
    Recover(Vec<Pending>),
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
    question: Option<Question>,
    status: String,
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
    animate: bool,
    window_active: bool,
    clicks: (Duration, u32, f32, f32),
    /// Pane and pointer position of a mouse selection.
    drag: Option<(usize, f32, f32)>,
    timer: Timer,
    jobs: Vec<JoinHandle<()>>,
    sender: mpsc::Sender<Message>,
    receiver: mpsc::Receiver<Message>,
    /// Time spent on each refresh; kept only for the timed test.
    pub timings: Option<Vec<Duration>>,
}

pub type Shared = Rc<RefCell<App>>;

/// Tests set the time themselves.
pub type Clock = Box<dyn Fn() -> Duration>;

fn rgb([r, g, b]: Color) -> slint::Color {
    slint::Color::from_rgb_u8(r, g, b)
}

impl App {
    /// Fills the window and connects it. `files` are opened before this returns.
    /// `clock` counts from any moment.
    pub fn start(
        ui: &Shell,
        theme: &'static Theme,
        recovery: Recovery,
        files: &[PathBuf],
        animate: bool,
        clock: Clock,
    ) -> Shared {
        let models = Models {
            tabs: Rc::default(),
            panes: Rc::default(),
            cursors: Rc::default(),
            dividers: Rc::default(),
        };
        ui.set_tabs(ModelRc::from(models.tabs.clone()));
        ui.set_panes(ModelRc::from(models.panes.clone()));
        ui.set_cursors(ModelRc::from(models.cursors.clone()));
        ui.set_dividers(ModelRc::from(models.dividers.clone()));
        let colors = Colors::get(ui);
        colors.set_dark(theme.dark);
        colors.set_background(rgb(theme.background));
        colors.set_active_line(rgb(theme.active_line));
        colors.set_cursor(rgb(theme.cursor));
        colors.set_panel(rgb(theme.panel));
        colors.set_panel_text(rgb(theme.panel_text));
        colors.set_panel_text_active(rgb(theme.panel_text_active));
        colors.set_divider(rgb(theme.divider));
        let labels = Labels::get(ui);
        labels.set_editor(text(Key::EditorLabel).into());
        labels.set_about(text(Key::About).into());
        labels.set_about_text(strings::about().into());
        labels.set_slint_credit(text(Key::SlintCredit).into());
        labels.set_path_hint(text(Key::PathHint).into());
        labels.set_unsaved(text(Key::Unsaved).into());
        labels.set_close_symbol(text(Key::CloseSymbol).into());

        let (sender, receiver) = mpsc::channel();
        let mut app = Self {
            ui: ui.as_weak(),
            models,
            work: Workspace::new(Document::new(&recovery)),
            recovery,
            painter: Painter::new(theme),
            scale: 1.0,
            panes: Vec::new(),
            dividers: Vec::new(),
            planned: HashMap::new(),
            question: None,
            status: String::new(),
            close_again: None,
            page: Vec::new(),
            page_ends: (0, 0),
            page_synced: None,
            page_due: false,
            compose: String::new(),
            clock,
            ahead: Duration::ZERO,
            last_input: Duration::ZERO,
            animate,
            window_active: true,
            clicks: (Duration::ZERO, 0, 0.0, 0.0),
            drag: None,
            timer: Timer::default(),
            jobs: Vec::new(),
            sender,
            receiver,
            timings: None,
        };
        app.status = text(Key::Ready).into();
        for path in files {
            let result = load(path, &app.recovery);
            app.opened(path, result);
        }
        let first = app.work.files().next().map(|(id, _)| id);
        if let Some(first) = first {
            app.work.show(first);
        }
        match app.recovery.pending() {
            Ok(pending) if !pending.is_empty() => app.ask(Question::Recover(pending)),
            Ok(_) => {}
            Err(e) => app.status = fill(Key::RecoveryBroken, &[&error("", &e)]),
        }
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
        on!(on_about, |app| app.act(Action::About));
        on!(on_messages, |app| app.receive());

        use slint::winit_030::{
            EventResult as Pass, WinitWindowAccessor,
            winit::event::{Ime, WindowEvent},
        };
        let weak = Rc::downgrade(app);
        ui.window().on_winit_window_event(move |_, event| {
            match event {
                // Some systems send the same empty text with every key.
                WindowEvent::Ime(Ime::Preedit(new, _)) => {
                    with(&weak, |app| app.composing(new));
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
        // Typing always wins: whatever still moves is done now.
        self.panes.iter_mut().for_each(Pane::finish);
        let action = keymap::action(key, modifiers);
        let action = match action {
            Some(action) => action,
            None => match keymap::typed(key, modifiers) {
                Some(new) => Action::Edit(Command::Insert(new.into())),
                None => return,
            },
        };
        self.last_input = self.now();
        self.act(action);
    }

    pub fn act(&mut self, action: Action) {
        self.status.clear();
        if action != Action::CloseFile {
            self.close_again = None;
        }
        let mut travel = Travel::Jump;
        let follow = matches!(action, Action::Edit(_) | Action::Paste | Action::Cut);
        match action {
            Action::Edit(Command::SingleCursor) if self.question.is_some() => return self.answered(-1),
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
            Action::Save => self.save(self.work.focused().0, None, false),
            Action::SaveAs => self.ask(Question::SaveAs(self.work.focused().0)),
            Action::CloseFile => self.close(self.work.focused().0),
            Action::NextFile(step) => {
                let files: Vec<_> = self.work.files().map(|f| f.0).collect();
                let at = files.iter().position(|f| *f == self.work.focused().0).unwrap_or(0) as isize;
                self.work.show(files[(at + step).rem_euclid(files.len() as isize) as usize]);
            }
            Action::Split(axis) => drop(self.work.split(axis)),
            Action::ClosePane => drop(self.work.close_pane()),
            Action::NextPane(step) => self.work.focus_next(step),
            Action::ToggleMotion => {
                self.animate = !self.animate;
                self.status = text(if self.animate { Key::MotionOn } else { Key::MotionOff }).into();
            }
            Action::About => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_about_visible(!ui.get_about_visible());
                }
            }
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
