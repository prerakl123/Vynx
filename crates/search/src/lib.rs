//! Search without any interface.
//!
//! - [`Finder`] ranks names and paths as the user types, helped by [`Frecency`].
//! - [`Pattern`] searches and replaces in an open [`Text`](editor_text::Text).
//! - [`list_files`] and [`search_files`] work through a project folder.
//!
//! Everything slow takes a [`Cancel`], so it can run on a worker thread and be
//! dropped as soon as the user types something else.

mod find;
mod frecency;
mod fuzzy;
mod project;

pub use find::{Count, Hit, Pattern, Query};
pub use frecency::Frecency;
pub use fuzzy::{Finder, Match};
pub use project::{
    Batch, FileMatches, LineMatch, Options, Problem, ProblemKind, Skip, Summary, list_files, search_files,
};

use std::{
    fmt, io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Shared between the thread that searches and the one that no longer wants it.
#[derive(Clone, Default, Debug)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Cancelled,
    Io(io::Error),
    Text(editor_text::Error),
    /// The search pattern is empty, malformed or too large. The detail names the fault.
    Pattern(String),
    /// A file name filter is malformed.
    Glob(String),
    /// A replacement would contain bytes that are not UTF-8.
    NotUtf8,
    /// More replacements than the caller's limit.
    TooMany,
}

impl fmt::Display for Error {
    // English is for logs only; the interface translates by variant (D-042).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Cancelled => f.write_str("cancelled"),
            Error::Io(e) => e.fmt(f),
            Error::Text(e) => e.fmt(f),
            Error::Pattern(detail) => write!(f, "invalid search pattern: {detail}"),
            Error::Glob(detail) => write!(f, "invalid file filter: {detail}"),
            Error::NotUtf8 => f.write_str("the replacement is not valid UTF-8"),
            Error::TooMany => f.write_str("too many replacements"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            Error::Text(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<editor_text::Error> for Error {
    fn from(e: editor_text::Error) -> Self {
        Error::Text(e)
    }
}
