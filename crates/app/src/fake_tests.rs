//! The fake language: every text about 40% longer, accented and in brackets. A visible
//! text without the brackets has no key, and a bracketed one that does not fit shows
//! where a real translation would be cut off.

use super::tests::{Test, write};
use crate::{commands::Action, strings, ui::Check};
use slint::{ComponentHandle, platform::Key};
use std::{cell::RefCell, fmt::Write, rc::Rc};

fn fake(english: &str) -> String {
    const PLAIN: &str = "aceinosuyzACEINOSUYZ";
    const ACCENTED: &str = "áçéíñóšúýžÁÇÉÍÑÓŠÚÝŽ";
    let mut out = String::from("⟦");
    let mut gap = false;
    for c in english.chars() {
        gap = (gap || c == '{') && c != '}';
        let accented = PLAIN.find(c).and_then(|n| ACCENTED.chars().nth(n)).filter(|_| !gap);
        out.push(accented.unwrap_or(c));
    }
    // The brackets count towards the extra length.
    let extra = (english.chars().count() * 2).div_ceil(5).saturating_sub(2);
    out.extend(std::iter::repeat_n('~', extra));
    out.push('⟧');
    out
}

/// Symbols on buttons are not words.
fn pack() -> String {
    let mut pack = String::from("language = \"en\"\n[text]\n");
    for known in strings::known().iter().filter(|k| !k.key.ends_with("Symbol")) {
        let text = fake(known.english);
        let text = text.replace('\\', "\\\\").replace('"', "\\\"");
        if known.counted {
            writeln!(pack, "{} = {{ one = \"{text}\", other = \"{text}\" }}", known.key).unwrap();
        } else {
            writeln!(pack, "{} = \"{text}\"", known.key).unwrap();
        }
    }
    pack
}

#[derive(Debug, Clone)]
struct Seen {
    text: String,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    wanted: f32,
}

struct Screen {
    test: Test,
    seen: Rc<RefCell<Vec<Seen>>>,
    pass: i32,
    /// Everything wrong on every screen, to be told at once.
    wrong: Vec<String>,
}

impl Screen {
    fn new(files: &[(&str, &str)], settings: &str) -> Self {
        let settings = format!("appearance.display_language = \"qps\"\n{settings}");
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("config/languages/qps.toml"), &pack());
        let test = Test::project_in(dir, files, &settings);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let found = seen.clone();
        test.ui.global::<Check>().on_found(move |text, x, y, width, height, wanted| {
            found.borrow_mut().push(Seen { text: text.into(), x, y, width, height, wanted });
        });
        Self { test, seen, pass: 0, wrong: Vec::new() }
    }

    /// Looks at what is on the screen now. `data` is what may appear without brackets:
    /// names of files, their contents, and the like.
    fn check(&mut self, screen: &str, data: &[&str]) {
        self.test.wait(50).shot(&format!("fake-{screen}"));
        // Elements made by the last step take note of the pass first.
        self.pass += 1;
        self.test.ui.global::<Check>().set_pass(self.pass);
        self.seen.borrow_mut().clear();
        self.test.wait(20);
        let (wide, high) = self.test.logical_size();
        let mut seen = self.seen.borrow().clone();
        seen.retain(|s| !s.text.is_empty() && s.width > 0.0 && s.height > 0.0 && s.x < wide && s.y < high);
        assert!(!seen.is_empty(), "{screen}: nothing was seen");
        for (n, a) in seen.iter().enumerate() {
            if let Some(word) = unknown(&a.text, data) {
                self.wrong.push(format!("{screen}: no key for {word:?} in {:?}", a.text));
            }
            // A message about a mistake in a file can be longer than any window.
            if a.text.contains('⟦') && !a.text.contains("settings.toml, ") && a.wanted > a.width + 0.5 {
                self.wrong.push(format!("{screen}: cut off, {} of {}: {:?}", a.width, a.wanted, a.text));
            }
            if a.x < -0.5 || a.x + a.width > wide + 0.5 || a.y + a.height > high + 0.5 {
                self.wrong.push(format!("{screen}: outside the window: {a:?}"));
            }
            for b in &seen[n + 1..] {
                let over = |a: f32, al: f32, b: f32, bl: f32| (a + al).min(b + bl) - a.max(b) > 0.5;
                if over(a.x, a.width, b.x, b.width) && over(a.y, a.height, b.y, b.height) {
                    self.wrong.push(format!("{screen}: {:?} overlaps {:?}", a.text, b.text));
                }
            }
        }
    }

    fn done(self) {
        assert!(self.wrong.is_empty(), "{:#?}", self.wrong);
    }
}

/// The first word outside all brackets that is not known to be data.
fn unknown(text: &str, data: &[&str]) -> Option<String> {
    let mut outside = String::new();
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '⟦' => depth += 1,
            '⟧' => depth -= 1,
            c if depth == 0 => outside.push(c),
            _ => {}
        }
    }
    for known in data.iter().chain(&[crate::NAME, env!("CARGO_PKG_VERSION")]) {
        outside = outside.replace(known, " ");
    }
    // Shortcuts, and the symbols of buttons.
    const KEYS: [&str; 16] = [
        "Ctrl",
        "Shift",
        "Alt",
        "Super",
        "Win",
        "Enter",
        "Esc",
        "Tab",
        "Space",
        "Backspace",
        "Delete",
        "Insert",
        "Home",
        "End",
        "Page",
        "Up",
    ];
    const MORE: [&str; 6] = ["Down", "Left", "Right", "Aa", "W", "Plus"];
    let mut words = outside.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty());
    words
        .find(|w| {
            let key = w.chars().count() == 1 && w.chars().all(char::is_uppercase);
            !(key || KEYS.contains(w) || MORE.contains(w) || *w == "PageUp" || *w == "PageDown" || *w == "F")
        })
        .map(str::to_owned)
}

const FILES: [(&str, &str); 2] = [("main.rs", "let name = 1;\nlet other = name;\n"), ("lib.rs", "name\n")];
const DATA: [&str; 7] = ["main.rs", "lib.rs", "let name", "let other", "name", "project", "qps"];

#[test]
fn tabs_status_about_and_bars_fit_and_have_keys() {
    let mut screen = Screen::new(&FILES, "");
    screen.check("start", &DATA);
    let path = screen.test.dir.path().join("project/main.rs");
    screen.test.app.borrow_mut().open(path);
    screen.test.background();
    screen.check("opened", &DATA);
    screen.test.act(Action::Edit(editor_view::Command::AddCursorBelow));
    screen.check("cursors", &DATA);
    screen.test.key(Key::Escape).typed("x");
    screen.check("unsaved", &DATA);
    screen.test.act(Action::About);
    screen.check("about", &DATA);
    screen.test.act(Action::About).held(Key::Control, "f").typed("name").background();
    screen.check("find", &DATA);
    screen.test.held(Key::Control, "h").typed("more").background();
    screen.check("replace", &DATA);
    screen.test.act(Action::ReplaceAll).background();
    screen.check("replaced", &DATA);
    screen.test.key(Key::Escape).held_two(Key::Control, Key::Shift, "F").typed("name").background();
    screen.check("project-search", &DATA);
    screen.test.key(Key::Escape).held(Key::Control, "k").held(Key::Control, "x");
    screen.check("not-a-shortcut", &[&DATA[..], &["K", "X"]].concat());
    screen.test.held(Key::Control, "k");
    screen.check("next-keys", &DATA);
    screen.test.key(Key::Escape).act(Action::Report);
    screen.check("report", &DATA);
    screen.done();
}

#[test]
fn every_list_fits_and_has_keys() {
    let mut screen = Screen::new(&FILES, "editor.font_szie = 3\neditor.tab_size = 99\n");
    screen.check("problem-status", &[&DATA[..], &["settings.toml", "editor.tab_size"]].concat());
    // Every command, a page at a time.
    screen.test.held_two(Key::Control, Key::Shift, "P");
    for page in 0..crate::commands::offered().count().div_ceil(10) {
        screen.check(&format!("palette-{page}"), &DATA);
        screen.test.key(Key::PageDown);
    }
    let data =
        [&DATA[..], &["settings.toml", "editor.tab_size", "editor.font_size", "editor.font_szie"]].concat();
    let themes = ["dark", "light", "high-contrast"];
    for (name, action, data) in [
        ("presets", Action::Presets, &DATA[..]),
        ("themes", Action::Themes, &[&DATA[..], &themes].concat()),
        ("config", Action::ConfigFiles, &DATA[..]),
        ("problems", Action::Problems, &data),
        ("files", Action::Files, &DATA[..]),
        ("line", Action::GoToLine, &DATA[..]),
    ] {
        screen.test.key(Key::Escape).act(action).background();
        screen.check(name, data);
    }
    screen.done();
}

#[test]
fn every_question_fits_and_has_keys() {
    let trusted = [("main.rs", ""), (".vynx/settings.toml", "terminal.shell = \"x\"\n")];
    let mut screen = Screen::new(&trusted, "");
    screen.check("trust", &DATA);
    screen.test.key(Key::Escape).act(Action::OpenFile);
    screen.check("open", &DATA);
    screen.test.key(Key::Escape);
    let path = screen.test.dir.path().join("project/main.rs");
    screen.test.app.borrow_mut().open(path.clone());
    screen.test.background().typed("x");
    screen.test.act(Action::SaveAs);
    screen.check("save-as", &DATA);
    screen.test.key(Key::Escape);
    std::fs::write(&path, "changed elsewhere").unwrap();
    screen.test.held(Key::Control, "s").background();
    screen.check("conflict", &DATA);
    screen.test.key(Key::Escape).held(Key::Control, "w");
    screen.check("close-again", &DATA);
    screen.done();
}

#[test]
fn a_language_chosen_while_running_changes_every_text() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("config/languages/qps.toml"), &pack());
    let mut test = Test::project_in(dir, &FILES, "");
    assert_eq!(test.status(), "Ready");
    write(&test.config("settings.toml"), "appearance.display_language = \"qps\"\n");
    test.away(1500);
    assert_eq!(test.status(), fake("Ready"));
    assert_eq!(test.ui.get_window_title(), format!("{} - {}", fake("Untitled"), crate::NAME));
    write(&test.config("settings.toml"), "");
    test.away(1500);
    assert_eq!(test.status(), "Ready");
    write(&test.config("settings.toml"), "appearance.display_language = \"nowhere\"\n");
    test.away(1500);
    assert!(test.status().contains("no language pack called nowhere"), "{}", test.status());
}
