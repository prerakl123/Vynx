//! Windows, using a pseudo console (ConPTY). A job object holds the program and
//! everything it starts, so nothing is left running even if this process dies.
//! Pipes block, so reading, writing, applying output and waiting each have a thread.

use super::{CommandLine, DRAIN, ENVIRONMENT, Grace, MAX_QUEUED, MAX_QUEUED_REPLIES, REMOVED};
use crate::{Error, Exit, Options, Result, Size, pace::Pace, terminal::Shared};
use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::{HANDLE, WAIT_TIMEOUT},
    System::{
        Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole},
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
            TerminateJobObject,
        },
        Pipes::CreatePipe,
        Threading::{
            CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
            EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
            STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
};

/// PowerShell 7 if installed, else Windows PowerShell, else the command prompt.
pub fn default_shell() -> CommandLine {
    let windows_powershell = env::var_os("SystemRoot")
        .map(|root| Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    let program = search_path(OsStr::new("pwsh.exe"), env::var_os("PATH").as_deref())
        .or_else(|| windows_powershell.filter(|p| p.is_file()))
        .map(OsString::from)
        .or_else(|| env::var_os("ComSpec"))
        .unwrap_or_else(|| "cmd.exe".into());
    CommandLine { program, args: Vec::new() }
}

/// Looks only along `PATH`: Windows would otherwise try the current folder
/// first, where a project could put its own `cmd.exe`.
fn search_path(name: &OsStr, path: Option<&OsStr>) -> Option<PathBuf> {
    let name = Path::new(name);
    let names = match name.extension() {
        Some(_) => vec![name.to_path_buf()],
        None => vec![name.with_extension("exe"), name.with_extension("com")],
    };
    env::split_paths(path?)
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| names.iter().map(move |n| folder.join(n)))
        .find(|candidate| candidate.is_file())
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// Appends an argument quoted the way the Microsoft C runtime reads it.
fn quote(line: &mut Vec<u16>, argument: &OsStr) {
    let units: Vec<u16> = argument.encode_wide().collect();
    let plain = !units.is_empty() && !units.iter().any(|&u| u == 32 || u == 9 || u == 34);
    if !line.is_empty() {
        line.push(32);
    }
    if plain {
        return line.extend(units);
    }
    line.push(34);
    let mut slashes = 0;
    for unit in units {
        if unit == 34 {
            // Backslashes before a quote are doubled, and the quote escaped.
            line.extend(std::iter::repeat_n(92, slashes + 1));
        }
        slashes = if unit == 92 { slashes + 1 } else { 0 };
        line.push(unit);
    }
    line.extend(std::iter::repeat_n(92, slashes));
    line.push(34);
}

/// The inherited variables with ours applied; names ignore case.
fn environment(added: &[(OsString, OsString)]) -> Vec<u16> {
    let mut variables = BTreeMap::new();
    let ours = ENVIRONMENT.iter().map(|&(k, v)| (OsString::from(k), OsString::from(v)));
    for (name, value) in env::vars_os().chain(ours).chain(added.iter().cloned()) {
        variables.insert(name.to_ascii_uppercase(), (name, value));
    }
    REMOVED.iter().for_each(|name| {
        variables.remove(OsStr::new(name));
    });
    let mut block = Vec::new();
    for (name, value) in variables.values() {
        block.extend(name.encode_wide());
        block.push(b'=' as u16);
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Returns the reading and writing ends.
fn pipe() -> io::Result<(File, File)> {
    let (mut read, mut write) = (ptr::null_mut(), ptr::null_mut());
    // SAFETY: on success both are new handles, which the files then own.
    unsafe {
        check(CreatePipe(&mut read, &mut write, ptr::null(), 0))?;
        Ok((File::from_raw_handle(read), File::from_raw_handle(write)))
    }
}

/// The pseudo console, closed exactly once.
struct Console(Mutex<Option<HPCON>>);

impl Console {
    fn lock(&self) -> MutexGuard<'_, Option<HPCON>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ends the output pipe once what is left has been read. Older Windows waits
    /// here for that, so never call this from the reading thread.
    fn close(&self) {
        let console = self.lock().take();
        if let Some(console) = console {
            // SAFETY: taken out, so no one else can use it again.
            unsafe { ClosePseudoConsole(console) };
        }
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        self.close();
    }
}

struct Process {
    process: OwnedHandle,
    job: OwnedHandle,
    id: u32,
}

fn handle(owned: &OwnedHandle) -> HANDLE {
    owned.as_raw_handle()
}

/// Starts the program attached to the pseudo console and inside a new job.
fn start(options: &Options, console: HPCON) -> io::Result<Process> {
    let line = options.command.clone().unwrap_or_else(default_shell);
    let program = Path::new(&line.program);
    let program = if program.components().count() > 1 {
        program.to_path_buf()
    } else {
        let path = options.env.iter().rev().find(|(k, _)| k.eq_ignore_ascii_case("PATH"));
        let path = path.map(|(_, v)| v.clone()).or_else(|| env::var_os("PATH"));
        search_path(&line.program, path.as_deref()).ok_or(io::ErrorKind::NotFound)?
    };
    let mut command_line = Vec::new();
    quote(&mut command_line, program.as_os_str());
    line.args.iter().for_each(|a| quote(&mut command_line, a));
    command_line.push(0);
    let application = wide(program.as_os_str());
    let folder = options.working_folder.as_ref().map(|f| wide(f.as_os_str()));
    let block = environment(&options.env);

    // SAFETY: the calls follow the documented order; every buffer outlives its use.
    unsafe {
        let job = CreateJobObjectW(ptr::null(), ptr::null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        check(SetInformationJobObject(
            handle(&job),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        ))?;

        let mut size = 0;
        InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut size);
        // Of machine words, for alignment.
        let mut attributes = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
        let list = attributes.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(list, 1, 0, &mut size))?;
        let mut startup: STARTUPINFOEXW = std::mem::zeroed();
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        // With no handles given, ours cannot leak into the program.
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.lpAttributeList = list;
        let mut info: PROCESS_INFORMATION = std::mem::zeroed();
        let created = check(UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console as *const _,
            std::mem::size_of::<HPCON>(),
            ptr::null_mut(),
            ptr::null(),
        ))
        .and_then(|()| {
            check(CreateProcessW(
                application.as_ptr(),
                command_line.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                // Suspended until it is in the job, so no child can escape.
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
                block.as_ptr().cast(),
                folder.as_ref().map_or(ptr::null(), |f| f.as_ptr()),
                &startup.StartupInfo,
                &mut info,
            ))
        });
        DeleteProcThreadAttributeList(list);
        created?;
        let process = OwnedHandle::from_raw_handle(info.hProcess);
        let main_thread = OwnedHandle::from_raw_handle(info.hThread);
        if let Err(error) = check(AssignProcessToJobObject(handle(&job), handle(&process))) {
            TerminateProcess(handle(&process), 1);
            return Err(error);
        }
        ResumeThread(handle(&main_thread));
        Ok(Process { process, job, id: info.dwProcessId })
    }
}

enum Input {
    Typed(Vec<u8>),
    Reply(Vec<u8>),
}

struct Writer {
    queue: mpsc::Sender<Input>,
    queued: Arc<AtomicUsize>,
}

impl Writer {
    fn send(&self, input: Input) -> Result<()> {
        let (length, limit) = match &input {
            Input::Typed(bytes) => (bytes.len(), MAX_QUEUED),
            Input::Reply(bytes) => (bytes.len(), MAX_QUEUED_REPLIES),
        };
        if self.queued.load(Ordering::Relaxed) + length > limit {
            return Err(Error::InputFull);
        }
        self.queued.fetch_add(length, Ordering::Relaxed);
        // Fails only once the program is gone, when input no longer matters.
        let _ = self.queue.send(input);
        Ok(())
    }
}

pub(crate) struct Pty {
    console: Arc<Console>,
    process: Arc<Process>,
    writer: Arc<Writer>,
    threads: Vec<JoinHandle<()>>,
}

fn named(name: &str, work: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>> {
    thread::Builder::new().name(name.into()).spawn(work).map_err(Error::Pty)
}

impl Pty {
    pub(crate) fn spawn(options: &Options, size: Size, shared: Arc<Shared>) -> Result<Self> {
        let (their_input, mut input) = pipe().map_err(Error::Pty)?;
        let (mut output, their_output) = pipe().map_err(Error::Pty)?;
        let mut console: HPCON = 0;
        // SAFETY: both handles are open; the console duplicates them.
        let status = unsafe {
            CreatePseudoConsole(
                coord(size),
                their_input.as_raw_handle(),
                their_output.as_raw_handle(),
                0,
                &mut console,
            )
        };
        if status < 0 {
            return Err(Error::Pty(io::Error::from_raw_os_error(status)));
        }
        let console_owner = Arc::new(Console(Mutex::new(Some(console))));
        drop((their_input, their_output));
        let process = match start(options, console) {
            Ok(process) => Arc::new(process),
            Err(error) => {
                // With no reader, closing the console must not wait for one.
                drop(output);
                return Err(Error::Spawn(error));
            }
        };

        let (queue, inputs) = mpsc::channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let writer = Arc::new(Writer { queue, queued: queued.clone() });
        let writing = named("terminal-write", move || {
            for message in inputs {
                let (Input::Typed(bytes) | Input::Reply(bytes)) = message;
                queued.fetch_sub(bytes.len(), Ordering::Relaxed);
                if input.write_all(&bytes).is_err() {
                    break;
                }
            }
        })?;

        // A short queue, so a flood of output waits in the pipe and not in memory.
        let (chunks, received) = mpsc::sync_channel::<Vec<u8>>(2);
        let reading = named("terminal-read", move || {
            let mut buffer = vec![0; 64 << 10];
            while let Ok(n @ 1..) = output.read(&mut buffer) {
                // Keep draining after the receiver stops, or closing could hang.
                let _ = chunks.send(buffer[..n].to_vec());
            }
        })?;

        let ended = Arc::new((Mutex::new(false), Condvar::new()));
        let applying = {
            let (shared, ended, writer) = (shared.clone(), ended.clone(), Arc::downgrade(&writer));
            named("terminal-apply", move || {
                apply(&received, &shared, &writer);
                *ended.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
                ended.1.notify_all();
            })?
        };
        let waiting = {
            let (process, console) = (process.clone(), console_owner.clone());
            named("terminal-wait", move || {
                let mut code = 0;
                // SAFETY: the handle lives as long as `process`.
                let known = unsafe {
                    WaitForSingleObject(handle(&process.process), INFINITE);
                    GetExitCodeProcess(handle(&process.process), &mut code) != 0
                };
                // Flushes the last output and ends the reading thread.
                console.close();
                let done = ended.0.lock().unwrap_or_else(|e| e.into_inner());
                drop(ended.1.wait_timeout_while(done, DRAIN, |done| !*done));
                shared.exited(Exit { code: known.then_some(code as i32), signal: None });
            })?
        };
        let threads = vec![writing, reading, applying, waiting];
        Ok(Pty { console: console_owner, process, writer, threads })
    }

    pub(crate) fn process_id(&self) -> u32 {
        self.process.id
    }

    pub(crate) fn send(&self, bytes: &[u8]) -> Result<()> {
        self.writer.send(Input::Typed(bytes.to_vec()))
    }

    pub(crate) fn resize(&self, size: Size) -> Result<()> {
        // Held during the call so that the console cannot close under it.
        let console = self.console.lock();
        let Some(console) = *console else { return Ok(()) };
        // SAFETY: the console is open.
        let status = unsafe { ResizePseudoConsole(console, coord(size)) };
        if status < 0 { Err(Error::Pty(io::Error::from_raw_os_error(status))) } else { Ok(()) }
    }

    pub(crate) fn close(self, grace: Arc<Grace>, done: mpsc::Sender<()>) {
        let _ = thread::Builder::new().name("terminal-close".into()).spawn(move || {
            let Pty { console, process, writer, threads } = self;
            // Tells attached programs that their window is closing.
            console.close();
            // SAFETY: both handles live as long as `process`.
            unsafe {
                while WaitForSingleObject(handle(&process.process), 10) == WAIT_TIMEOUT && !grace.over() {}
                TerminateJobObject(handle(&process.job), 1);
            }
            drop(writer);
            threads.into_iter().for_each(|t| {
                let _ = t.join();
            });
            super::give_memory_back();
            let _ = done.send(());
        });
    }
}

fn coord(size: Size) -> COORD {
    COORD { X: size.cols as i16, Y: size.rows as i16 }
}

/// Applies output to the screen, waking by itself only for a held-back update.
fn apply(received: &mpsc::Receiver<Vec<u8>>, shared: &Shared, writer: &std::sync::Weak<Writer>) {
    let mut pace = Pace::default();
    loop {
        let deadline = shared.screen.lock().sync_deadline();
        let chunk = match deadline {
            Some(at) => received.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => received.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        let ended = matches!(chunk, Err(mpsc::RecvTimeoutError::Disconnected));
        let replies = match chunk {
            Ok(bytes) if !shared.closed.load(Ordering::Acquire) => {
                let start = Instant::now();
                let replies = shared.output(&bytes);
                let now = Instant::now();
                // Writing has a thread of its own, which goes on.
                thread::sleep(pace.pause(bytes.len(), now - start, now));
                replies
            }
            Ok(_) => Vec::new(),
            Err(_) if deadline.is_some() => shared.flush_sync(),
            Err(_) => Vec::new(),
        };
        if let Some(writer) = writer.upgrade().filter(|_| !replies.is_empty()) {
            let _ = writer.send(Input::Reply(replies));
        }
        if ended {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_for_the_c_runtime() {
        let mut line = Vec::new();
        for argument in ["a", "b c", "", r#"d"e"#, r"f g\"] {
            quote(&mut line, OsStr::new(argument));
        }
        assert_eq!(String::from_utf16(&line).unwrap(), r#"a "b c" "" "d\"e" "f g\\""#);
    }
}
