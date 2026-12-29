//! Terminals without a user interface: a program in a pseudo-terminal
//! ([`Terminal`]), what it has printed ([`Screen`] and [`Snapshot`]), and the
//! bytes to send back for keys, the mouse and pasting.
//!
//! Everything a program prints is untrusted. It can never read the clipboard,
//! writing to it is only a request ([`Event::Clipboard`]), and hyperlinks are
//! reported but never opened.

mod filter;
mod input;
mod pace;
mod pty;
mod screen;
mod snapshot;
mod terminal;

pub use input::{Key, Mods, MouseButton, MouseEvent, MouseKind, MouseMode};
pub use pty::{CommandLine, default_shell};
pub use screen::{Config, Event, Modes, Screen, Scroll, SelectionKind, Side};
pub use snapshot::{Attrs, Cell, Color, Cursor, CursorShape, Extra, Snapshot};
pub use terminal::{Closing, Exit, Options, Terminal};

/// Size in character cells. Cell size in pixels is only passed on to programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub rows: u16,
    pub cols: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Size {
    pub fn new(rows: u16, cols: u16) -> Self {
        Self { rows, cols, cell_width: 0, cell_height: 0 }
    }

    /// Keeps sizes within what the grid can hold; a hidden panel may ask for zero.
    fn clamped(self) -> Self {
        Self { rows: self.rows.clamp(1, 1000), cols: self.cols.clamp(2, 1000), ..self }
    }
}

impl Default for Size {
    fn default() -> Self {
        Self::new(24, 80)
    }
}

#[derive(Debug)]
pub enum Error {
    /// The pseudo-terminal could not be created or changed.
    Pty(std::io::Error),
    /// The program could not be started.
    Spawn(std::io::Error),
    /// The working folder does not exist or is not a folder.
    WorkingFolder(std::path::PathBuf),
    /// The program is not reading and too much input is already waiting.
    InputFull,
}

pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Pty(e) | Error::Spawn(e) => Some(e),
            _ => None,
        }
    }
}
