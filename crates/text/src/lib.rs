//! Text storage for open files: editing, undo, saving and crash recovery.
//!
//! - [`Text`] is an immutable value. Cloning it is instant, so a save, search or
//!   highlight can work on another thread while typing continues.
//! - [`Buffer`] adds numbered edits and undo.
//! - [`Document`] ties a buffer to a file, and to a journal kept by [`Recovery`].
//!
//! Bytes that are not valid UTF-8 are kept exactly as they are and only shown as
//! replacement characters, so opening and saving never alters text the user did
//! not touch.

mod buffer;
mod document;
mod journal;
mod source;
mod text;

pub use buffer::{Applied, Buffer, Change, Edit, EditKind, map_position};
pub use document::{Document, Restored, SaveJob, SaveOptions, SaveOutcome};
pub use journal::{Pending, Recovery};
pub use text::Text;

use std::{fmt, io};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// A position is past the end, inside a character, or edits overlap.
    BadRange,
    /// The path is a folder, device or pipe.
    NotAFile,
    /// The file is UTF-16, which cannot be edited yet.
    UnsupportedEncoding,
    /// Another program changed the file since it was opened or last saved.
    ChangedOnDisk,
    /// The save target already exists.
    AlreadyExists,
    /// A large open file was overwritten in place, so unread parts are gone.
    SourceChanged,
    /// A save was started and [`Document::finish_save`] has not been called yet.
    SaveInProgress,
    /// The document has no file yet, so a path is needed.
    NoPath,
    /// The file that a large file's journal was based on is gone or different.
    RecoveryBaseChanged,
    /// The journal cannot be read.
    BadJournal,
}

impl fmt::Display for Error {
    // English is for logs only; the interface translates by variant (D-042).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Error::Io(e) => return e.fmt(f),
            Error::BadRange => "position is not valid in this text",
            Error::NotAFile => "not a regular file",
            Error::UnsupportedEncoding => "UTF-16 files are not supported yet",
            Error::ChangedOnDisk => "the file was changed by another program",
            Error::AlreadyExists => "the file already exists",
            Error::SourceChanged => "the open file was overwritten by another program",
            Error::SaveInProgress => "a save is already in progress",
            Error::NoPath => "the document has no path",
            Error::RecoveryBaseChanged => "the original file for this recovery has changed",
            Error::BadJournal => "the recovery journal is damaged",
        };
        f.write_str(text)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}
