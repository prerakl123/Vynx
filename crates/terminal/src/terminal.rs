//! A program running in a pseudo-terminal together with its screen.

use crate::{
    CommandLine, Config, Error, Event, Key, Mods, MouseEvent, Result, Screen, Scroll, Size, Snapshot,
    pty::{self, Grace},
};
use alacritty_terminal::sync::FairMutex;
use std::{
    ffi::OsString,
    ops::DerefMut,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

#[derive(Default)]
pub struct Options {
    /// The default shell when absent.
    pub command: Option<CommandLine>,
    pub working_folder: Option<PathBuf>,
    /// Variables added to (or replacing) the inherited ones.
    pub env: Vec<(OsString, OsString)>,
    pub size: Size,
    pub config: Config,
}

/// How the program ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit {
    pub code: Option<i32>,
    /// The signal that ended it (Linux and macOS).
    pub signal: Option<i32>,
}

/// What the threads serving the pseudo-terminal share with the caller.
pub(crate) struct Shared {
    pub(crate) screen: FairMutex<Screen>,
    /// New output is worth a wake-up, and not only events.
    watched: AtomicBool,
    /// Set from the wake-up call until the caller next looks, to send only one.
    pending: AtomicBool,
    pub(crate) closed: AtomicBool,
    exit: Mutex<Option<Exit>>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    /// Applies output and returns the answers owed to the program.
    pub(crate) fn output(&self, bytes: &[u8]) -> Vec<u8> {
        let (mut replies, mut events) = (Vec::new(), false);
        for chunk in bytes.chunks(16 << 10) {
            // Fair, so that a flood of output cannot keep the caller waiting.
            let mut screen = self.screen.lock();
            screen.feed(chunk);
            replies.append(&mut screen.take_replies());
            events |= screen.has_events();
        }
        if events || self.watched.load(Ordering::Acquire) {
            self.notify();
        }
        replies
    }

    pub(crate) fn flush_sync(&self) -> Vec<u8> {
        let mut screen = self.screen.lock();
        screen.flush_sync();
        let replies = screen.take_replies();
        drop(screen);
        self.notify();
        replies
    }

    pub(crate) fn exited(&self, exit: Exit) {
        *self.exit.lock().unwrap_or_else(|e| e.into_inner()) = Some(exit);
        self.notify();
    }

    fn notify(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) && !self.closed.load(Ordering::Acquire) {
            (self.wake)();
        }
    }
}

pub struct Terminal {
    shared: Arc<Shared>,
    pty: Option<pty::Pty>,
    exit_reported: bool,
}

/// A terminal that is shutting down in the background.
pub struct Closing {
    done: mpsc::Receiver<()>,
    grace: Arc<Grace>,
}

impl Closing {
    /// Leaves programs that ignore the request to end hardly any time before they are
    /// killed, for when the whole application is about to exit.
    pub fn hurry(&self) {
        self.grace.shorten();
    }

    pub fn is_done(&self) -> bool {
        !matches!(self.done.try_recv(), Err(mpsc::TryRecvError::Empty))
    }

    /// Waits until the processes and threads are gone. Returns false if `limit` passed
    /// first; what still runs then is no longer looked after once the application exits.
    pub fn wait(self, limit: Duration) -> bool {
        !matches!(self.done.recv_timeout(limit), Err(mpsc::RecvTimeoutError::Timeout))
    }
}

impl Terminal {
    /// Starts the program. `wake` is called from a background thread when there
    /// is something new, at most once until [`Terminal::update`] is next called.
    pub fn spawn(options: Options, wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        if let Some(folder) = options.working_folder.as_ref().filter(|f| !f.is_dir()) {
            return Err(Error::WorkingFolder(folder.clone()));
        }
        let size = options.size.clamped();
        let shared = Arc::new(Shared {
            screen: FairMutex::new(Screen::new(size, options.config)),
            watched: AtomicBool::new(true),
            pending: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            exit: Mutex::new(None),
            wake: Box::new(wake),
        });
        let pty = pty::Pty::spawn(&options, size, shared.clone())?;
        Ok(Terminal { shared, pty: Some(pty), exit_reported: false })
    }

    fn pty(&self) -> &pty::Pty {
        self.pty.as_ref().expect("present until closed")
    }

    pub fn process_id(&self) -> u32 {
        self.pty().process_id()
    }

    /// Brings `snapshot` up to date and returns what happened since last time.
    pub fn update(&mut self, snapshot: &mut Snapshot) -> Vec<Event> {
        // Cleared first: output arriving from here on wakes the caller again.
        self.shared.pending.store(false, Ordering::Release);
        let exit = *self.shared.exit.lock().unwrap_or_else(|e| e.into_inner());
        let mut screen = self.shared.screen.lock();
        screen.update(snapshot);
        let events = screen.take_events();
        drop(screen);
        self.with_exit(events, exit)
    }

    /// Whether new output is worth a wake-up. A terminal that nobody sees need not be
    /// drawn, so it only reports events. After a change, look once with [`Terminal::update`]
    /// or [`Terminal::events`], because a wake-up may already be on its way.
    pub fn watch(&self, watched: bool) {
        self.shared.watched.store(watched, Ordering::Release);
    }

    /// What happened since last time, for a terminal that is not being drawn.
    pub fn events(&mut self) -> Vec<Event> {
        self.shared.pending.store(false, Ordering::Release);
        let exit = *self.shared.exit.lock().unwrap_or_else(|e| e.into_inner());
        let events = self.shared.screen.lock().take_events();
        self.with_exit(events, exit)
    }

    /// Adds the end of the program, once.
    fn with_exit(&mut self, mut events: Vec<Event>, exit: Option<Exit>) -> Vec<Event> {
        if let Some(exit) = exit.filter(|_| !self.exit_reported) {
            self.exit_reported = true;
            events.push(Event::Exited(exit));
        }
        events
    }

    /// The screen, for scrolling, selecting and reading modes. Output waits
    /// while this is held, so drop it soon.
    pub fn screen(&self) -> impl DerefMut<Target = Screen> + '_ {
        self.shared.screen.lock()
    }

    /// Sends bytes to the program without waiting for it to read them.
    pub fn send(&self, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.pty().send(bytes)
    }

    /// Sends what the user typed and returns the view to the newest output.
    fn type_bytes(&self, bytes: Vec<u8>) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.screen().scroll(Scroll::Bottom);
        self.send(&bytes)
    }

    pub fn key(&self, key: Key, mods: Mods) -> Result<()> {
        let bytes = self.screen().key_bytes(key, mods);
        self.type_bytes(bytes)
    }

    pub fn paste(&self, text: &str) -> Result<()> {
        let bytes = self.screen().paste_bytes(text);
        self.type_bytes(bytes)
    }

    /// Sends text that was typed or composed, which is not a single key.
    pub fn text(&self, text: &str) -> Result<()> {
        self.type_bytes(text.chars().filter(|c| !c.is_control()).collect::<String>().into_bytes())
    }

    /// Returns false when the program does not want the event.
    pub fn mouse(&self, event: MouseEvent) -> Result<bool> {
        let bytes = self.screen().mouse_bytes(event);
        self.send(&bytes)?;
        Ok(!bytes.is_empty())
    }

    pub fn focus(&self, focused: bool) -> Result<()> {
        let bytes = self.screen().focus_bytes(focused);
        self.send(bytes)
    }

    pub fn resize(&self, size: Size) -> Result<()> {
        let size = size.clamped();
        self.screen().resize(size);
        self.pty().resize(size)
    }

    /// Ends the program and everything it started in this terminal. Returns at
    /// once; dropping the terminal does the same.
    pub fn close(mut self) -> Closing {
        self.start_close()
    }

    fn start_close(&mut self) -> Closing {
        let (done, wait) = mpsc::channel();
        let grace = Arc::new(Grace::new());
        self.shared.closed.store(true, Ordering::Release);
        if let Some(pty) = self.pty.take() {
            pty.close(grace.clone(), done);
        }
        Closing { done: wait, grace }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.start_close();
    }
}
