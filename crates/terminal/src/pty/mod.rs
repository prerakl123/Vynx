//! The pseudo-terminal of each system: starting, writing, resizing, closing.

use std::{ffi::OsString, time::Duration};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::Pty;
#[cfg(unix)]
pub use unix::default_shell;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::Pty;
#[cfg(windows)]
pub use windows::default_shell;

/// A program and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    pub program: OsString,
    pub args: Vec<OsString>,
}

impl CommandLine {
    pub fn new<S: Into<OsString>>(program: impl Into<OsString>, args: impl IntoIterator<Item = S>) -> Self {
        Self { program: program.into(), args: args.into_iter().map(Into::into).collect() }
    }
}

/// How long programs may take to end after being asked, before they are killed.
const GRACE: Duration = Duration::from_secs(1);
/// Input a program has not yet read, above which more is refused.
const MAX_QUEUED: usize = 64 << 20;
/// Answers to queries are dropped instead when this much is already waiting.
const MAX_QUEUED_REPLIES: usize = 64 << 10;
/// How long to wait for the last output of a program that has ended, if
/// something else still holds its terminal open.
const DRAIN: Duration = Duration::from_millis(250);

/// Names the terminal type the emulator implements.
const ENVIRONMENT: [(&str, &str); 2] = [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")];
/// Inherited values that would describe some other terminal.
const REMOVED: [&str; 3] = ["LINES", "COLUMNS", "TERMCAP"];
