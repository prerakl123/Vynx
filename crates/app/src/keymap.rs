//! The standard shortcuts. A keymap component will replace this table.

use editor_view::{Axis, Command, Motion};
use slint::{language::KeyboardModifiers, platform::Key};

#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Edit(Command),
    Copy,
    Cut,
    Paste,
    NewFile,
    OpenFile,
    Save,
    SaveAs,
    CloseFile,
    /// Shows another open file; the number is how many tabs to move.
    NextFile(isize),
    Split(Axis),
    ClosePane,
    NextPane(isize),
    ToggleMotion,
    About,
}

/// Control, or Command on a Mac.
const MAIN: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
/// The key for moving by words.
const WORD: u8 = if cfg!(target_os = "macos") { ALT } else { MAIN };

/// What a key press does, or `None` if it has no shortcut.
pub fn action(text: &str, modifiers: &KeyboardModifiers) -> Option<Action> {
    let mut chars = text.chars();
    let key = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let shift = modifiers.shift;
    let held = modifiers.control as u8 * MAIN + modifiers.alt as u8 * ALT + shift as u8 * SHIFT;
    if let Some(motion) = motion(key, held & !SHIFT) {
        return Some(Action::Edit(if shift { Command::Extend(motion) } else { Command::Move(motion) }));
    }
    let special = |k: Key| char::from(k) == key;
    let edit = |c: Command| Some(Action::Edit(c));
    if special(Key::Backtab) {
        return match held & !SHIFT {
            0 => edit(Command::Outdent),
            MAIN => Some(Action::NextFile(-1)),
            _ => None,
        };
    }
    if special(Key::Backspace) {
        return match held & !SHIFT {
            0 => edit(Command::Backspace),
            WORD => edit(Command::DeleteWordLeft),
            _ => None,
        };
    }
    const BOTH: u8 = MAIN + ALT;
    const MAIN_SHIFT: u8 = MAIN + SHIFT;
    const ALT_SHIFT: u8 = ALT + SHIFT;
    if special(Key::Delete) {
        return match held {
            0 => edit(Command::Delete),
            WORD => edit(Command::DeleteWordRight),
            SHIFT => Some(Action::Cut),
            _ => None,
        };
    }
    if special(Key::UpArrow) && matches!(held, BOTH | ALT_SHIFT) {
        return edit(Command::AddCursorAbove);
    }
    if special(Key::DownArrow) && matches!(held, BOTH | ALT_SHIFT) {
        return edit(Command::AddCursorBelow);
    }
    if special(Key::F6) {
        return Some(Action::NextPane(if shift { -1 } else { 1 }));
    }
    Some(match (held, key.to_ascii_lowercase()) {
        (0 | SHIFT, '\n') => Action::Edit(Command::NewLine),
        (0, '\t') => Action::Edit(Command::Tab),
        (SHIFT, '\t') => Action::Edit(Command::Outdent),
        (0, _) if special(Key::Escape) => Action::Edit(Command::SingleCursor),
        (0, _) if special(Key::F1) => Action::About,
        (MAIN, _) if special(Key::Insert) => Action::Copy,
        (SHIFT, _) if special(Key::Insert) => Action::Paste,
        (MAIN, 'c') => Action::Copy,
        (MAIN, 'x') => Action::Cut,
        (MAIN, 'v') => Action::Paste,
        (MAIN, 'z') => Action::Edit(Command::Undo),
        (MAIN, 'y') | (MAIN_SHIFT, 'z') => Action::Edit(Command::Redo),
        (MAIN, 'a') => Action::Edit(Command::SelectAll),
        (MAIN, 'l') => Action::Edit(Command::SelectLine),
        (MAIN, 'd') => Action::Edit(Command::AddNextMatch),
        (MAIN, 'n') => Action::NewFile,
        (MAIN, 'o') => Action::OpenFile,
        (MAIN, 's') => Action::Save,
        (MAIN_SHIFT, 's') => Action::SaveAs,
        (MAIN, 'w') => Action::CloseFile,
        (MAIN_SHIFT, 'w') => Action::ClosePane,
        (MAIN, '\t') => Action::NextFile(1),
        (MAIN_SHIFT, '\t') => Action::NextFile(-1),
        (MAIN, '\\') => Action::Split(Axis::Right),
        // Shift turns the key into `|` on many keyboards.
        (MAIN_SHIFT, '\\' | '|') => Action::Split(Axis::Down),
        (MAIN_SHIFT, 'm') => Action::ToggleMotion,
        _ => return None,
    })
}

/// `held` without Shift, which only extends the selection.
fn motion(key: char, held: u8) -> Option<Motion> {
    let is = |k: Key| char::from(k) == key;
    let mac = cfg!(target_os = "macos");
    Some(match held {
        0 if is(Key::LeftArrow) => Motion::Left,
        0 if is(Key::RightArrow) => Motion::Right,
        0 if is(Key::UpArrow) => Motion::Up,
        0 if is(Key::DownArrow) => Motion::Down,
        0 if is(Key::Home) => Motion::LineStart,
        0 if is(Key::End) => Motion::LineEnd,
        0 if is(Key::PageUp) => Motion::PageUp,
        0 if is(Key::PageDown) => Motion::PageDown,
        WORD if is(Key::LeftArrow) => Motion::WordLeft,
        WORD if is(Key::RightArrow) => Motion::WordRight,
        MAIN if is(Key::Home) => Motion::DocumentStart,
        MAIN if is(Key::End) => Motion::DocumentEnd,
        MAIN if mac && is(Key::LeftArrow) => Motion::LineStart,
        MAIN if mac && is(Key::RightArrow) => Motion::LineEnd,
        MAIN if mac && is(Key::UpArrow) => Motion::DocumentStart,
        MAIN if mac && is(Key::DownArrow) => Motion::DocumentEnd,
        _ => return None,
    })
}

/// Text to insert for a key press without a shortcut, or `None` for keys that do not
/// write anything.
pub fn typed<'a>(text: &'a str, modifiers: &KeyboardModifiers) -> Option<&'a str> {
    // Windows reports AltGr as Control and Alt together.
    if (modifiers.control && !modifiers.alt) || modifiers.meta {
        return None;
    }
    // Slint sends special keys as control characters and in this private range.
    let special = |c: char| c.is_control() || ('\u{F700}'..='\u{F7FF}').contains(&c);
    (!text.is_empty() && !text.contains(special)).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(control: bool, alt: bool, shift: bool) -> KeyboardModifiers {
        let mut m = KeyboardModifiers::default();
        (m.control, m.alt, m.shift) = (control, alt, shift);
        m
    }

    fn key(k: Key) -> String {
        char::from(k).to_string()
    }

    #[test]
    fn shortcuts() {
        let plain = held(false, false, false);
        let control = held(true, false, false);
        let shift = held(false, false, true);
        assert_eq!(action("s", &control), Some(Action::Save));
        assert_eq!(action("S", &held(true, false, true)), Some(Action::SaveAs));
        assert_eq!(action("s", &plain), None);
        assert_eq!(action(&key(Key::Return), &plain), Some(Action::Edit(Command::NewLine)));
        assert_eq!(action(&key(Key::Home), &shift), Some(Action::Edit(Command::Extend(Motion::LineStart))));
        assert_eq!(action(&key(Key::Backtab), &shift), Some(Action::Edit(Command::Outdent)));
        let both = held(true, true, false);
        assert_eq!(action(&key(Key::UpArrow), &both), Some(Action::Edit(Command::AddCursorAbove)));
        assert_eq!(action("é", &plain), None);
    }

    #[test]
    fn only_real_text_is_typed() {
        let plain = held(false, false, false);
        assert_eq!(typed("é", &plain), Some("é"));
        assert_eq!(typed(" ", &plain), Some(" "));
        assert_eq!(typed(&key(Key::Shift), &plain), None);
        assert_eq!(typed(&key(Key::F5), &plain), None);
        assert_eq!(typed("q", &held(true, false, false)), None);
        assert_eq!(typed("@", &held(true, true, false)), Some("@"), "AltGr");
    }
}
