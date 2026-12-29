//! Keys, mouse, paste and focus as the bytes programs expect (xterm's).

use crate::{Modes, Screen};

/// A key, independent of any user interface toolkit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A typed character, with Shift already applied.
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// F1 to F20.
    F(u8),
    /// A key on the number pad: `0`-`9`, `.`, `+`, `-`, `*`, `/`, `=` or `\r`.
    Keypad(char),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl Mods {
    pub const NONE: Self = Self { shift: false, alt: false, ctrl: false };
    pub const SHIFT: Self = Self { shift: true, ..Self::NONE };
    pub const ALT: Self = Self { alt: true, ..Self::NONE };
    pub const CTRL: Self = Self { ctrl: true, ..Self::NONE };

    fn bits(self) -> u8 {
        self.shift as u8 | (self.alt as u8) << 1 | (self.ctrl as u8) << 2
    }
}

/// Which mouse actions the program wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseMode {
    #[default]
    Off,
    Click,
    /// Clicks and movement with a button held.
    Drag,
    /// Clicks and all movement.
    Motion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    /// Movement with nothing held.
    None,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Press,
    Release,
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    pub kind: MouseKind,
    pub button: MouseButton,
    /// Position on the visible screen, from zero.
    pub row: usize,
    pub col: usize,
    pub mods: Mods,
}

pub(crate) fn key(key: Key, mods: Mods, modes: Modes) -> Vec<u8> {
    let m = mods.bits();
    // Alt is sent as an Escape before the key.
    let plain = |bytes: &[u8]| {
        let mut out = if mods.alt { vec![0x1b] } else { Vec::new() };
        out.extend_from_slice(bytes);
        out
    };
    // `CSI 1;m X`, or the short form without modifiers.
    let letter = |x: char, ss3: bool| match m {
        0 => format!("\x1b{}{x}", if ss3 { 'O' } else { '[' }).into_bytes(),
        _ => format!("\x1b[1;{}{x}", m + 1).into_bytes(),
    };
    let tilde = |n: u8| match m {
        0 => format!("\x1b[{n}~").into_bytes(),
        _ => format!("\x1b[{n};{}~", m + 1).into_bytes(),
    };
    let cursor = |x| letter(x, modes.application_cursor);
    match key {
        Key::Char(c) => {
            let control = match c {
                _ if !mods.ctrl => None,
                'a'..='z' | 'A'..='Z' => Some(c.to_ascii_lowercase() as u8 - b'a' + 1),
                ' ' | '@' | '2' => Some(0),
                '[' | '3' => Some(0x1b),
                '\\' | '4' => Some(0x1c),
                ']' | '5' => Some(0x1d),
                '^' | '6' => Some(0x1e),
                '_' | '/' | '7' => Some(0x1f),
                '?' | '8' => Some(0x7f),
                _ => None,
            };
            match control {
                Some(byte) => plain(&[byte]),
                None => plain(c.encode_utf8(&mut [0; 4]).as_bytes()),
            }
        }
        Key::Enter => plain(b"\r"),
        Key::Tab if mods.shift => plain(b"\x1b[Z"),
        Key::Tab => plain(b"\t"),
        Key::Backspace if mods.ctrl => plain(b"\x08"),
        Key::Backspace => plain(b"\x7f"),
        Key::Escape => plain(b"\x1b"),
        Key::Up => cursor('A'),
        Key::Down => cursor('B'),
        Key::Right => cursor('C'),
        Key::Left => cursor('D'),
        Key::Home => cursor('H'),
        Key::End => cursor('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F(n @ 1..=4) => letter(['P', 'Q', 'R', 'S'][n as usize - 1], true),
        Key::F(n @ 5..=20) => {
            tilde([15, 17, 18, 19, 20, 21, 23, 24, 25, 26, 28, 29, 31, 32, 33, 34][n as usize - 5])
        }
        Key::F(_) => Vec::new(),
        Key::Keypad(c) => {
            let code = match c {
                '0'..='9' => Some((b'p' + (c as u8 - b'0')) as char),
                '.' => Some('n'),
                '+' => Some('k'),
                '-' => Some('m'),
                '*' => Some('j'),
                '/' => Some('o'),
                '=' => Some('X'),
                '\r' => Some('M'),
                _ => None,
            };
            match code.filter(|_| modes.application_keypad) {
                Some(code) => plain(format!("\x1bO{code}").as_bytes()),
                None => plain(c.encode_utf8(&mut [0; 4]).as_bytes()),
            }
        }
    }
}

/// Empty when the program does not want this event; the caller may then select
/// text or scroll instead.
pub(crate) fn mouse(event: MouseEvent, modes: Modes) -> Vec<u8> {
    let MouseEvent { kind, button, row, col, mods } = event;
    let wheel = matches!(
        button,
        MouseButton::WheelUp | MouseButton::WheelDown | MouseButton::WheelLeft | MouseButton::WheelRight
    );
    if modes.mouse == MouseMode::Off {
        let arrow = match button {
            MouseButton::WheelUp => Key::Up,
            MouseButton::WheelDown => Key::Down,
            _ => return Vec::new(),
        };
        let wanted = modes.alternate_screen && modes.alternate_scroll && !mods.shift;
        return if wanted { key(arrow, Mods::NONE, modes) } else { Vec::new() };
    }
    let wanted = match kind {
        MouseKind::Press => true,
        MouseKind::Release => !wheel,
        MouseKind::Move => {
            modes.mouse == MouseMode::Motion || modes.mouse == MouseMode::Drag && button != MouseButton::None
        }
    };
    if !wanted {
        return Vec::new();
    }
    let mut code: u32 = match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::None => 3,
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
        MouseButton::WheelLeft => 66,
        MouseButton::WheelRight => 67,
    };
    code += (mods.shift as u32) * 4 + (mods.alt as u32) * 8 + (mods.ctrl as u32) * 16;
    code += 32 * (kind == MouseKind::Move) as u32;
    if modes.mouse_sgr {
        let end = if kind == MouseKind::Release { 'm' } else { 'M' };
        return format!("\x1b[<{code};{};{}{end}", col + 1, row + 1).into_bytes();
    }
    // The older form cannot say which button was released, and has a size limit.
    if kind == MouseKind::Release {
        code |= 3;
    }
    let limit = if modes.mouse_utf8 { 2015 } else { 223 };
    if col >= limit || row >= limit {
        return Vec::new();
    }
    let mut out = b"\x1b[M".to_vec();
    for value in [code + 32, col as u32 + 33, row as u32 + 33] {
        match char::from_u32(value).filter(|_| modes.mouse_utf8) {
            Some(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            None => out.push(value as u8),
        }
    }
    out
}

/// Removes control characters, so pasted text can neither end bracketed paste
/// early nor act as keys such as Ctrl+C. Line ends become Enter.
pub(crate) fn paste(text: &str, modes: Modes) -> Vec<u8> {
    let mut clean = String::with_capacity(text.len() + 12);
    if modes.bracketed_paste {
        clean.push_str("\x1b[200~");
    }
    let mut previous = ' ';
    for c in text.chars() {
        match c {
            '\n' if previous == '\r' => {}
            '\n' => clean.push('\r'),
            '\r' | '\t' => clean.push(c),
            _ if c.is_control() => {}
            _ => clean.push(c),
        }
        previous = c;
    }
    if modes.bracketed_paste {
        clean.push_str("\x1b[201~");
    }
    clean.into_bytes()
}

impl Screen {
    /// The bytes to send for a key press.
    pub fn key_bytes(&self, pressed: Key, mods: Mods) -> Vec<u8> {
        key(pressed, mods, self.modes())
    }

    pub fn mouse_bytes(&self, event: MouseEvent) -> Vec<u8> {
        mouse(event, self.modes())
    }

    pub fn paste_bytes(&self, text: &str) -> Vec<u8> {
        paste(text, self.modes())
    }

    pub fn focus_bytes(&self, focused: bool) -> &'static [u8] {
        match self.modes().focus_events {
            true if focused => b"\x1b[I",
            true => b"\x1b[O",
            false => b"",
        }
    }
}
