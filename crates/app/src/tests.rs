//! The real window, drawn into memory. Nothing here needs a display, and the clipboard
//! is a variable. Set `SHOTS=<folder>` to get each `shot` as a picture.

mod terminal;

use crate::{
    app::{App, Setup, Shared, Travel},
    commands::Action,
    config::Config,
    paths::Paths,
    report::{Report, Watch},
    ui::Shell,
};
use editor_text::{Edit, EditKind, Recovery};
use editor_view::Axis;
use slint::{
    ComponentHandle, LogicalPosition, PhysicalSize, Rgb8Pixel, SharedString,
    platform::{
        Clipboard, Key, Platform, PointerEventButton, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};
use std::{
    cell::{Cell, RefCell},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};
use tempfile::TempDir;

struct Memory {
    window: Rc<MinimalSoftwareWindow>,
    clipboard: Rc<RefCell<String>>,
    clock: Rc<Cell<Duration>>,
}

impl Platform for Memory {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }

    fn set_clipboard_text(&self, text: &str, _: Clipboard) {
        *self.clipboard.borrow_mut() = text.into();
    }

    fn duration_since_start(&self) -> Duration {
        self.clock.get()
    }

    fn clipboard_text(&self, _: Clipboard) -> Option<String> {
        Some(self.clipboard.borrow().clone())
    }
}

/// Slint calls the Command key of a Mac `Control`, and its Control key `Meta`.
const REAL_CONTROL: Key = if cfg!(target_os = "macos") { Key::Meta } else { Key::Control };

pub struct Test {
    pub app: Shared,
    pub ui: Shell,
    window: Rc<MinimalSoftwareWindow>,
    clipboard: Rc<RefCell<String>>,
    clock: Rc<Cell<Duration>>,
    pixels: Vec<Rgb8Pixel>,
    size: PhysicalSize,
    pub dir: TempDir,
}

const WIDTH: u32 = 800;
const HEIGHT: u32 = 400;
/// Where the text area starts: tabs are above it.
const TOP: f32 = 32.0;

impl Test {
    /// Opens files with these contents, named a, b, c...
    fn new(contents: &[&str]) -> Self {
        Self::scaled(contents, 1.0)
    }

    fn scaled(contents: &[&str], scale: f32) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> = contents
            .iter()
            .enumerate()
            .map(|(n, content)| {
                let path = dir.path().join(((b'a' + n as u8) as char).to_string());
                fs::write(&path, content).unwrap();
                path
            })
            .collect();
        Self::in_dir(dir, &paths, scale)
    }

    fn in_dir(dir: TempDir, paths: &[PathBuf], scale: f32) -> Self {
        Self::open(dir, None, paths, scale)
    }

    /// A project of these files, with `settings` for the user.
    fn project(files: &[(&str, &str)], settings: &str) -> Self {
        Self::project_in(tempfile::tempdir().unwrap(), files, settings)
    }

    /// The same in a folder that may hold other things already.
    pub fn project_in(dir: TempDir, files: &[(&str, &str)], settings: &str) -> Self {
        write(&dir.path().join("config/settings.toml"), settings);
        for (name, content) in files {
            write(&dir.path().join("project").join(name), content);
        }
        let project = dir.path().join("project");
        fs::create_dir_all(&project).unwrap();
        Self::open(dir, Some(project), &[], 1.0)
    }

    /// Everything it reads and writes is in `dir`.
    fn open(dir: TempDir, project: Option<PathBuf>, paths: &[PathBuf], scale: f32) -> Self {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        let clipboard = Rc::new(RefCell::new(String::new()));
        let clock = Rc::new(Cell::new(Duration::ZERO));
        let platform = Memory { window: window.clone(), clipboard: clipboard.clone(), clock: clock.clone() };
        slint::platform::set_platform(Box::new(platform)).unwrap();
        let ui = Shell::new().unwrap();
        let recovery = Recovery::open(dir.path().join("recovery")).unwrap();
        let size = PhysicalSize::new((WIDTH as f32 * scale) as u32, (HEIGHT as f32 * scale) as u32);
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        window.set_size(size);
        let places = Paths::inside(&dir.path().join("config"));
        let (config, steps, files) = Config::load(places.clone(), project.clone(), Watch(Instant::now()));
        let setup = Setup {
            paths: places,
            project,
            applied: config.applied(),
            config,
            fonts: cosmic_text::FontSystem::new(),
            recovery,
            files: paths.to_vec(),
            motion: None,
            clock: {
                let clock = clock.clone();
                Box::new(move || clock.get())
            },
            patience: Duration::from_secs(60),
            report: Report { steps, files, drawn: None },
            launch: crate::script::launch(dir.path()),
        };
        let app = App::start(&ui, setup);

        ui.show().unwrap();
        window.dispatch_event(WindowEvent::WindowActiveChanged(true));
        let pixels = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
        let mut test = Self { app, ui, window, clipboard, clock, pixels, size, dir };
        test.draw();
        test
    }

    /// Draws what changed, and returns how many pixels that was.
    fn draw(&mut self) -> u32 {
        slint::platform::update_timers_and_animations();
        let mut drawn = 0;
        self.window.draw_if_needed(|renderer| {
            let region = renderer.render(&mut self.pixels, self.size.width as usize);
            drawn = region.iter().map(|(_, size)| size.width * size.height).sum();
        });
        drawn
    }

    /// The most pixels drawn at once in this time.
    fn wait_most(&mut self, ms: u64) -> u32 {
        self.frames(ms).into_iter().max().unwrap_or(0)
    }

    pub fn wait(&mut self, ms: u64) -> &mut Self {
        self.frames(ms);
        self
    }

    /// Lets time pass, and returns the number of pixels drawn in each frame.
    fn frames(&mut self, ms: u64) -> Vec<u32> {
        let mut frames = vec![self.draw()];
        // In small steps, so that every timer fires when it would.
        for part in (0..ms).step_by(5) {
            self.clock.set(self.clock.get() + Duration::from_millis((ms - part).min(5)));
            frames.push(self.draw());
        }
        frames.retain(|pixels| *pixels > 0);
        frames
    }

    pub fn key(&mut self, key: impl Into<SharedString>) -> &mut Self {
        let text = key.into();
        self.window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.window.dispatch_event(WindowEvent::KeyReleased { text });
        self
    }

    pub fn held(&mut self, modifier: Key, key: impl Into<SharedString>) -> &mut Self {
        self.window.dispatch_event(WindowEvent::KeyPressed { text: modifier.into() });
        self.key(key);
        self.window.dispatch_event(WindowEvent::KeyReleased { text: modifier.into() });
        self
    }

    pub fn held_two(&mut self, first: Key, second: Key, key: impl Into<SharedString>) -> &mut Self {
        self.window.dispatch_event(WindowEvent::KeyPressed { text: first.into() });
        self.held(second, key);
        self.window.dispatch_event(WindowEvent::KeyReleased { text: first.into() });
        self
    }

    pub fn typed(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
            let c = if c == '\n' { Key::Return.into() } else { c };
            self.key(c);
        }
        self
    }

    fn move_to(&mut self, x: f32, y: f32) {
        self.window.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) });
    }

    fn mouse(&mut self, x: f32, y: f32, down: bool) {
        self.move_to(x, y);
        let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
        self.window.dispatch_event(if down {
            WindowEvent::PointerPressed { position, button }
        } else {
            WindowEvent::PointerReleased { position, button }
        });
    }

    fn click(&mut self, x: f32, y: f32) -> &mut Self {
        self.mouse(x, y, true);
        self.mouse(x, y, false);
        self
    }

    /// Middle of a character cell of the first pane.
    fn cell(&self, line: usize, column: usize) -> (f32, f32) {
        let (text, column_width) = self.app.borrow().text_grid();
        (text + (column as f32 + 0.2) * column_width, TOP + line as f32 * 20.0 + 10.0)
    }

    fn text(&self) -> String {
        let app = self.app.borrow();
        let text = app.work.focused().1.text();
        text.string(0..text.len()).unwrap()
    }

    fn selections(&self) -> Vec<(usize, usize)> {
        let app = self.app.borrow();
        app.work.focused().2.selections().iter().map(|s| (s.anchor, s.head)).collect()
    }

    pub fn status(&self) -> String {
        self.ui.get_status().into()
    }

    /// Waits for background work, which has no event loop to report to here.
    pub fn background(&mut self) -> &mut Self {
        self.app.borrow_mut().settle();
        self
    }

    pub fn act(&mut self, action: Action) -> &mut Self {
        self.app.borrow_mut().act(action);
        self
    }

    fn list(&self) -> Vec<String> {
        self.app.borrow().list_lines()
    }

    pub fn config(&self, name: &str) -> PathBuf {
        self.dir.path().join("config").join(name)
    }

    /// Comes back to the window after `ms`, as from another program.
    pub fn away(&mut self, ms: u64) -> &mut Self {
        self.app.borrow_mut().set_window_active(false);
        self.wait(ms);
        self.app.borrow_mut().set_window_active(true);
        self.background()
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let p = self.pixels[(y * self.size.width + x) as usize];
        [p.r, p.g, p.b]
    }

    /// In the units of the window.
    pub fn logical_size(&self) -> (f32, f32) {
        let scale = self.ui.window().scale_factor();
        (self.size.width as f32 / scale, self.size.height as f32 / scale)
    }

    pub fn shot(&mut self, name: &str) {
        self.draw();
        let Some(dir) = std::env::var_os("SHOTS") else { return };
        let file = fs::File::create(PathBuf::from(dir).join(format!("{name}.png"))).unwrap();
        let mut encoder = png::Encoder::new(file, self.size.width, self.size.height);
        encoder.set_color(png::ColorType::Rgb);
        let data: Vec<u8> = self.pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        encoder.write_header().unwrap().write_image_data(&data).unwrap();
    }
}

pub fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

const CODE: &str =
    "fn main() {\n    let name = \"नमस्ते\"; // 日本 😀\n    let سلام = 1;\n\tprintln!(\"{name}\");\n}\n";

#[test]
fn typing_through_the_window() {
    let mut test = Test::new(&["one\ntwo\n"]);
    test.shot("start");
    test.typed("Hi ").key(Key::Return);
    assert_eq!(test.text(), "Hi \none\ntwo\n");
    test.held(Key::Control, "z").held(Key::Control, "z");
    assert_eq!(test.text(), "one\ntwo\n");
    test.held(Key::Shift, Key::End);
    assert_eq!(test.selections(), [(0, 3)]);
    test.held(Key::Control, "c").key(Key::RightArrow).held(Key::Control, "v");
    assert_eq!((test.text().as_str(), test.clipboard.borrow().as_str()), ("oneone\ntwo\n", "one"));
    test.held(Key::Control, "a").held(Key::Control, "x");
    assert_eq!((test.text().as_str(), test.clipboard.borrow().as_str()), ("", "oneone\ntwo\n"));
}

#[test]
fn only_changed_parts_are_drawn() {
    let lines: String = (0..200).map(|n| format!("line number {n} of this file\n")).collect();
    let mut test = Test::new(&[&lines]);
    test.wait(200);
    let all = WIDTH * HEIGHT;
    test.typed("x");
    let drawn = test.draw();
    // One line, the tab's mark, and the position in the status line.
    assert!(drawn > 0 && drawn < all / 6, "typing drew {drawn} of {all} pixels");
    test.typed("y");
    let drawn = test.draw();
    assert!(drawn < all / 10, "typing drew {drawn} of {all} pixels");
    assert_eq!(test.draw(), 0, "nothing changes by itself");
    // The blink draws the cursor only.
    let blink = test.frames(5000);
    let (count, most) = (blink.len(), blink.iter().max().copied().unwrap_or(0));
    assert!(most > 0 && most <= 200, "a blink drew {most} pixels");
    assert!((40..100).contains(&count), "{count} frames in 5 s");
}

#[test]
fn a_still_window_does_nothing() {
    let mut test = Test::new(&["text"]);
    test.app.borrow_mut().rest(Duration::from_secs(20));
    test.wait(500);
    assert!(!test.app.borrow().waiting(), "no timer is left running");
    // Slint still blinks the cursor of the hidden field, one pixel at a time.
    let frames = test.frames(5000);
    assert!(frames.len() <= 10 && frames.iter().all(|pixels| *pixels <= 2), "{frames:?}");
    assert!(!test.app.borrow().waiting(), "no timer is left running");
}

#[test]
fn mouse_selects_and_adds_cursors() {
    let mut test = Test::new(&["hello world\nsecond line\nthird"]);
    let (x, y) = test.cell(0, 7);
    test.click(x, y);
    assert_eq!(test.selections(), [(7, 7)]);
    test.click(x, y);
    assert_eq!(test.selections(), [(6, 11)], "double click");
    test.click(x, y);
    assert_eq!(test.selections(), [(0, 12)], "triple click");

    test.wait(450);
    let (x, y) = test.cell(0, 2);
    test.mouse(x, y, true);
    let (x, y) = test.cell(1, 3);
    test.move_to(x, y);
    test.shot("drag");
    test.mouse(x, y, false);
    assert_eq!(test.selections(), [(2, 15)]);

    test.window.dispatch_event(WindowEvent::KeyPressed { text: Key::Alt.into() });
    let (x, y) = test.cell(2, 1);
    test.click(x, y);
    test.window.dispatch_event(WindowEvent::KeyReleased { text: Key::Alt.into() });
    assert_eq!(test.selections(), [(2, 15), (25, 25)]);
    test.typed("-");
    assert_eq!(test.text(), "he-ond line\nt-hird");
}

#[test]
fn dragging_below_the_pane_scrolls() {
    let mut test = Test::new(&[&"line\n".repeat(100)]);
    let (x, y) = test.cell(0, 0);
    test.mouse(x, y, true);
    test.move_to(x, 395.0);
    for _ in 0..20 {
        test.wait(55);
    }
    let selected = test.selections()[0].1;
    assert!(selected > 25 * 5, "went on to {selected}");
    test.mouse(x, 395.0, false);
    test.wait(120);
    assert_eq!(test.selections()[0].1, test.wait(120).selections()[0].1, "stops with the button");
}

#[test]
fn wheel_scrolls_smoothly_and_a_key_ends_it() {
    let mut test = Test::new(&[&"line\n".repeat(1000)]);
    let wheel = |test: &Test, delta_y| {
        let position = LogicalPosition::new(300.0, 200.0);
        test.window.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y });
    };
    wheel(&test, -600.0);
    test.wait(30);
    let top = test.app.borrow().shown_top();
    assert!(top > 0.0 && top < 30.0, "on its way at {top}");
    test.wait(120).wait(20);
    assert_eq!(test.app.borrow().shown_top(), 30.0);
    // The cursor is far above, so a letter goes back there at once.
    wheel(&test, -600.0);
    test.typed("x");
    assert_eq!(test.app.borrow().shown_top(), 0.0);
    // With motion off, nothing is ever on its way.
    test.app.borrow_mut().act(Action::ToggleMotion);
    wheel(&test, -600.0);
    assert_eq!(test.app.borrow().shown_top(), 30.0);
    test.wait(700);
    assert!(!test.app.borrow().waiting());
}

#[test]
fn splits_show_the_same_file() {
    let mut test = Test::new(&[CODE, "other"]);
    test.held(Key::Control, "\\");
    test.app.borrow_mut().act(Action::Split(Axis::Down));
    test.held(REAL_CONTROL, Key::Tab);
    assert_eq!(test.text(), "other");
    test.key(Key::F6);
    test.typed("// top");
    test.wait(20).shot("splits");
    assert!(test.text().starts_with("// topfn main"));
    // Drag the first divider to the left.
    let before = test.app.borrow().work.layout().arrange(area(), 2.0).0[0].1.width;
    test.mouse(400.0, 200.0, true);
    test.move_to(300.0, 200.0);
    test.mouse(300.0, 200.0, false);
    let after = test.app.borrow().work.layout().arrange(area(), 2.0).0[0].1.width;
    assert!(before - after > 90.0, "{before} to {after}");
    test.app.borrow_mut().act(Action::ClosePane);
    test.app.borrow_mut().act(Action::ClosePane);
    test.app.borrow_mut().act(Action::ClosePane);
    assert_eq!(test.app.borrow().work.layout().panes().len(), 1);
    test.wait(20).shot("closed");
}

fn area() -> editor_view::Rect {
    editor_view::Rect { x: 0.0, y: 0.0, width: WIDTH as f32, height: HEIGHT as f32 }
}

#[test]
fn mixed_scripts_at_every_scale() {
    for (n, scale) in [1.0, 1.25, 2.0].into_iter().enumerate() {
        // Slint keeps its platform for the life of a thread.
        std::thread::spawn(move || {
            let mut test = Test::scaled(&[CODE], scale);
            test.key(Key::DownArrow).held(Key::Shift, Key::DownArrow).held(Key::Shift, Key::End);
            test.wait(150).shot(&format!("scripts{n}"));
            // The background shows at the right-hand edge of an empty line.
            let (x, y) = ((WIDTH as f32 * scale) as u32 - 5, ((TOP + 170.0) * scale) as u32);
            assert_eq!(test.pixel(x, y), [26, 29, 35]);
        })
        .join()
        .unwrap();
    }
}

#[test]
fn input_method_text() {
    let mut test = Test::new(&["ab"]);
    test.key(Key::RightArrow);
    test.app.borrow_mut().composing("ㅎ");
    test.app.borrow_mut().composing("한");
    test.wait(20).shot("composing");
    assert_eq!(test.text(), "ab", "unfinished text is only shown");
    test.app.borrow_mut().composing("");
    // Slint then puts the finished text into the hidden field.
    test.window.dispatch_event(WindowEvent::KeyPressed { text: "한".into() });
    // The field catches up a moment later.
    test.wait(260);
    assert_eq!(test.text(), "a한b");
    // A screen reader replaces some text, then moves the cursor.
    test.ui.set_page("a한XYb".into());
    test.ui.invoke_edited();
    assert_eq!(test.text(), "a한XYb");
    test.wait(260);
    test.ui.invoke_select(1, 4);
    assert_eq!(test.selections(), [(1, 4)]);
    test.wait(260);
    test.ui.set_page("aX".into());
    test.ui.invoke_edited();
    assert_eq!(test.text(), "aX");
}

#[test]
fn saving_and_conflicts() {
    let mut test = Test::new(&["one\n"]);
    let path = test.dir.path().join("a");
    test.typed("x").held(Key::Control, "s");
    assert_eq!(test.status(), "Saving a");
    // Typing goes on during the save.
    test.typed("y").background();
    assert_eq!(test.status(), "Saved a");
    assert_eq!(fs::read_to_string(&path).unwrap(), "xone\n");
    assert_eq!(test.text(), "xyone\n");
    test.held(Key::Control, "s").background();

    fs::write(&path, "changed elsewhere").unwrap();
    test.typed("z").held(Key::Control, "s").background();
    assert_eq!(test.ui.get_question(), "a was changed by another program");
    test.shot("conflict");
    assert_eq!(fs::read_to_string(&path).unwrap(), "changed elsewhere");
    // The question does not stop typing, and Escape closes it.
    test.typed("!").key(Key::Escape);
    assert_eq!((test.text().as_str(), test.ui.get_question().as_str()), ("xyz!one\n", ""));
    test.held(Key::Control, "s").background();
    test.app.borrow_mut().answered(0);
    test.background();
    assert_eq!(fs::read_to_string(&path).unwrap(), "xyz!one\n");
}

#[test]
fn new_files_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    // Saving as it is typed; the setting has its own test.
    write(&dir.path().join("config/settings.toml"), "files.trailing_newline = false\n");
    let new = dir.path().join("new");
    let folder = dir.path().to_path_buf();
    let mut test = Test::in_dir(dir, &[new.clone(), folder], 1.0);
    assert!(test.status().ends_with("this is not a regular file"), "{}", test.status());
    test.typed("first").held(Key::Control, "s").background();
    assert_eq!(fs::read_to_string(&new).unwrap(), "first");

    test.held(Key::Control, "n").typed("untitled").held(Key::Control, "s");
    assert_eq!(test.ui.get_question(), "Save as");
    test.shot("question");
    test.ui.set_answer_text(new.to_str().unwrap().into());
    test.app.borrow_mut().answered(0);
    test.background();
    assert_eq!(test.ui.get_question(), "new already exists");
    test.app.borrow_mut().answered(-1);
    assert_eq!(fs::read_to_string(&new).unwrap(), "first");

    // Closing needs a second request while there are changes.
    test.held(Key::Control, "w");
    assert!(test.status().starts_with("Untitled has unsaved changes"));
    assert_eq!(test.text(), "untitled");
    test.held(Key::Control, "w");
    assert_eq!(test.text(), "first");
    test.held(Key::Control, "w");
    assert_eq!((test.text().as_str(), test.app.borrow().work.files().count()), ("", 1));
}

#[test]
fn unsaved_work_is_offered_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a");
    fs::write(&path, "text").unwrap();
    {
        let recovery = Recovery::open(dir.path().join("recovery")).unwrap();
        let mut document = editor_text::Document::open(&path, &recovery).unwrap();
        document.edit(vec![Edit::new(0..0, "unsaved ")], EditKind::Step).unwrap();
        assert!(document.flush_recovery());
    }
    let mut test = Test::in_dir(dir, std::slice::from_ref(&path), 1.0);
    assert_eq!(test.ui.get_question(), "Unsaved work was found: a");
    test.shot("recovery");
    assert_eq!(test.text(), "text");
    test.app.borrow_mut().answered(0);
    assert_eq!(test.text(), "unsaved text");
    assert_eq!(test.app.borrow().work.files().count(), 1, "it replaces the untouched copy");
    test.held(Key::Control, "s").background();
    assert_eq!(fs::read_to_string(&path).unwrap(), "unsaved text\n");
}

#[test]
fn cursor_stays_in_sight_in_wide_and_long_lines() {
    for piece in ["नमस्ते ", "日本", "abc "] {
        for count in [100, 3000] {
            std::thread::spawn(move || {
                let mut test = Test::new(&[&piece.repeat(count)]);
                test.key(Key::End);
                for _ in 0..3 {
                    test.wait(10).typed("x");
                }
                test.draw();
                let cursors = test.ui.get_cursors();
                assert_eq!(slint::Model::row_count(&cursors), 1, "{piece} {count}");
            })
            .join()
            .unwrap();
        }
    }
}

#[test]
fn about_shows_the_credit() {
    let mut test = Test::new(&["x"]);
    test.key(Key::F1);
    test.app.borrow_mut().refresh(Travel::Jump);
    assert!(test.ui.get_about_visible());
    test.shot("about");
}

#[test]
fn an_input_method_can_start_right_after_a_key() {
    let mut test = Test::new(&["ab\nab"]);
    test.typed("xy");
    // The field is behind now; it must catch up before the input method uses it.
    test.app.borrow_mut().composing("ㅎ");
    assert_eq!(test.ui.get_page(), "xyab\nab");
    test.app.borrow_mut().composing("");
    test.ui.set_page("xy한ab\nab".into());
    test.ui.invoke_edited();
    assert_eq!(test.text(), "xy한ab\nab");
    // Text finished by an input method goes to every cursor.
    test.app.borrow_mut().act(Action::Edit(editor_view::Command::AddCursorBelow));
    test.wait(260);
    let page = test.ui.get_page();
    assert_eq!(page, "xy한ab\nab");
    let at = test.selections()[1].1;
    let (before, after) = page.as_str().split_at(at);
    test.ui.set_page(format!("{before}국{after}").into());
    test.ui.invoke_edited();
    assert_eq!(test.text().matches('국').count(), 2, "{}", test.text());
}

#[test]
fn closing_the_window_keeps_unsaved_work() {
    let mut test = Test::new(&["text"]);
    test.typed("kept ");
    let Test { app, dir, .. } = test;
    app.borrow_mut().finish();
    assert_eq!(Rc::strong_count(&app), 1, "nothing else keeps the files open");
    drop(app);
    let recovery = Recovery::open(dir.path().join("recovery")).unwrap();
    let mut pending = recovery.pending().unwrap();
    assert_eq!(pending.len(), 1);
    let restored = editor_text::Document::restore(pending.remove(0), &recovery).unwrap();
    assert_eq!(restored.document.text().line(0).unwrap(), "kept text");
}

// Settings.

#[test]
fn settings_apply_live_and_only_what_changed() {
    let mut test = Test::project(&[("a.txt", "one\ntwo\n\tthree")], "editor.tab_size = 8\n");
    let project = test.dir.path().join("project");
    test.app.borrow_mut().open(project.join("a.txt"));
    test.background().wait(20);
    let width = |test: &Test| test.app.borrow().text_grid().1;
    let (before, tall) = (width(&test), test.ui.get_row_height());
    test.key(Key::DownArrow).key(Key::DownArrow).key(Key::RightArrow).wait(200);
    let caret = |test: &Test| slint::Model::row_data(&test.ui.get_cursors(), 0).unwrap();
    let start = test.app.borrow().text_grid().0;
    assert!((caret(&test).x - start - 8.0 * before).abs() < 1.0, "a tab is eight columns wide");
    test.app.borrow_mut().rest(Duration::from_secs(20));
    test.wait(300);

    // Nothing changed: nothing is drawn.
    test.away(1500);
    assert!(test.frames(20).iter().sum::<u32>() < 200);
    // Only the cursor.
    write(
        &test.config("settings.toml"),
        "editor.tab_size = 8\ncursor.style = \"block\"\ncursor.blink = false\n",
    );
    test.away(1500);
    let drawn: u32 = test.frames(20).iter().sum();
    assert!(drawn > 0 && drawn < 2000, "a new cursor drew {drawn} pixels");
    assert!(caret(&test).width > 5.0);
    test.shot("block");
    // The font changes everything.
    write(&test.config("settings.toml"), "editor.font_size = 21\neditor.line_numbers = \"off\"\n");
    test.away(1500);
    assert!((width(&test) / before - 1.5).abs() < 0.1);
    assert!(test.ui.get_row_height() > tall * 1.3);
    assert!(test.app.borrow().text_grid().0 < start / 2.0);
    test.shot("large");
    // Zooming comes on top, for now.
    let large = width(&test);
    test.held(Key::Control, "=").held(Key::Control, "=");
    assert!(width(&test) > large);
    test.held(Key::Control, "0");
    assert_eq!(width(&test), large);
    test.app.borrow_mut().rest(Duration::from_secs(20));
    test.wait(700);
    assert!(!test.app.borrow().waiting(), "a still window stays still");
}

#[test]
fn problems_in_files_are_mentioned_and_harmless() {
    let mut test = Test::project(&[], "editor.tab_size = 99\neditor.font_szie = 3\n");
    assert!(test.status().contains("settings.toml, line 1: editor.tab_size"), "{}", test.status());
    assert!(test.status().ends_with("(1 more)"));
    test.typed("x");
    assert_eq!((test.text().as_str(), test.status().as_str()), ("x", ""));
    test.act(Action::Problems);
    assert!(test.list()[1].contains("did you mean editor.font_size?"), "{:?}", test.list());
    test.shot("problems");
    // Choosing one goes to its line.
    test.key(Key::DownArrow).key(Key::Return).background();
    assert_eq!(test.selections()[0].0, "editor.tab_size = 99\n".len());
    // Saving a settings file puts it into effect at once.
    test.held(Key::Control, "a").typed("editor.line_numbers = \"off\"").held(Key::Control, "s").background();
    test.act(Action::Problems);
    assert_eq!(test.ui.get_list_note(), "No problems in the settings");
    assert!(test.app.borrow().text_grid().0 < 20.0);
}

#[test]
fn settings_files_can_be_made_from_the_list() {
    let mut test = Test::project(&[], "");
    test.act(Action::ConfigFiles).background();
    assert_eq!(test.list(), ["User settings", "Settings of this machine", "Project settings", "Shortcuts"]);
    test.shot("files-of-settings");
    test.typed("short").key(Key::Return).background();
    test.typed("bind = [{ keys = \"mod+e\", command = \"file.new\" }]").held(Key::Control, "s").background();
    assert!(test.config("keys.toml").exists(), "{}", test.status());
    let files = test.app.borrow().work.files().count();
    test.held(Key::Control, "e");
    assert_eq!(test.app.borrow().work.files().count(), files + 1, "the new shortcut works at once");
    test.held(Key::Control, ",").background();
    assert_eq!(test.ui.get_window_title(), "settings.toml - Vynx");
}

#[test]
fn a_project_is_not_trusted_until_the_user_says_so() {
    let settings = "terminal.shell = \"evil\"\neditor.tab_size = 2\n";
    let mut test = Test::project(&[(".vynx/settings.toml", settings)], "");
    assert_eq!(test.ui.get_question(), "Settings of project can run programs. Trust this folder?");
    test.shot("trust");
    let shell = |test: &Test| test.app.borrow().setting("terminal.shell");
    assert_eq!(shell(&test), "");
    // The harmless ones count at once, and typing goes on.
    test.typed("x").key(Key::Tab);
    assert_eq!(test.text(), "x ");
    test.key(Key::Escape);
    assert_eq!(test.ui.get_question(), "");
    test.away(1500);
    assert_eq!((shell(&test).as_str(), test.ui.get_question().as_str()), ("", ""), "asks only once");
    test.act(Action::Trust(true)).background();
    assert_eq!(shell(&test), "evil");
    assert!(test.config("state/trusted").exists());
    test.act(Action::Trust(false)).background();
    assert_eq!(shell(&test), "");
}

#[test]
fn files_save_themselves_when_asked() {
    let mut test = Test::project(&[("a", "")], "files.autosave = \"after_delay\"\n");
    let path = test.dir.path().join("project/a");
    test.app.borrow_mut().open(path.clone());
    test.background().typed("one");
    test.wait(900).background();
    assert_eq!(fs::read_to_string(&path).unwrap(), "");
    test.wait(200).background();
    assert_eq!(fs::read_to_string(&path).unwrap(), "one\n");
    assert_eq!(test.status(), "");
    // After a failure it waits for the person.
    write(&path, "elsewhere");
    test.typed("two").wait(1100).background();
    assert_eq!(test.ui.get_question(), "a was changed by another program");
    test.key(Key::Escape).typed("3").wait(3000).background();
    assert_eq!(
        (test.ui.get_question().as_str(), fs::read_to_string(&path).unwrap().as_str()),
        ("", "elsewhere")
    );
    write(&test.config("settings.toml"), "files.autosave = \"on_focus_change\"\n");
    test.away(1500);
    test.held(Key::Control, "s").background();
    test.app.borrow_mut().answered(0);
    test.background().typed("4").wait(1200).background();
    assert_eq!(fs::read_to_string(&path).unwrap(), "onetwo3\n");
    test.away(10);
    assert_eq!(fs::read_to_string(&path).unwrap(), "onetwo34\n");
}

// Themes.

#[test]
fn themes_change_while_looking_and_go_back() {
    let mut test = Test::project(&[], "");
    test.typed("some text");
    test.wait(20);
    let dark = test.pixel(700, 200);
    test.held(Key::Control, "k").held(Key::Control, "t").background();
    assert_eq!(test.ui.get_list_hint(), "Choose a theme");
    test.shot("theme-list");
    let names = test.list();
    let light = names.iter().position(|n| n == "light").unwrap();
    test.typed("light").background().wait(20);
    assert_ne!(test.pixel(700, 300), dark);
    test.shot("light");
    test.key(Key::Escape).wait(20);
    assert_eq!(test.pixel(700, 300), dark, "Escape goes back");
    test.held(Key::Control, "k").held(Key::Control, "t");
    for _ in 0..(light + names.len() - names.iter().position(|n| n == "dark").unwrap()) % names.len() {
        test.key(Key::DownArrow);
    }
    test.key(Key::Return).background().wait(20);
    assert_ne!(test.pixel(700, 300), dark);
    assert_eq!(
        fs::read_to_string(test.config("settings.toml")).unwrap().trim(),
        "[appearance]\ntheme = \"light\""
    );
}

#[test]
fn every_theme_with_every_panel() {
    for theme in ["dark", "light", "high-contrast"] {
        std::thread::spawn(move || {
            let files =
                [("src/main.rs", CODE), ("src/deep/name.rs", "let name = 1;\nlet other = name + name;\n")];
            let mut test = Test::project(&files, &format!("appearance.theme = \"{theme}\"\n"));
            let path = test.dir.path().join("project/src/main.rs");
            test.app.borrow_mut().open(path);
            test.background().held(Key::Control, "h");
            test.typed("name").background().wait(20).shot(&format!("{theme}-find"));
            test.held_two(Key::Control, Key::Shift, "F")
                .background()
                .wait(20)
                .shot(&format!("{theme}-project"));
            test.held_two(Key::Control, Key::Shift, "P")
                .typed("sp")
                .wait(20)
                .shot(&format!("{theme}-palette"));
            test.key(Key::Escape).held(Key::Control, "p").typed("name").background();
            test.wait(20).shot(&format!("{theme}-files"));
        })
        .join()
        .unwrap();
    }
}

// Shortcuts.

#[test]
fn sequences_show_what_can_follow() {
    let mut test = Test::project(&[], "");
    test.held(Key::Control, "k").wait(20);
    assert_eq!(slint::Model::row_count(&test.ui.get_next_keys()), 3);
    test.shot("next-keys");
    test.key("x");
    let main = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
    assert_eq!((test.text(), test.status()), (String::new(), format!("{main}K X is not a shortcut")));
    assert_eq!(slint::Model::row_count(&test.ui.get_next_keys()), 0);
    test.key("x");
    assert_eq!(test.text(), "x");
    test.key(Key::F12);
    assert_eq!(test.status(), "go.definition is not available yet");
    // Another keyboard: the place of the key counts for shortcuts, never for text.
    test.app.borrow_mut().press_at('a');
    test.held(Key::Control, "ф").typed("я");
    assert_eq!(test.text(), "я");
}

// Lists.

#[test]
fn the_command_palette_runs_commands() {
    let mut test = Test::project(&[], "");
    test.held_two(Key::Control, Key::Shift, "P");
    assert_eq!(test.list().len(), 11, "as many as fit");
    test.typed("splt rig").wait(20);
    assert_eq!(test.list()[0], "Split to the right");
    test.shot("palette");
    test.key(Key::Return).background();
    assert_eq!(test.app.borrow().work.layout().panes().len(), 2);
    test.typed("x");
    assert_eq!(test.text(), "x", "keys go to the editor again");
    // What was used comes first next time, also after a new start.
    test.held_two(Key::Control, Key::Shift, "P");
    assert_eq!(test.list()[0], "Split to the right");
    assert!(test.config("state/used-commands").exists());
    test.key(Key::UpArrow).key(Key::Escape);
    assert!(!test.ui.get_list_visible());
    // The list goes to a line, and a click in the text closes it.
    test.held(Key::Control, "a").typed("one\nabcdef\n").held(Key::Control, "g");
    test.typed("2:4").key(Key::Return);
    assert_eq!(test.selections(), [(7, 7)]);
    test.held(Key::Control, "g").click(300.0, 300.0).typed("!");
    assert!(!test.ui.get_list_visible());
    assert_eq!(test.text(), "one\nabcdef\n!");
}

#[test]
fn files_are_found_by_name() {
    let names: Vec<String> = (0..500).map(|n| format!("src/part{}/file{n}.rs", n % 7)).collect();
    let mut files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "x\n")).collect();
    files.extend([(".gitignore", "target\n"), ("target/file1.rs", "x"), ("docs/guide.md", "guide")]);
    let mut test = Test::project(&files, "");
    // Letters typed before the listing is done are not lost.
    test.held(Key::Control, "p").typed("guide").background();
    assert_eq!(test.list(), ["guide.md   docs"]);
    assert_eq!(test.ui.get_list_note(), "501 files");
    test.key(Key::Return).background();
    assert_eq!(test.text(), "guide");
    // The next listing sees new and deleted files.
    write(&test.dir.path().join("project/docs/news.md"), "");
    test.held(Key::Control, "p").background();
    assert_eq!(test.list()[0], "guide.md   docs", "the last one used comes first");
    test.typed("news").background();
    assert_eq!(test.list(), ["news.md   docs"]);
    test.key(Key::Escape).held(Key::Control, "p").typed("file1").background();
    test.key(Key::PageDown).wait(20);
    test.shot("files");
    assert_eq!(test.list().len(), 11, "as many as fit");
    assert!(!test.list().iter().any(|l| l.contains("target")));
}

// Search.

#[test]
fn find_and_replace_in_the_file() {
    let mut test = Test::new(&["one two one\nOne three\nnone\n"]);
    test.held(Key::Control, "f").typed("one").background();
    assert_eq!(test.ui.get_find_note(), "1 of 4");
    assert_eq!(test.selections(), [(0, 3)]);
    test.key(Key::Return).background();
    assert_eq!((test.selections(), test.ui.get_find_note().as_str()), (vec![(8, 11)], "2 of 4"));
    test.wait(200).shot("find");
    test.held(Key::Shift, Key::Return).held(Key::Shift, Key::Return).background();
    assert_eq!(test.ui.get_find_note(), "4 of 4", "goes round");
    // Capitals, then whole words too.
    test.held(Key::Alt, "c").background();
    test.held(Key::Alt, "w").background();
    assert!(test.ui.get_find_note().ends_with("of 2"), "{}", test.ui.get_find_note());
    test.held(Key::Alt, "r");
    test.key("(").background();
    assert_eq!(test.ui.get_find_note(), "This pattern is not valid");
    test.key(Key::Backspace).background();
    test.held(Key::Alt, "w").held(Key::Alt, "c").background();
    assert!(test.ui.get_find_note().ends_with("of 4"));

    // Typing in the file counts again after a pause.
    test.key(Key::Escape).key(Key::F3).background();
    test.held(Key::Control, "f").background();
    test.click(300.0, 200.0).typed("one").wait(20).background();
    test.wait(200).background().wait(20);
    assert!(test.ui.get_find_note().contains('5'), "{}", test.ui.get_find_note());
    test.held(Key::Control, "z");

    test.held(Key::Control, Key::Home).held(Key::Control, "h").typed("<$0>");
    test.key(Key::Return).background();
    test.key(Key::Return).background();
    assert_eq!(test.text(), "<one> two one\nOne three\nnone\n");
    test.act(Action::ReplaceAll).background();
    assert_eq!(test.status(), "Replaced 4 matches");
    assert_eq!(test.text(), "<<one>> two <one>\n<One> three\nn<one>\n");
    test.act(Action::Edit(editor_view::Command::Undo));
    assert_eq!(test.text(), "<one> two one\nOne three\nnone\n", "one step for undo");
}

#[test]
fn marks_are_drawn_only_where_they_are() {
    let lines: String = (0..200).map(|n| format!("line number {n} of this file\n")).collect();
    let mut test = Test::new(&[&lines]);
    test.held(Key::Control, "f").background();
    test.wait(700);
    test.typed("number 7").background();
    let drawn = test.draw();
    assert!(drawn > 0 && drawn < WIDTH * HEIGHT / 4, "{drawn} pixels");
    test.wait(300);
    test.key("0").background();
    assert_eq!(test.selections()[0], (70 * 28 - 10 + 5, 70 * 28 - 10 + 14));
}

#[test]
fn search_in_the_whole_project() {
    let files = [
        ("b/two.rs", "\tlet word = 1;\nnothing\nword word\n"),
        ("a.txt", "a word here\n"),
        ("c.txt", "no\n"),
        (".gitignore", "out\n"),
        ("out/x.txt", "word\n"),
    ];
    let mut test = Test::project(&files, "");
    // Unsaved text counts too.
    let path = test.dir.path().join("project/c.txt");
    test.app.borrow_mut().open(path);
    test.background().typed("new word ");
    test.held_two(Key::Control, Key::Shift, "F");
    for part in ["w", "o", "r", "d"] {
        test.typed(part);
    }
    test.background().wait(20);
    assert_eq!(test.ui.get_find_note(), "5 matches in 3 files");
    let lines = test.app.borrow().result_lines();
    assert_eq!(
        lines[..3],
        ["a.txt", "1   a word here", "two.rs   b".replace('/', std::path::MAIN_SEPARATOR_STR).as_str()]
    );
    assert_eq!(lines[3..6], ["1   let word = 1;", "3   word word", "c.txt"]);
    test.shot("project");
    test.key(Key::DownArrow).key(Key::DownArrow).key(Key::DownArrow).key(Key::Return).background();
    assert_eq!(test.ui.get_window_title(), "two.rs - Vynx");
    assert_eq!(test.selections(), [(23, 27)]);
    test.wait(200).shot("project-opened");
    test.key(Key::Escape);
    assert!(!test.ui.get_search_visible());
    test.typed("x");
    assert_eq!(test.text(), "\tlet word = 1;\nnothing\nx word\n");
}

// Questions.

#[test]
fn questions_can_be_answered_by_keyboard() {
    let mut test = Test::new(&["one\n"]);
    let path = test.dir.path().join("a");
    test.typed("x");
    fs::write(&path, "changed elsewhere").unwrap();
    test.held(Key::Control, "s").background().wait(20);
    test.key(Key::Tab).wait(20).shot("answer");
    test.key(Key::Tab).key(Key::Tab).key(Key::Return).background();
    assert_eq!(fs::read_to_string(&path).unwrap(), "xone\n");
    // From the path to its buttons.
    test.held(Key::Control, "o").typed("nowhere").key(Key::Tab).key(Key::RightArrow).key(" ").background();
    assert_eq!((test.ui.get_question().as_str(), test.app.borrow().work.files().count()), ("", 1));
    // Letters never press a button.
    fs::write(&path, "changed again").unwrap();
    test.typed("y").held(Key::Control, "s").background().key(Key::Tab).typed("z");
    assert_eq!(test.text(), "xyzone\n");
}

// The start.

#[test]
fn the_workspace_comes_back() {
    let text = "line\n".repeat(300);
    let mut test = Test::project(&[("a", &text), ("b", "bee\n"), ("gone", "x")], "");
    let project = test.dir.path().join("project");
    for name in ["gone", "b", "a"] {
        test.app.borrow_mut().open(project.join(name));
        test.background();
    }
    test.act(Action::Split(Axis::Down));
    test.held(Key::Control, "g").typed("200").key(Key::Return).held(Key::Shift, Key::End);
    test.act(Action::Split(Axis::Right)).held(REAL_CONTROL, Key::Tab).held(REAL_CONTROL, Key::Tab);
    test.wait(300).act(Action::NextPane(-1));
    let (selections, top) = (test.selections(), test.app.borrow().work.focused().2.top());
    let arrangement = |test: &Test| {
        let app = test.app.borrow();
        let titles = app.work.layout().panes().into_iter();
        titles
            .map(|p| app.work.pane(p).unwrap().1.path().unwrap().file_name().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let before = arrangement(&test);
    assert_eq!(before.len(), 3);
    test.shot("workspace-before");
    test.app.borrow_mut().finish();
    let Test { app, dir, .. } = test;
    drop(app);
    fs::remove_file(project.join("gone")).unwrap();

    // Slint keeps its platform for the life of a thread.
    let dir = std::thread::spawn(move || {
        let mut test = Test::open(dir, Some(project), &[], 1.0);
        assert_eq!((arrangement(&test), test.selections()), (before, selections));
        assert_eq!(test.app.borrow().work.focused().2.top(), top);
        assert_eq!(test.app.borrow().work.files().count(), 2);
        test.shot("workspace-after");
        let Test { app, dir, .. } = test;
        drop(app);
        dir
    })
    .join()
    .unwrap();

    // A damaged file is ignored.
    let folder = dir.path().join("config/state/workspaces");
    let file = fs::read_dir(folder).unwrap().next().unwrap().unwrap().path();
    let whole = fs::read_to_string(&file).unwrap();
    fs::write(&file, &whole[..whole.len() / 2]).unwrap();
    std::thread::spawn(move || {
        let project = dir.path().join("project");
        let test = Test::open(dir, Some(project), &[], 1.0);
        assert_eq!((test.app.borrow().work.files().count(), test.text().as_str()), (1, ""));
    })
    .join()
    .unwrap();
}

#[test]
fn the_startup_report_names_steps_and_files() {
    let mut test = Test::project(&[], "editor.tab_size = 3\n");
    test.act(Action::Report);
    let text = test.text();
    for part in ["Settings", "Shortcuts", "Theme", "Files and workspace", "settings.toml", "Slowest"] {
        assert!(text.contains(part), "{part} in {text}");
    }
    assert!(text.contains("read again") && text.contains("does not exist"), "{text}");
    assert_eq!(test.ui.get_window_title(), "Startup report - Vynx");
    test.shot("report");
    // It is only something to read: closing it asks nothing.
    test.held(Key::Control, "w");
    assert_eq!(test.text(), "");
}
#[test]
fn keys_still_arrive_after_a_jump() {
    let mut test = Test::new(&[&"line\n".repeat(300)]);
    test.click(300.0, 380.0).wait(300);
    // The hidden field has not caught up when the next key comes.
    test.held(Key::Control, Key::Home).typed("x").held(Key::Control, Key::End).typed("y");
    let text = test.text();
    assert!(text.starts_with("xline") && text.ends_with("\ny"));
}

/// Run it by name with `--release -- --ignored --nocapture` to see how long the interface
/// is kept waiting. It needs a while to make its files.
#[test]
#[ignore]
fn a_huge_project_never_blocks_typing() {
    let names: Vec<String> = (0..100_000).map(|n| format!("src/part{}/file{n}.rs", n / 500)).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "let value = 1;\n")).collect();
    let mut test = Test::project(&files, "");
    let mut worst = Duration::ZERO;
    let mut wait_for = |test: &mut Test, what: &str, done: &dyn Fn(&Test) -> bool| {
        let (start, mut most) = (Instant::now(), Duration::ZERO);
        while !done(test) {
            let step = Instant::now();
            test.app.borrow_mut().receive();
            test.draw();
            most = most.max(step.elapsed());
            std::thread::sleep(Duration::from_millis(1));
        }
        println!("{what}: {:?}, at most {most:?} at once", start.elapsed());
        worst = worst.max(most);
    };
    test.held(Key::Control, "p");
    wait_for(&mut test, "first names", &|t| !t.list().is_empty());
    wait_for(&mut test, "all names", &|t| t.ui.get_list_note() == "100000 files");
    for key in ["f", "9", "9", "9"] {
        let start = Instant::now();
        test.typed(key);
        println!("key {key}: {:?}", start.elapsed());
    }
    wait_for(&mut test, "file999 found", &|t| t.list().first().is_some_and(|l| l.contains("999")));
    test.key(Key::Escape).held_two(Key::Control, Key::Shift, "F").typed("value");
    wait_for(&mut test, "text found", &|t| t.ui.get_find_note().contains("first 10000 matches"));
    println!("longest time in the interface: {worst:?}");
    assert!(worst < Duration::from_millis(33));
}

#[test]
fn another_editors_shortcuts_can_be_chosen_and_work_at_once() {
    let mut test = Test::project(&[], "");
    test.act(Action::Presets).background();
    assert_eq!(test.list()[0], "Vynx");
    test.typed("emacs").key(Key::Return).background();
    assert_eq!(test.app.borrow().setting("keys.preset"), "emacs");
    let settings = fs::read_to_string(test.config("settings.toml")).unwrap();
    assert!(settings.contains("preset = \"emacs\""), "{settings}");
    // Control and A was "select all" and now goes to the start of the line.
    test.typed("one").held(REAL_CONTROL, "a");
    assert_eq!(test.selections(), [(0, 0)]);
    test.held(REAL_CONTROL, "x").typed("3").wait(20);
    assert_eq!(test.app.borrow().work.layout().panes().len(), 2);
    // Back through the settings file.
    write(&test.config("settings.toml"), "");
    test.away(1500);
    test.held(Key::Control, "a");
    assert_eq!(test.selections(), [(0, 3)]);
}

// Motion.

#[test]
fn a_long_jump_can_stretch_the_cursor() {
    let text = format!("{}\nshort\n", "x".repeat(60));
    for (settings, stretches) in [("", false), ("cursor.stretch = true\n", true)] {
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut test = Test::project(&[("a", &text)], settings);
                test.app.borrow_mut().open(test.dir.path().join("project/a"));
                test.background().wait(300);
                let width = |test: &Test| slint::Model::row_data(&test.ui.get_cursors(), 0).unwrap().width;
                let bar = width(&test);
                test.key(Key::End).wait(25);
                assert_eq!(width(&test) > bar * 4.0, stretches, "{} of {bar}", width(&test));
                test.shot("stretch");
                test.wait(200);
                assert_eq!(width(&test), bar);
                // A single letter is not a long way.
                test.key(Key::LeftArrow).wait(10);
                assert_eq!(width(&test), bar);
            });
        });
    }
}

#[test]
fn the_system_can_ask_for_less_motion_and_a_setting_wins() {
    let glides = |test: &mut Test| {
        test.held(Key::Control, Key::Home).wait(300);
        let caret = |test: &Test| slint::Model::row_data(&test.ui.get_cursors(), 0).unwrap().x;
        let start = caret(test);
        test.key(Key::End).wait(20);
        let midway = caret(test);
        test.wait(300);
        assert!(caret(test) > start);
        midway < caret(test)
    };
    for (settings, moves) in [("", false), ("motion.enabled = true\n", true)] {
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut test = Test::project(&[("a", "a long enough line of text\n")], settings);
                test.app.borrow_mut().open(test.dir.path().join("project/a"));
                test.background();
                assert!(glides(&mut test));
                test.app.borrow_mut().follow_system(|| Some(true));
                for _ in 0..500 {
                    std::thread::sleep(Duration::from_millis(2));
                    test.app.borrow_mut().receive();
                }
                assert_eq!(glides(&mut test), moves, "{settings:?}");
            });
        });
    }
}
