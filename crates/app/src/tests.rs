//! The real window, drawn into memory. Nothing here needs a display, and the clipboard
//! is a variable. Set `SHOTS=<folder>` to get each `shot` as a picture.

use crate::{
    app::{App, Shared, Travel},
    keymap::Action,
    theme::DARK,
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
    path::PathBuf,
    rc::Rc,
    time::Duration,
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

struct Test {
    app: Shared,
    ui: Shell,
    window: Rc<MinimalSoftwareWindow>,
    clipboard: Rc<RefCell<String>>,
    clock: Rc<Cell<Duration>>,
    pixels: Vec<Rgb8Pixel>,
    size: PhysicalSize,
    dir: TempDir,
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
                std::fs::write(&path, content).unwrap();
                path
            })
            .collect();
        Self::in_dir(dir, &paths, scale)
    }

    fn in_dir(dir: TempDir, paths: &[PathBuf], scale: f32) -> Self {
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
        let app = App::start(&ui, &DARK, recovery, paths, true, {
            let clock = clock.clone();
            Box::new(move || clock.get())
        });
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

    fn wait(&mut self, ms: u64) -> &mut Self {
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

    fn key(&mut self, key: impl Into<SharedString>) -> &mut Self {
        let text = key.into();
        self.window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.window.dispatch_event(WindowEvent::KeyReleased { text });
        self
    }

    fn held(&mut self, modifier: Key, key: impl Into<SharedString>) -> &mut Self {
        self.window.dispatch_event(WindowEvent::KeyPressed { text: modifier.into() });
        self.key(key);
        self.window.dispatch_event(WindowEvent::KeyReleased { text: modifier.into() });
        self
    }

    fn typed(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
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

    fn status(&self) -> String {
        self.ui.get_status().into()
    }

    /// Waits for background work, which has no event loop to report to here.
    fn background(&mut self) -> &mut Self {
        self.app.borrow_mut().finish();
        self
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let p = self.pixels[(y * self.size.width + x) as usize];
        [p.r, p.g, p.b]
    }

    fn shot(&mut self, name: &str) {
        self.draw();
        let Some(dir) = std::env::var_os("SHOTS") else { return };
        let file = std::fs::File::create(PathBuf::from(dir).join(format!("{name}.png"))).unwrap();
        let mut encoder = png::Encoder::new(file, self.size.width, self.size.height);
        encoder.set_color(png::ColorType::Rgb);
        let data: Vec<u8> = self.pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        encoder.write_header().unwrap().write_image_data(&data).unwrap();
    }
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
    test.held(Key::Control, Key::Tab);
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
            assert_eq!(test.pixel(x, y), DARK.background);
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
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "xone\n");
    assert_eq!(test.text(), "xyone\n");
    test.held(Key::Control, "s").background();

    std::fs::write(&path, "changed elsewhere").unwrap();
    test.typed("z").held(Key::Control, "s").background();
    assert_eq!(test.ui.get_question(), "a was changed by another program");
    test.shot("conflict");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "changed elsewhere");
    // The question does not stop typing, and Escape closes it.
    test.typed("!").key(Key::Escape);
    assert_eq!((test.text().as_str(), test.ui.get_question().as_str()), ("xyz!one\n", ""));
    test.held(Key::Control, "s").background();
    test.app.borrow_mut().answered(0);
    test.background();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "xyz!one\n");
}

#[test]
fn new_files_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    let new = dir.path().join("new");
    let folder = dir.path().to_path_buf();
    let mut test = Test::in_dir(dir, &[new.clone(), folder], 1.0);
    assert!(test.status().ends_with("this is not a regular file"), "{}", test.status());
    test.typed("first").held(Key::Control, "s").background();
    assert_eq!(std::fs::read_to_string(&new).unwrap(), "first");

    test.held(Key::Control, "n").typed("untitled").held(Key::Control, "s");
    assert_eq!(test.ui.get_question(), "Save as");
    test.shot("question");
    test.ui.set_answer_text(new.to_str().unwrap().into());
    test.app.borrow_mut().answered(0);
    test.background();
    assert_eq!(test.ui.get_question(), "new already exists");
    test.app.borrow_mut().answered(-1);
    assert_eq!(std::fs::read_to_string(&new).unwrap(), "first");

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
    std::fs::write(&path, "text").unwrap();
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
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "unsaved text");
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
