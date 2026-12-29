//! Settings, keymaps and themes, without any interface.
//!
//! - [`Schema`] declares every setting once; [`Settings`] reads the layered TOML
//!   files, answers queries and changes the user's file.
//! - [`Keymap`] maps key sequences to command names.
//! - [`Theme`] gives colours to meaning-based names.
//! - [`Language`] replaces the texts of the program with those of a pack.
//!
//! All of them keep a compiled cache of their files, and none of them fails to load:
//! whatever is wrong is reported as a [`Problem`] and left out. Every directory is
//! passed in by the caller.

mod builtin;
mod cache;
mod keymap;
mod language;
mod problem;
mod schema;
mod settings;
mod theme;
mod toml;
mod write;

pub use cache::Cost;
pub use keymap::{Binding, Chord, Conflict, Key, Keymap, KeymapSources, Lookup, Platform, When};
pub use language::{Form, Known, Language, LoadedLanguage, gaps};
pub use problem::{Detail, Problem, ProblemKind};
pub use schema::{Kind, Layer, Layers, RegisterError, Schema, Setting};
pub use settings::{Context, Explanation, LayerValue, Settings, Sources};
pub use theme::{Appearance, Color, ContrastIssue, LoadedTheme, Theme, Token};
pub use toml::Value;

use std::{fmt, io};

pub type Result<T> = std::result::Result<T, Error>;

/// Why a change could not be made. Loading never fails.
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    UnknownSetting,
    /// The value or language does not fit the setting.
    InvalidValue,
    /// No user file was given in the sources.
    NoUserFile,
    /// The file has errors or an unexpected shape, so it is left alone.
    NotEditable,
    /// Another program kept changing the file.
    ChangedOnDisk,
}

impl fmt::Display for Error {
    // English is for logs only; the interface translates by variant (D-042).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Error::Io(e) => return e.fmt(f),
            Error::UnknownSetting => "there is no such setting",
            Error::InvalidValue => "the value is not allowed for this setting",
            Error::NoUserFile => "there is no user settings file",
            Error::NotEditable => "the settings file has errors and was not changed",
            Error::ChangedOnDisk => "the file was changed by another program",
        };
        f.write_str(text)
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}
