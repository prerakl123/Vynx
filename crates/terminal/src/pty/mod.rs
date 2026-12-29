//! The pseudo-terminal of each system: starting, writing, resizing, closing.

use std::{
    ffi::OsString,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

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
/// The same when the whole application is waiting.
const SHORT_GRACE: Duration = Duration::from_millis(150);

/// When patience with programs that do not end is over. It can be cut short.
pub(crate) struct Grace {
    start: Instant,
    limit: AtomicU64,
}

impl Grace {
    pub(crate) fn new() -> Self {
        Self { start: Instant::now(), limit: AtomicU64::new(GRACE.as_millis() as u64) }
    }

    pub(crate) fn shorten(&self) {
        let limit = (self.start.elapsed() + SHORT_GRACE).as_millis() as u64;
        self.limit.fetch_min(limit, Ordering::Relaxed);
    }

    fn over(&self) -> bool {
        self.start.elapsed().as_millis() as u64 >= self.limit.load(Ordering::Relaxed)
    }
}

/// The history of a closed terminal is many small pieces, which the C library of Linux
/// would keep for later.
fn give_memory_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: it only looks at the C library's own free memory.
    unsafe {
        libc::malloc_trim(0);
    }
}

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
