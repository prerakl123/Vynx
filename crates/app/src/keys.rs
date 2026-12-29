//! From what the keyboard sends to the chords of the keymap, and to typed text.
//!
//! The window tells which text a key gives, with Shift already applied, and the hook in
//! `app.rs` adds where the key is. A shortcut is looked up by the text first, because
//! that is what is printed on the key. Where the text cannot be a shortcut, as on a
//! Cyrillic or Greek keyboard, the place of the key decides, read as on a US keyboard.

use editor_settings::{Binding, Chord, Key, Keymap, Platform};
use editor_terminal as terminal;
use slint::{
    language::KeyboardModifiers,
    platform::Key as Sent,
    winit_030::winit::keyboard::{KeyCode, PhysicalKey},
};

/// Shifted symbols of a US keyboard, and below each the key it is on.
const SHIFTED: (&str, &str) = ("|+_?~{}:\"<>!@#$%^&*()", "\\=-/`[];',.1234567890");

/// What is printed on a key of a US keyboard.
pub fn us_key(key: PhysicalKey) -> Option<char> {
    use KeyCode::*;
    #[rustfmt::skip]
    const KEYS: [(KeyCode, char); 47] = [
        (KeyA, 'a'), (KeyB, 'b'), (KeyC, 'c'), (KeyD, 'd'), (KeyE, 'e'), (KeyF, 'f'), (KeyG, 'g'),
        (KeyH, 'h'), (KeyI, 'i'), (KeyJ, 'j'), (KeyK, 'k'), (KeyL, 'l'), (KeyM, 'm'), (KeyN, 'n'),
        (KeyO, 'o'), (KeyP, 'p'), (KeyQ, 'q'), (KeyR, 'r'), (KeyS, 's'), (KeyT, 't'), (KeyU, 'u'),
        (KeyV, 'v'), (KeyW, 'w'), (KeyX, 'x'), (KeyY, 'y'), (KeyZ, 'z'),
        (Digit0, '0'), (Digit1, '1'), (Digit2, '2'), (Digit3, '3'), (Digit4, '4'), (Digit5, '5'),
        (Digit6, '6'), (Digit7, '7'), (Digit8, '8'), (Digit9, '9'),
        (Minus, '-'), (Equal, '='), (BracketLeft, '['), (BracketRight, ']'), (Backslash, '\\'),
        (Semicolon, ';'), (Quote, '\''), (Backquote, '`'), (Comma, ','), (Period, '.'), (Slash, '/'),
    ];
    let PhysicalKey::Code(code) = key else { return None };
    KEYS.iter().find(|k| k.0 == code).map(|k| k.1)
}

fn single(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

/// Special keys arrive as control characters or in a private range.
fn special(c: char) -> bool {
    c.is_control() || ('\u{F700}'..='\u{F7FF}').contains(&c)
}

fn named(c: char) -> Option<Key> {
    const KEYS: [(Sent, &str); 15] = [
        (Sent::Return, "enter"),
        (Sent::Escape, "escape"),
        (Sent::Tab, "tab"),
        (Sent::Backtab, "tab"),
        (Sent::Backspace, "backspace"),
        (Sent::Delete, "delete"),
        (Sent::Insert, "insert"),
        (Sent::Home, "home"),
        (Sent::End, "end"),
        (Sent::PageUp, "pageup"),
        (Sent::PageDown, "pagedown"),
        (Sent::UpArrow, "up"),
        (Sent::DownArrow, "down"),
        (Sent::LeftArrow, "left"),
        (Sent::RightArrow, "right"),
    ];
    let function = (c as u32).wrapping_sub(char::from(Sent::F1) as u32);
    if function < 24 {
        return Some(Key::F(function as u8 + 1));
    }
    KEYS.iter().find(|(k, _)| char::from(*k) == c).and_then(|(_, name)| Key::from_name(name))
}

/// Windows reports AltGr as Control and Alt together. A symbol typed that way is text;
/// letters and digits are the same with and without it, so those can be shortcuts.
fn alt_gr(c: char, m: &KeyboardModifiers) -> bool {
    m.control && m.alt && !c.is_ascii_alphanumeric()
}

/// The shortcuts a key press can stand for, best first. `place` is from [`us_key`].
pub fn chords(text: &str, m: &KeyboardModifiers, place: Option<char>) -> Vec<Chord> {
    let Some(c) = single(text) else { return Vec::new() };
    // The window swaps these two on a Mac.
    let mac = Platform::current() == Platform::Mac;
    let (control, meta) = if mac { (m.meta, m.control) } else { (m.control, m.meta) };
    let bit = |held: bool, bit: u8| if held { bit } else { 0 };
    let others = bit(control, Chord::CTRL) | bit(m.alt, Chord::ALT) | bit(meta, Chord::META);
    let shift = bit(m.shift || c == char::from(Sent::Backtab), Chord::SHIFT);
    if special(c) {
        return named(c).map(|key| Chord::new(others | shift, key)).into_iter().collect();
    }
    if cfg!(windows) && alt_gr(c, m) {
        return Vec::new();
    }
    let name = |c: char| Key::from_name(c.encode_utf8(&mut [0; 4]));
    let mut out = Vec::with_capacity(3);
    out.extend(name(c).map(|key| Chord::new(others | shift, key)));
    if m.shift && !c.is_alphanumeric() && c != ' ' {
        // `mod+/` is Shift and 7 on a German keyboard, and `mod+shift+\` gives `|` on a
        // US one.
        out.extend(name(c).map(|key| Chord::new(others, key)));
        let at = SHIFTED.0.find(c).and_then(|n| SHIFTED.1[n..].chars().next());
        out.extend(at.and_then(name).map(|key| Chord::new(others | shift, key)));
    }
    if others != 0 && !c.is_ascii() {
        out.extend(place.and_then(name).map(|key| Chord::new(others | shift, key)));
    }
    out
}

/// Text to insert for a key press without a shortcut, or `None` for keys that do not
/// write anything.
pub fn typed<'a>(text: &'a str, m: &KeyboardModifiers) -> Option<&'a str> {
    let first = text.chars().next()?;
    if (m.control && !alt_gr(first, m)) || m.meta {
        return None;
    }
    (!text.contains(special)).then_some(text)
}

/// A key press for a program in the terminal.
#[derive(Clone, PartialEq, Debug)]
pub enum Press {
    Key(terminal::Key, terminal::Mods),
    /// More than one character at once, as some keyboards and input methods send it.
    Text(String),
}

/// What the terminal gets for a key press, or `None` for keys that mean nothing there.
/// `place` is from [`us_key`].
pub fn to_terminal(text: &str, m: &KeyboardModifiers, place: Option<char>) -> Option<Press> {
    use terminal::Key as To;
    let mac = Platform::current() == Platform::Mac;
    let (control, meta) = if mac { (m.meta, m.control) } else { (m.control, m.meta) };
    // Those belong to the system or to the window.
    if meta {
        return None;
    }
    let mut mods = terminal::Mods { shift: m.shift, alt: m.alt, ctrl: control };
    let Some(c) = single(text) else {
        return (!text.is_empty() && !text.contains(special)).then(|| Press::Text(text.into()));
    };
    if special(c) {
        const KEYS: [(Sent, To); 15] = [
            (Sent::Return, To::Enter),
            (Sent::Escape, To::Escape),
            (Sent::Tab, To::Tab),
            (Sent::Backtab, To::Tab),
            (Sent::Backspace, To::Backspace),
            (Sent::Delete, To::Delete),
            (Sent::Insert, To::Insert),
            (Sent::Home, To::Home),
            (Sent::End, To::End),
            (Sent::PageUp, To::PageUp),
            (Sent::PageDown, To::PageDown),
            (Sent::UpArrow, To::Up),
            (Sent::DownArrow, To::Down),
            (Sent::LeftArrow, To::Left),
            (Sent::RightArrow, To::Right),
        ];
        mods.shift |= c == char::from(Sent::Backtab);
        let function = (c as u32).wrapping_sub(char::from(Sent::F1) as u32);
        let key = match function {
            0..20 => Some(To::F(function as u8 + 1)),
            _ => KEYS.iter().find(|(k, _)| char::from(*k) == c).map(|k| k.1),
        };
        return key.map(|key| Press::Key(key, mods));
    }
    // AltGr on Windows and Option on a Mac choose the character and are not sent.
    if cfg!(windows) && alt_gr(c, m) {
        (mods.ctrl, mods.alt) = (false, false);
    }
    mods.alt &= !mac;
    // Ctrl and C on a Russian keyboard still interrupt.
    let c = if (mods.ctrl || mods.alt) && !c.is_ascii() { place.unwrap_or(c) } else { c };
    Some(Press::Key(To::Char(c), mods))
}

/// Whether the key only changes others, such as Shift.
pub fn is_modifier(text: &str) -> bool {
    single(text).is_some_and(|c| special(c) && named(c).is_none())
}

/// A condition on this system rather than on the window.
pub fn system(name: &str) -> Option<bool> {
    let platform = match name {
        "linux" => Platform::Linux,
        "windows" => Platform::Windows,
        "mac" => Platform::Mac,
        _ => return None,
    };
    Some(platform == Platform::current())
}

/// The shortcut to show for a command, or an empty text.
pub fn shown(map: &Keymap, command: &str) -> String {
    // One that works in the editor is more useful than one that needs an open panel.
    let places = ["editor", "find", "replace", "list", "results", "question", "terminal"];
    let found = places.iter().find_map(|place| {
        let is = |n: &str| system(n).unwrap_or(n == *place || (n == "search" && *place != "editor"));
        let works = |b: &&Binding| b.command == command && b.when.holds(is);
        map.bindings().iter().rev().find(works)
    });
    found.map(|b| b.display(map.platform())).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_settings::{KeymapSources, Lookup};

    const MAC: bool = cfg!(target_os = "macos");

    /// `c` is Control, or Command on a Mac; `a` Alt, `s` Shift, `m` the other one.
    fn held(names: &str) -> KeyboardModifiers {
        let mut m = KeyboardModifiers::default();
        (m.control, m.alt) = (names.contains('c'), names.contains('a'));
        (m.shift, m.meta) = (names.contains('s'), names.contains('m'));
        m
    }

    fn command(text: &str, m: &str, place: Option<char>) -> Option<String> {
        let map = Keymap::load(Platform::current(), &KeymapSources::default());
        let is = |name: &str| system(name).unwrap_or(name == "editor");
        chords(text, &held(m), place).into_iter().find_map(|c| match map.lookup(&[c], is) {
            Lookup::Command(b) => Some(b.command.clone()),
            _ => None,
        })
    }

    #[test]
    fn earlier_shortcuts_still_work() {
        let word = if MAC { "a" } else { "c" };
        let real_control = if MAC { "m" } else { "c" };
        let special = [
            (Sent::Return, "", "edit.new_line"),
            (Sent::Return, "s", "edit.new_line"),
            (Sent::Tab, "", "edit.indent"),
            (Sent::Tab, "s", "edit.outdent"),
            (Sent::Backtab, "s", "edit.outdent"),
            (Sent::Backtab, "", "edit.outdent"),
            (Sent::Escape, "", "select.single"),
            (Sent::Backspace, "", "edit.backspace"),
            (Sent::Backspace, "s", "edit.backspace"),
            (Sent::Backspace, word, "edit.delete_word_left"),
            (Sent::Delete, "", "edit.delete"),
            (Sent::Delete, word, "edit.delete_word_right"),
            (Sent::Delete, "s", "edit.cut"),
            (Sent::Insert, "s", "edit.paste"),
            (Sent::Insert, real_control, "edit.copy"),
            (Sent::Tab, real_control, "tab.next"),
            (Sent::Backtab, real_control, "tab.previous"),
            (Sent::F1, "", "help.about"),
            (Sent::F6, "", "view.next_pane"),
            (Sent::F6, "s", "view.previous_pane"),
            (Sent::UpArrow, "ca", "cursor.add_above"),
            (Sent::UpArrow, "sa", "cursor.add_above"),
            (Sent::DownArrow, "ca", "cursor.add_below"),
            (Sent::DownArrow, "sa", "cursor.add_below"),
            (Sent::LeftArrow, "", "cursor.left"),
            (Sent::RightArrow, "s", "select.right"),
            (Sent::RightArrow, word, "cursor.word_right"),
            (Sent::Home, "", "cursor.line_start"),
            (Sent::End, "c", "cursor.end"),
            (Sent::Home, "cs", "select.start"),
            (Sent::PageDown, "s", "select.page_down"),
        ];
        for (key, m, expected) in special {
            let text = char::from(key).to_string();
            assert_eq!(command(&text, m, None).as_deref(), Some(expected), "{expected} {m}");
        }
        for (text, m, expected) in [
            ("c", "c", "edit.copy"),
            ("x", "c", "edit.cut"),
            ("v", "c", "edit.paste"),
            ("z", "c", "edit.undo"),
            ("y", "c", "edit.redo"),
            ("Z", "cs", "edit.redo"),
            ("a", "c", "select.all"),
            ("l", "c", "select.line"),
            ("d", "c", "select.next_match"),
            ("n", "c", "file.new"),
            ("o", "c", "file.open"),
            ("s", "c", "file.save"),
            ("S", "cs", "file.save_as"),
            ("w", "c", "tab.close"),
            ("W", "cs", "view.close_pane"),
            ("\\", "c", "view.split"),
            ("|", "cs", "view.split_down"),
            ("\\", "cs", "view.split_down"),
            ("M", "cs", "view.toggle_motion"),
        ] {
            assert_eq!(command(text, m, None).as_deref(), Some(expected), "{text} {m}");
        }
        assert_eq!(command("s", "", None), None);
        assert_eq!(command("é", "", Some('2')), None);
    }

    #[test]
    fn other_keyboards() {
        // Russian: the key in the place of C.
        assert_eq!(command("с", "c", Some('c')).as_deref(), Some("edit.copy"));
        assert_eq!(command("Ы", "cs", Some('s')).as_deref(), Some("file.save_as"));
        // French: the key in the place of 0 gives `à` without Shift.
        assert_eq!(command("à", "c", Some('0')).as_deref(), Some("view.zoom_reset"));
        // Dvorak: the printed letter decides, not the place.
        assert_eq!(command("c", "c", Some('i')).as_deref(), Some("edit.copy"));
        // German: `/` is on Shift and 7.
        assert_eq!(command("/", "cs", Some('7')).as_deref(), Some("edit.toggle_comment"));
        // Typing itself never looks at places.
        assert!(chords("с", &held(""), Some('c')).iter().all(|c| c.key == Key::Char('с')));
        assert_eq!(us_key(PhysicalKey::Code(KeyCode::KeyZ)), Some('z'));
        assert_eq!(us_key(PhysicalKey::Code(KeyCode::F1)), None);
        assert_eq!(SHIFTED.0.len(), SHIFTED.1.len());
    }

    #[test]
    fn only_real_text_is_typed() {
        let key = |k: Sent| char::from(k).to_string();
        assert_eq!(typed("é", &held("")), Some("é"));
        assert_eq!(typed(" ", &held("")), Some(" "));
        assert_eq!(typed(&key(Sent::Shift), &held("")), None);
        assert_eq!(typed(&key(Sent::F5), &held("")), None);
        assert_eq!(typed("q", &held("c")), None);
        assert_eq!(typed("q", &held("ca")), None);
        assert_eq!(typed("@", &held("ca")), Some("@"), "AltGr on Windows");
        assert_eq!(typed("ą", &held("ca")), Some("ą"), "AltGr on Windows");
        assert_eq!(typed("∂", &held("a")), Some("∂"), "Option on a Mac");
        assert!(is_modifier(&key(Sent::Control)) && !is_modifier("a") && !is_modifier("\n"));
    }

    #[test]
    fn keys_reach_the_terminal() {
        use terminal::{Key as To, Mods};
        let real_control = if MAC { "m" } else { "c" };
        let key = |k: Sent, m: &str| to_terminal(&char::from(k).to_string(), &held(m), None);
        let press = |key, mods| Some(Press::Key(key, mods));
        assert_eq!(key(Sent::Return, ""), press(To::Enter, Mods::NONE));
        assert_eq!(key(Sent::Backtab, ""), press(To::Tab, Mods::SHIFT));
        assert_eq!(key(Sent::F5, real_control), press(To::F(5), Mods::CTRL));
        assert_eq!(key(Sent::Control, "c"), None);
        assert_eq!(key(Sent::Shift, "s"), None);
        let to = |text, m: &str, place| to_terminal(text, &held(m), place);
        assert_eq!(to("é", "", Some('2')), press(To::Char('é'), Mods::NONE));
        assert_eq!(to("c", real_control, None), press(To::Char('c'), Mods::CTRL));
        assert_eq!(to("с", real_control, Some('c')), press(To::Char('c'), Mods::CTRL), "Russian");
        assert_eq!(to("ab", "", None), Some(Press::Text("ab".into())));
        assert_eq!(to("q", if MAC { "c" } else { "m" }, None), None, "left to the system");
        if !MAC {
            assert_eq!(to("x", "a", None), press(To::Char('x'), Mods::ALT));
        }
    }

    #[test]
    fn shortcuts_are_shown_as_they_work_here() {
        let map = Keymap::load(Platform::current(), &KeymapSources::default());
        if !MAC {
            assert_eq!(shown(&map, "cursor.word_left"), "Ctrl+Left");
            assert_eq!(shown(&map, "search.replace_one"), "Enter");
            assert_eq!(shown(&map, "theme.choose"), "Ctrl+K Ctrl+T");
        }
        assert_eq!(shown(&map, "project.trust"), "");
    }
}
