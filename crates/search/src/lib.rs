//! Search without any interface.
//!
//! - [`Finder`] ranks names and paths as the user types, helped by [`Frecency`].
//!
//! Everything slow takes a [`Cancel`], so it can run on a worker thread and be
//! dropped as soon as the user types something else.

mod frecency;
mod fuzzy;

pub use frecency::Frecency;
pub use fuzzy::{Finder, Match};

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
}

impl fmt::Display for Error {
    // English is for logs only; the interface translates by variant (D-042).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Cancelled => f.write_str("cancelled"),
            Error::Io(e) => e.fmt(f),
        }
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
