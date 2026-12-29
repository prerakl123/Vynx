//! Linux and macOS. One thread moves bytes both ways and sleeps in `poll`; a
//! second waits for the program to end.

use super::{CommandLine, DRAIN, ENVIRONMENT, Grace, MAX_QUEUED, MAX_QUEUED_REPLIES, REMOVED};
use crate::{Error, Exit, Options, Result, Size, pace::Pace, terminal::Shared};
use std::{
    collections::VecDeque,
    ffi::{CStr, OsStr, OsString},
    fs::{File, OpenOptions},
    io::{self, PipeReader, PipeWriter, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{
            ffi::{OsStrExt, OsStringExt},
            fs::{OpenOptionsExt, PermissionsExt},
            process::{CommandExt, ExitStatusExt},
        },
    },
    path::Path,
    process::{Child, Command},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// The shell the user has chosen, else the one of their account.
pub fn default_shell() -> CommandLine {
    let program = std::env::var_os("SHELL")
        .filter(|s| runnable(s))
        .or_else(|| account_shell().filter(|s| runnable(s)))
        .unwrap_or_else(|| "/bin/sh".into());
    CommandLine { program, args: Vec::new() }
}

fn runnable(path: &OsStr) -> bool {
    let path = Path::new(path);
    path.is_absolute() && path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn account_shell() -> Option<OsString> {
    let mut buffer = vec![0 as libc::c_char; 16 << 10];
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut found = std::ptr::null_mut();
    // SAFETY: every pointer is valid for the call, and the length is the buffer's.
    let status = unsafe {
        libc::getpwuid_r(libc::getuid(), entry.as_mut_ptr(), buffer.as_mut_ptr(), buffer.len(), &mut found)
    };
    if status != 0 || found.is_null() {
        return None;
    }
    // SAFETY: `found` points at the entry just filled in, whose strings are in `buffer`.
    let shell = unsafe { CStr::from_ptr((*found).pw_shell) };
    Some(OsString::from_vec(shell.to_bytes().to_vec()))
}

/// Turns the `-1` of a system call into an error.
fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result == -1 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    // SAFETY: plain flag calls on a descriptor we own.
    unsafe {
        let flags = check(libc::fcntl(fd, libc::F_GETFL))?;
        check(libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK))?;
    }
    Ok(())
}

/// Writes the path of the other end of `master` into `name`.
#[cfg(target_os = "linux")]
fn slave_name(master: RawFd, name: &mut [libc::c_char; 128]) -> io::Result<()> {
    // SAFETY: the length given is the array's.
    match unsafe { libc::ptsname_r(master, name.as_mut_ptr(), name.len()) } {
        0 => Ok(()),
        error => Err(io::Error::from_raw_os_error(error)),
    }
}

#[cfg(not(target_os = "linux"))]
fn slave_name(master: RawFd, name: &mut [libc::c_char; 128]) -> io::Result<()> {
    // SAFETY: the request writes at most 128 bytes.
    check(unsafe { libc::ioctl(master, libc::TIOCPTYGNAME as _, name.as_mut_ptr()) })?;
    Ok(())
}

/// Returns the two ends of a new pseudo-terminal, neither inherited by children.
fn open_pty() -> io::Result<(File, File)> {
    // SAFETY: a new descriptor is returned, which `OwnedFd` then owns.
    let master = unsafe {
        let fd = check(libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY))?;
        OwnedFd::from_raw_fd(fd)
    };
    let fd = master.as_raw_fd();
    let mut name = [0 as libc::c_char; 128];
    // SAFETY: calls on the descriptor just opened; the length is the array's.
    let name = unsafe {
        check(libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC))?;
        check(libc::grantpt(fd))?;
        check(libc::unlockpt(fd))?;
        slave_name(fd, &mut name)?;
        CStr::from_ptr(name.as_ptr())
    };
    let slave = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(OsStr::from_bytes(name.to_bytes()))?;
    Ok((File::from(master), slave))
}

fn set_size(fd: RawFd, size: Size) -> io::Result<()> {
    let window = libc::winsize {
        ws_row: size.rows,
        ws_col: size.cols,
        ws_xpixel: size.cols.saturating_mul(size.cell_width),
        ws_ypixel: size.rows.saturating_mul(size.cell_height),
    };
    // SAFETY: the request reads one `winsize`.
    check(unsafe { libc::ioctl(fd, libc::TIOCSWINSZ as _, &window) })?;
    Ok(())
}

/// Tells the terminal that input is UTF-8, so erasing works on whole characters.
fn set_utf8(fd: RawFd) {
    // SAFETY: `termios` is read before it is written back.
    unsafe {
        let mut settings: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut settings) == 0 {
            settings.c_iflag |= libc::IUTF8;
            libc::tcsetattr(fd, libc::TCSANOW, &settings);
        }
    }
}

fn command(options: &Options, slave: &File) -> io::Result<Command> {
    let line = options.command.clone().unwrap_or_else(default_shell);
    let mut command = Command::new(&line.program);
    command.args(&line.args);
    // macOS programs expect terminal shells to be login shells.
    if cfg!(target_os = "macos") && options.command.is_none() {
        let mut name = OsString::from("-");
        name.push(Path::new(&line.program).file_name().unwrap_or(&line.program));
        command.arg0(name);
    }
    if let Some(folder) = &options.working_folder {
        command.current_dir(folder);
    }
    REMOVED.iter().for_each(|name| {
        command.env_remove(name);
    });
    command.envs(ENVIRONMENT).envs(options.env.iter().map(|(k, v)| (k, v)));
    command.stdin(slave.try_clone()?).stdout(slave.try_clone()?).stderr(slave.try_clone()?);
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        command.pre_exec(|| {
            // A new session with this terminal in control of it.
            check(libc::setsid())?;
            check(libc::ioctl(0, libc::TIOCSCTTY as _, 0))?;
            // Ignored signals would otherwise be inherited.
            for signal in [
                libc::SIGHUP,
                libc::SIGINT,
                libc::SIGQUIT,
                libc::SIGTERM,
                libc::SIGCHLD,
                libc::SIGTSTP,
                libc::SIGTTIN,
                libc::SIGTTOU,
            ] {
                libc::signal(signal, libc::SIG_DFL);
            }
            Ok(())
        });
    }
    Ok(command)
}

struct State {
    queue: Mutex<VecDeque<u8>>,
    /// No process holds the terminal open any more, or we stopped reading.
    ended: Mutex<bool>,
    ended_changed: Condvar,
    hung_up: AtomicBool,
    reaped: AtomicBool,
    /// Processes still in the session when the program ended.
    left: Mutex<Vec<libc::pid_t>>,
}

impl State {
    fn queue(&self) -> MutexGuard<'_, VecDeque<u8>> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn end(&self) {
        *self.ended.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.ended_changed.notify_all();
    }
}

pub(crate) struct Pty {
    master: Arc<File>,
    /// Interrupts the I/O thread's `poll`.
    waker: PipeWriter,
    state: Arc<State>,
    pid: u32,
    io: JoinHandle<()>,
    waiter: JoinHandle<()>,
}

impl Pty {
    pub(crate) fn spawn(options: &Options, size: Size, shared: Arc<Shared>) -> Result<Self> {
        let (master, slave) = open_pty().map_err(Error::Pty)?;
        set_size(slave.as_raw_fd(), size).map_err(Error::Pty)?;
        set_utf8(slave.as_raw_fd());
        set_nonblocking(master.as_raw_fd()).map_err(Error::Pty)?;
        let (wake_read, waker) = io::pipe().map_err(Error::Pty)?;
        set_nonblocking(wake_read.as_raw_fd()).map_err(Error::Pty)?;
        set_nonblocking(waker.as_raw_fd()).map_err(Error::Pty)?;

        // The command holds copies of the slave, so it must not outlive the spawn.
        let child = command(options, &slave).map_err(Error::Pty)?.spawn().map_err(Error::Spawn)?;
        drop(slave);
        let pid = child.id();

        let master = Arc::new(master);
        let state = Arc::new(State {
            queue: Mutex::new(VecDeque::new()),
            ended: Mutex::new(false),
            ended_changed: Condvar::new(),
            hung_up: AtomicBool::new(false),
            reaped: AtomicBool::new(false),
            left: Mutex::new(Vec::new()),
        });
        let io = {
            let (master, state, shared) = (master.clone(), state.clone(), shared.clone());
            thread::Builder::new()
                .name("terminal-io".into())
                .spawn(move || serve(&master, wake_read, &state, &shared))
        };
        let waiter = {
            let state = state.clone();
            thread::Builder::new().name("terminal-wait".into()).spawn(move || wait(child, &state, &shared))
        };
        match (io, waiter) {
            (Ok(io), Ok(waiter)) => Ok(Pty { master, waker, state, pid, io, waiter }),
            (Err(error), _) | (_, Err(error)) => {
                kill_session(pid, libc::SIGKILL);
                Err(Error::Pty(error))
            }
        }
    }

    pub(crate) fn process_id(&self) -> u32 {
        self.pid
    }

    pub(crate) fn send(&self, bytes: &[u8]) -> Result<()> {
        if self.state.hung_up.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut queue = self.state.queue();
        if queue.len() + bytes.len() > MAX_QUEUED {
            return Err(Error::InputFull);
        }
        queue.extend(bytes);
        drop(queue);
        // A full pipe already has a wake-up waiting.
        let _ = (&self.waker).write(&[0]);
        Ok(())
    }

    pub(crate) fn resize(&self, size: Size) -> Result<()> {
        set_size(self.master.as_raw_fd(), size).map_err(Error::Pty)
    }

    pub(crate) fn close(self, grace: Arc<Grace>, done: mpsc::Sender<()>) {
        let _ = thread::Builder::new().name("terminal-close".into()).spawn(move || {
            let Pty { master, mut waker, state, pid, io, waiter } = self;
            // Ask first, while the processes are still easy to find. Once the program
            // has ended, its number may belong to someone else, unless a job it left
            // behind is still there: that keeps the number of the session taken. The
            // terminal itself does not tell, because macOS disconnects it from jobs,
            // and jobs can let go of it.
            let left = || {
                let members = session_members(pid as libc::pid_t);
                let left = state.left.lock().unwrap_or_else(|e| e.into_inner());
                left.iter().any(|p| members.contains(p))
            };
            let alive = !state.reaped.load(Ordering::Acquire) || left();
            let members = if alive { kill_session(pid, libc::SIGHUP) } else { 0 };
            let _ = waker.write(&[0]);
            let _ = io.join();
            // Closing our end also hangs up whatever is still attached.
            drop(master);
            if members > 0 {
                while kill_session(pid, 0) > 0 && !grace.over() {
                    thread::sleep(Duration::from_millis(10));
                }
                kill_session(pid, libc::SIGKILL);
            }
            let _ = waiter.join();
            super::give_memory_back();
            let _ = done.send(());
        });
    }
}

/// Signals every live process of the session `leader` started, including jobs a
/// shell put in their own process groups. Returns how many there were.
fn kill_session(leader: u32, signal: libc::c_int) -> usize {
    let members = session_members(leader as libc::pid_t);
    for &pid in &members {
        // SAFETY: sending a signal has no memory effects.
        unsafe {
            if signal != 0 {
                libc::kill(pid, signal);
                // A stopped process cannot act on it until continued.
                libc::kill(pid, libc::SIGCONT);
            }
        }
    }
    members.len()
}

#[cfg(target_os = "linux")]
fn session_members(session: libc::pid_t) -> Vec<libc::pid_t> {
    let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
    let member = |pid: libc::pid_t| {
        let stat = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
        // After the name in brackets: state, parent, group, session.
        let rest = &stat[stat.iter().rposition(|&b| b == b')')? + 1..];
        let mut fields = std::str::from_utf8(rest).ok()?.split_ascii_whitespace();
        let dead = matches!(fields.next()?, "Z" | "X");
        let found: libc::pid_t = fields.nth(2)?.parse().ok()?;
        (!dead && found == session).then_some(pid)
    };
    entries.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).filter_map(member).collect()
}

#[cfg(not(target_os = "linux"))]
fn session_members(session: libc::pid_t) -> Vec<libc::pid_t> {
    let mut pids = vec![0 as libc::pid_t; 16 << 10];
    let bytes = std::mem::size_of_val(&pids[..]) as libc::c_int;
    // SAFETY: the length given is that of the buffer.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(count.max(0) as usize);
    // SAFETY: asking for a session has no memory effects.
    pids.retain(|&pid| pid > 0 && unsafe { libc::getsid(pid) } == session);
    pids
}

/// Reads output and writes input until told to close or the terminal hangs up.
fn serve(master: &File, mut wake: PipeReader, state: &State, shared: &Shared) {
    let mut buffer = vec![0; 64 << 10];
    let (mut deadline, mut resting) = (None, None::<Instant>);
    let mut pace = Pace::default();
    while !shared.closed.load(Ordering::Acquire) {
        let writing = !state.queue().is_empty();
        let out = if writing { libc::POLLOUT } else { 0 };
        // During a pause it only writes, so that Ctrl+C still arrives at once.
        resting = resting.filter(|r| *r > Instant::now());
        let read = if resting.is_some() { 0 } else { libc::POLLIN };
        let mut fds = [
            libc::pollfd { fd: master.as_raw_fd(), events: read | out, revents: 0 },
            libc::pollfd { fd: wake.as_raw_fd(), events: libc::POLLIN, revents: 0 },
        ];
        // Sleeps without limit unless a held-back screen update must be shown, or a
        // pause ends.
        let timeout = [deadline, resting].into_iter().flatten().min().map_or(-1, |d: Instant| {
            d.saturating_duration_since(Instant::now()).as_millis() as libc::c_int + 1
        });
        // SAFETY: two initialised entries.
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) } < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        if fds[1].revents != 0 {
            let _ = wake.read(&mut buffer);
        }
        if fds[0].revents & libc::POLLOUT != 0 {
            let mut queue = state.queue();
            match (&*master).write(queue.as_slices().0) {
                Ok(n) => drop(queue.drain(..n)),
                Err(e) if retry(&e) => {}
                Err(_) => queue.clear(),
            }
            // Give back the memory of a large paste.
            if queue.is_empty() && queue.capacity() > 64 << 10 {
                *queue = VecDeque::new();
            }
        }
        let mut replies = Vec::new();
        if fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            // Gather what is there, up to the buffer, to lock the screen less often.
            let (mut filled, mut hung_up) = (0, false);
            while filled < buffer.len() {
                match (&*master).read(&mut buffer[filled..]) {
                    Ok(n) if n > 0 => filled += n,
                    Err(e) if retry(&e) => break,
                    // Linux reports an error, others end of file.
                    _ => {
                        hung_up = true;
                        break;
                    }
                }
            }
            if filled > 0 {
                let start = Instant::now();
                replies = shared.output(&buffer[..filled]);
                let now = Instant::now();
                resting = Some(now + pace.pause(filled, now - start, now));
            }
            if hung_up {
                break;
            }
        }
        deadline = shared.screen.lock().sync_deadline();
        if deadline.is_some_and(|d| d <= Instant::now()) {
            replies.extend(shared.flush_sync());
            deadline = None;
        }
        let mut queue = state.queue();
        if queue.len() + replies.len() <= MAX_QUEUED_REPLIES {
            queue.extend(replies);
        }
    }
    // Show anything a program left held back when it ended.
    if shared.screen.lock().sync_deadline().is_some() {
        shared.flush_sync();
    }
    state.hung_up.store(true, Ordering::Release);
    *state.queue() = VecDeque::new();
    state.end();
}

fn retry(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted)
}

fn wait(mut child: Child, state: &State, shared: &Shared) {
    // Look for jobs left behind before collecting the program, while its number
    // still belongs to it.
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::uninit();
    // SAFETY: `info` is only written to, and WNOWAIT leaves the child to `wait` below.
    while unsafe { libc::waitid(libc::P_PID, child.id(), info.as_mut_ptr(), libc::WEXITED | libc::WNOWAIT) }
        < 0
        && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
    {}
    let mut left = session_members(child.id() as libc::pid_t);
    left.retain(|&pid| pid as u32 != child.id());
    *state.left.lock().unwrap_or_else(|e| e.into_inner()) = left;
    let status = child.wait();
    state.reaped.store(true, Ordering::Release);
    // Report the end only after the last output has been read.
    let ended = state.ended.lock().unwrap_or_else(|e| e.into_inner());
    drop(state.ended_changed.wait_timeout_while(ended, DRAIN, |ended| !*ended));
    let status = status.ok();
    shared.exited(Exit { code: status.and_then(|s| s.code()), signal: status.and_then(|s| s.signal()) });
}
