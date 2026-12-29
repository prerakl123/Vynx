//! Crash recovery. Every edit is appended to a journal by a background thread, so
//! typing never waits for the disk. A killed program loses nothing already handed
//! to that thread; a power cut can lose about the last second.
//!
//! A journal holds a base (the saved content, or a reference to the file when it is
//! large) and the edits since. It exists only while a document has unsaved changes.

use crate::{Change, Error, Result, Text, source::Identity};
use std::{
    collections::{HashMap, VecDeque},
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

const MAGIC: &[u8; 8] = b"EDITJNL1";
/// Longest time an edit waits before it is forced to the disk.
const SYNC_EVERY: Duration = Duration::from_secs(1);

const HEAD: u8 = b'H';
const BASE: u8 = b'B';
const EDIT: u8 = b'E';
const INTENT: u8 = b'S';

/// What a journal starts from.
pub(crate) struct Base {
    pub path: Option<PathBuf>,
    pub bom: bool,
    /// The file on disk when the journal began.
    pub disk: Option<Identity>,
    /// The content itself, unless it is large and can be read from the file.
    pub text: Option<Text>,
}

pub(crate) enum Op {
    Begin(Base, Vec<Vec<Change>>),
    Edit(Vec<Change>),
    /// The file is about to be replaced with content of this identity.
    Intent(Identity),
    /// Everything is saved.
    Remove,
    /// The document is gone but had unsaved edits; keep the journal.
    Close,
}

enum Message {
    Op(u64, Op),
    Sync(u64, Sender<bool>),
}

/// The folder of journals, and the thread that writes them. Cloning is cheap; all
/// documents share one. The thread finishes its work when the last clone is dropped.
#[derive(Clone)]
pub struct Recovery {
    shared: Arc<Shared>,
}

struct Shared {
    dir: PathBuf,
    session: String,
    next: AtomicU64,
    problem: Arc<Mutex<Option<String>>>,
    sender: Option<Sender<Message>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        self.sender = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A journal left behind by a crash. It stays locked, and so invisible to other
/// running copies of the program, until this value is dropped.
pub struct Pending {
    pub(crate) journal: PathBuf,
    pub(crate) file: File,
    /// The file being edited; `None` for a document that was never saved.
    pub original: Option<PathBuf>,
    pub modified: Option<SystemTime>,
}

impl Pending {
    /// Deletes the unsaved work for good.
    pub fn discard(self) -> Result<()> {
        remove(&self.journal)?;
        Ok(())
    }
}

impl Recovery {
    /// Uses `dir` for journals, creating it if needed. They contain the text of open
    /// files, so on Unix a new folder is readable by its owner only.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = std::path::absolute(dir.into())?;
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir)?;

        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        let session = format!("{}-{:x}", std::process::id(), now.as_nanos());
        let problem = Arc::new(Mutex::new(None));
        let (sender, receiver) = mpsc::channel();
        let writer = Writer {
            dir: dir.clone(),
            session: session.clone(),
            journals: HashMap::new(),
            problem: problem.clone(),
        };
        let thread = std::thread::Builder::new()
            .name("recovery".into())
            .stack_size(256 * 1024)
            .spawn(move || writer.run(receiver))?;
        let shared = Shared {
            dir,
            session,
            next: AtomicU64::new(0),
            problem,
            sender: Some(sender),
            thread: Some(thread),
        };
        Ok(Self { shared: Arc::new(shared) })
    }

    /// Why unsaved work is not protected right now, if it is not. Writing is retried
    /// every second, and nothing is skipped.
    pub fn problem(&self) -> Option<String> {
        self.shared.problem.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Journals left by a crash. Those of running programs are not listed.
    pub fn pending(&self) -> Result<Vec<Pending>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(&self.shared.dir)? {
            let journal = entry?.path();
            if journal.extension().is_none_or(|e| e != "journal") {
                continue;
            }
            let Ok(mut file) = OpenOptions::new().read(true).write(true).open(&journal) else {
                continue;
            };
            if file.try_lock().is_err() {
                continue;
            }
            // It may have been deleted or replaced just before the lock was free. If
            // the path still leads to the file we locked, a second lock must fail.
            if !File::open(&journal).is_ok_and(|now| now.try_lock().is_err()) {
                continue;
            }
            // A damaged journal is still listed, so it is never lost silently.
            let original = Reader::new(&mut file).and_then(|mut r| r.head()).ok().and_then(|h| h.path);
            let modified = file.metadata().and_then(|m| m.modified()).ok();
            found.push(Pending { journal, file, original, modified });
        }
        found.sort_by_key(|p| p.modified);
        Ok(found)
    }

    pub(crate) fn dir(&self) -> &Path {
        &self.shared.dir
    }

    pub(crate) fn new_id(&self) -> u64 {
        self.shared.next.fetch_add(1, Ordering::Relaxed)
    }

    /// Where a complete copy goes while a file is overwritten in place.
    pub(crate) fn full_copy(&self, id: u64) -> PathBuf {
        journal_path(&self.shared.dir, &self.shared.session, id).with_extension("full")
    }

    pub(crate) fn send(&self, id: u64, op: Op) {
        self.message(Message::Op(id, op));
    }

    /// Waits until everything sent for this document is on the disk. False if it
    /// could not be written.
    pub(crate) fn sync(&self, id: u64) -> bool {
        let (sender, receiver) = mpsc::channel();
        self.message(Message::Sync(id, sender));
        receiver.recv().unwrap_or(false)
    }

    fn message(&self, message: Message) {
        let sent = self.shared.sender.as_ref().is_some_and(|s| s.send(message).is_ok());
        if !sent {
            let text = "the recovery thread stopped".to_string();
            *self.shared.problem.lock().unwrap_or_else(PoisonError::into_inner) = Some(text);
        }
    }
}

fn journal_path(dir: &Path, session: &str, id: u64) -> PathBuf {
    dir.join(format!("{session}-{id}.journal"))
}

/// Removes a journal and its full copy, if any.
pub(crate) fn remove(journal: &Path) -> io::Result<()> {
    // The journal goes first: a full copy alone is never offered for recovery.
    for path in [journal.to_path_buf(), journal.with_extension("full")] {
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// Makes a rename or new file in `dir` survive a power cut.
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    if cfg!(unix) { File::open(dir)?.sync_all() } else { Ok(()) }
}

struct Writer {
    dir: PathBuf,
    session: String,
    journals: HashMap<u64, Journal>,
    problem: Arc<Mutex<Option<String>>>,
}

#[derive(Default)]
struct Journal {
    file: Option<File>,
    /// End of the last complete record.
    good: u64,
    /// Work not yet written, oldest first. Longer than one only after a failure.
    waiting: VecDeque<Op>,
    unsynced: bool,
}

impl Writer {
    fn run(mut self, receiver: Receiver<Message>) {
        let mut last_flush = Instant::now();
        loop {
            // Sleeps without waking while there is nothing to do.
            let busy = self.journals.values().any(|j| j.unsynced || !j.waiting.is_empty());
            let message = if busy {
                receiver.recv_timeout(SYNC_EVERY.saturating_sub(last_flush.elapsed()))
            } else {
                last_flush = Instant::now();
                receiver.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match message {
                Ok(Message::Op(id, op)) => self.handle(id, op),
                Ok(Message::Sync(id, reply)) => {
                    let ok = self.flush(id);
                    let _ = reply.send(ok);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.flush_all();
                    return;
                }
            }
            if last_flush.elapsed() >= SYNC_EVERY {
                self.flush_all();
                last_flush = Instant::now();
            }
        }
    }

    fn handle(&mut self, id: u64, op: Op) {
        match op {
            Op::Remove => {
                // Deleted before its lock is released, so nobody is offered it.
                let _locked = self.journals.remove(&id);
                let result = remove(&journal_path(&self.dir, &self.session, id));
                self.report(result);
            }
            Op::Close => {
                self.flush(id);
                self.journals.remove(&id);
            }
            op => {
                let journal = self.journals.entry(id).or_default();
                journal.waiting.push_back(op);
                // After a failure, retry once a second rather than on every key.
                if journal.waiting.len() == 1 {
                    self.write_waiting(id);
                }
            }
        }
    }

    fn flush_all(&mut self) {
        let ids: Vec<u64> = self.journals.keys().copied().collect();
        for id in ids {
            self.flush(id);
        }
    }

    fn flush(&mut self, id: u64) -> bool {
        if !self.write_waiting(id) {
            return false;
        }
        let Some(journal) = self.journals.get_mut(&id) else { return true };
        if !journal.unsynced {
            return true;
        }
        let result = journal.file.as_ref().map_or(Ok(()), File::sync_data);
        journal.unsynced = result.is_err();
        self.report(result)
    }

    fn write_waiting(&mut self, id: u64) -> bool {
        let path = journal_path(&self.dir, &self.session, id);
        let Some(journal) = self.journals.get_mut(&id) else { return true };
        while let Some(op) = journal.waiting.pop_front() {
            let result = match &op {
                Op::Begin(base, edits) => begin(&path, base, edits).map(|(file, good)| {
                    journal.file = Some(file);
                    journal.good = good;
                }),
                Op::Edit(changes) => journal.append(|w| write_edit(w, changes)),
                Op::Intent(identity) => {
                    let body = identity_bytes(Some(*identity));
                    journal.append(|w| write_record(w, INTENT, body.len(), |w| w.write_all(&body)))
                }
                Op::Remove | Op::Close => Ok(()),
            };
            if result.is_err() {
                journal.waiting.push_front(op);
                return self.report(result);
            }
            journal.unsynced = true;
        }
        self.report(Ok(()))
    }

    fn report(&self, result: io::Result<()>) -> bool {
        let ok = result.is_ok();
        let mut problem = self.problem.lock().unwrap_or_else(PoisonError::into_inner);
        match result {
            Err(e) => *problem = Some(e.to_string()),
            Ok(()) if self.journals.values().all(|j| j.waiting.is_empty()) => *problem = None,
            Ok(()) => {}
        }
        ok
    }
}

impl Journal {
    fn append(&mut self, write: impl FnOnce(&mut BufWriter<&File>) -> io::Result<()>) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Err(io::Error::other("the journal was not started"));
        };
        let mut writer = BufWriter::new(file);
        let result = write(&mut writer).and_then(|()| writer.flush());
        // Dropping a failed BufWriter would write its remains after the clean-up.
        let _ = writer.into_parts();
        let mut file = file;
        match result.and_then(|()| file.stream_position()) {
            Ok(end) => {
                self.good = end;
                Ok(())
            }
            Err(e) => {
                // Drop the half-written record so that a retry follows a good one.
                file.set_len(self.good)?;
                file.seek(SeekFrom::Start(self.good))?;
                Err(e)
            }
        }
    }
}

/// Writes a new journal beside the old one and then replaces it, so there is always
/// one complete journal.
fn begin(path: &Path, base: &Base, edits: &[Vec<Change>]) -> io::Result<(File, u64)> {
    let temp = path.with_extension("tmp");
    let result = begin_at(&temp, base, edits).and_then(|new| {
        fs::rename(&temp, path)?;
        sync_dir(path.parent().unwrap_or(path))?;
        Ok(new)
    });
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn begin_at(temp: &Path, base: &Base, edits: &[Vec<Change>]) -> io::Result<(File, u64)> {
    let mut options = OpenOptions::new();
    options.write(true).read(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(temp)?;
    file.lock()?;

    let mut w = BufWriter::new(&file);
    w.write_all(MAGIC)?;
    let mut head = vec![base.bom as u8, base.path.is_some() as u8, base.text.is_some() as u8];
    head.extend(identity_bytes(base.disk));
    head.extend(base.path.as_deref().map(path_bytes).unwrap_or_default());
    write_record(&mut w, HEAD, head.len(), |w| w.write_all(&head))?;
    if let Some(text) = &base.text {
        write_record(&mut w, BASE, text.len(), |w| write_text(w, text))?;
    }
    for changes in edits {
        write_edit(&mut w, changes)?;
    }
    w.flush()?;
    drop(w);
    file.sync_all()?;
    let end = (&file).stream_position()?;
    Ok((file, end))
}

fn write_edit(w: &mut impl Write, changes: &[Change]) -> io::Result<()> {
    let len = changes.iter().map(|c| 24 + c.inserted.len()).sum();
    write_record(w, EDIT, len, |w| {
        for c in changes {
            for n in [c.start, c.removed.len(), c.inserted.len()] {
                w.write_all(&(n as u64).to_le_bytes())?;
            }
            write_text(w, &c.inserted)?;
        }
        Ok(())
    })
}

fn write_text(w: &mut dyn Write, text: &Text) -> io::Result<()> {
    text.read(0..text.len(), |part| w.write_all(part).map_err(Error::Io)).map_err(|e| match e {
        Error::Io(e) => e,
        e => io::Error::other(e),
    })
}

/// A record is its kind, body length, body, and a checksum of all three.
fn write_record(
    w: &mut impl Write,
    kind: u8,
    len: usize,
    body: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    let mut hashing = Hashing { inner: &mut *w, hash: crc32fast::Hasher::new() };
    hashing.write_all(&[kind])?;
    hashing.write_all(&(len as u64).to_le_bytes())?;
    body(&mut hashing)?;
    let crc = hashing.hash.finalize();
    w.write_all(&crc.to_le_bytes())
}

/// Computes a checksum of everything written through it.
pub(crate) struct Hashing<W> {
    pub inner: W,
    pub hash: crc32fast::Hasher,
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(bytes)?;
        self.hash.update(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn identity_bytes(identity: Option<Identity>) -> Vec<u8> {
    let mut out = vec![identity.is_some() as u8];
    let Identity { len, crc } = identity.unwrap_or(Identity { len: 0, crc: 0 });
    out.extend(len.to_le_bytes());
    out.extend(crc.to_le_bytes());
    out
}

#[cfg(unix)]
fn path_bytes(path: &Path) -> Vec<u8> {
    std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec()
}

#[cfg(unix)]
fn path_from(bytes: &[u8]) -> PathBuf {
    <OsString as std::os::unix::ffi::OsStringExt>::from_vec(bytes.to_vec()).into()
}

#[cfg(windows)]
fn path_bytes(path: &Path) -> Vec<u8> {
    std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).flat_map(u16::to_le_bytes).collect()
}

#[cfg(windows)]
fn path_from(bytes: &[u8]) -> PathBuf {
    let wide: Vec<u16> = bytes.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
    <OsString as std::os::windows::ffi::OsStringExt>::from_wide(&wide).into()
}

pub(crate) enum Record {
    /// Start, removed length and inserted bytes of each change.
    Edit(Vec<(usize, usize, Vec<u8>)>),
    Intent(Identity),
}

pub(crate) struct Head {
    pub path: Option<PathBuf>,
    pub bom: bool,
    pub disk: Option<Identity>,
    embedded: bool,
}

/// Reads a journal up to the first incomplete or damaged record, which is where the
/// crash happened.
pub(crate) struct Reader<'a> {
    file: io::BufReader<&'a mut File>,
    left: u64,
}

impl<'a> Reader<'a> {
    pub fn new(file: &'a mut File) -> Result<Self> {
        file.seek(SeekFrom::Start(0))?;
        let left = file.metadata()?.len();
        let mut reader = Self { file: io::BufReader::new(file), left };
        match reader.take(8)? {
            Some(magic) if magic == MAGIC => Ok(reader),
            _ => Err(Error::BadJournal),
        }
    }

    fn take(&mut self, len: u64) -> Result<Option<Vec<u8>>> {
        if len > self.left {
            return Ok(None);
        }
        let mut out = vec![0; len as usize];
        self.file.read_exact(&mut out)?;
        self.left -= len;
        Ok(Some(out))
    }

    fn record(&mut self) -> Result<Option<(u8, Vec<u8>)>> {
        let Some(start) = self.take(9)? else { return Ok(None) };
        let len = u64::from_le_bytes(start[1..].try_into().expect("8 bytes"));
        let Some(body) = self.take(len)? else { return Ok(None) };
        let Some(crc) = self.take(4)? else { return Ok(None) };
        let mut hash = crc32fast::Hasher::new();
        hash.update(&start);
        hash.update(&body);
        let good = hash.finalize().to_le_bytes() == crc[..];
        Ok(good.then_some((start[0], body)))
    }

    pub fn head(&mut self) -> Result<Head> {
        match self.record()? {
            Some((HEAD, body)) if body.len() >= 16 => Ok(Head {
                bom: body[0] != 0,
                path: (body[1] != 0).then(|| path_from(&body[16..])),
                embedded: body[2] != 0,
                disk: read_identity(&body[3..16]),
            }),
            _ => Err(Error::BadJournal),
        }
    }

    pub fn base(&mut self, head: &Head) -> Result<Option<Text>> {
        if !head.embedded {
            return Ok(None);
        }
        match self.record()? {
            Some((BASE, body)) => Ok(Some(Text::from_bytes(&body))),
            _ => Err(Error::BadJournal),
        }
    }

    pub fn records(&mut self) -> Result<Vec<Record>> {
        let mut out = Vec::new();
        while let Some((kind, body)) = self.record()? {
            let record = match kind {
                EDIT => read_edit(&body).map(Record::Edit),
                INTENT if body.len() == 13 => read_identity(&body).map(Record::Intent),
                _ => None,
            };
            // The checksum was right, so this is not a torn write.
            out.push(record.ok_or(Error::BadJournal)?);
        }
        Ok(out)
    }
}

fn read_identity(body: &[u8]) -> Option<Identity> {
    let len = u64::from_le_bytes(body[1..9].try_into().ok()?);
    let crc = u32::from_le_bytes(body[9..13].try_into().ok()?);
    (body[0] != 0).then_some(Identity { len, crc })
}

fn read_edit(mut body: &[u8]) -> Option<Vec<(usize, usize, Vec<u8>)>> {
    let mut out = Vec::new();
    while !body.is_empty() {
        let mut numbers = [0; 3];
        for n in &mut numbers {
            let (first, rest) = body.split_first_chunk::<8>()?;
            *n = usize::try_from(u64::from_le_bytes(*first)).ok()?;
            body = rest;
        }
        let [start, removed, inserted] = numbers;
        let (text, rest) = body.split_at_checked(inserted)?;
        out.push((start, removed, text.to_vec()));
        body = rest;
    }
    Some(out)
}
