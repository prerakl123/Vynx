//! Requests and replies over a pair of byte streams, one JSON message per line.
//!
//! ```text
//! > {"id":1,"command":"search","params":{"pattern":"todo"}}
//! > {"id":2,"command":"read","params":{"path":"a.rs"}}
//! > {"id":3,"command":"cancel","params":{"target":1}}
//! < {"v":1,"id":3,"ok":true,"result":{"cancelled":true}}
//! < {"v":1,"id":2,"ok":true,"result":{...}}
//! < {"v":1,"id":1,"ok":false,"error":{"code":"cancelled",...}}
//! ```
//!
//! Each request gets exactly one line with `ok`, after any lines with `part`.
//! Replies come in any order; `id`, a number or text of the sender's choice, says
//! whose they are. A line that cannot be read is answered with `"id":null`.
//! When the input ends, the requests already received are finished and `serve`
//! returns; when the output fails, they are cancelled.

use crate::{Cancel, Code, Engine, Error, Part, Reply, Request, Result, VERSION};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    io::{BufRead, Write},
    ops::ControlFlow,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    time::Duration,
};

/// Longest line accepted.
pub const MAX_LINE: usize = 8 << 20;
/// Bytes of requests that may wait to be done.
const MAX_WAITING: usize = 16 << 20;
/// Requests of one kind that may wait.
const QUEUE: usize = 32;
/// Threads for quick requests, and as many for long ones.
const WORKERS: usize = 2;
/// Bulk output that may wait for the reader (D-044).
const BULK: usize = 256 * 1024;
/// Small answers that may wait.
const URGENT: usize = 1 << 20;
/// A larger reply counts as bulk.
const SMALL: usize = 64 * 1024;

/// What does the requests; [`serve`] uses [`Engine::run`].
pub type Handler<'a> =
    dyn Fn(&Request, &Cancel, &mut dyn FnMut(Part) -> ControlFlow<()>) -> Result<Reply> + Send + Sync + 'a;

/// Serves until the input ends.
pub fn serve(engine: &Engine, input: impl BufRead, output: impl Write + Send) -> std::io::Result<()> {
    serve_with(&|request, cancel, on| engine.run(request, cancel, on), input, output)
}

#[derive(Default)]
struct Queues {
    urgent: VecDeque<Vec<u8>>,
    urgent_bytes: usize,
    bulk: VecDeque<Vec<u8>>,
    bulk_bytes: usize,
    /// No more will be added.
    closed: bool,
    /// The reader of the output is gone.
    broken: bool,
}

#[derive(Default)]
struct Shared {
    queues: Mutex<Queues>,
    changed: Condvar,
    /// Requests not yet answered.
    active: Mutex<HashMap<String, Cancel>>,
    waiting: AtomicUsize,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn line(id: &Value, mut message: Value) -> Vec<u8> {
    message["v"] = json!(VERSION);
    message["id"] = id.clone();
    let mut bytes = serde_json::to_vec(&message).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

fn answer(id: &Value, result: &Result<impl Serialize>) -> Vec<u8> {
    line(
        id,
        match result {
            Ok(reply) => json!({"ok": true, "result": reply}),
            Err(error) => json!({"ok": false, "error": error}),
        },
    )
}

impl Shared {
    /// Queues a line, waiting while the reader is behind. A cancelled request
    /// stops waiting to add a part.
    fn send(&self, bytes: Vec<u8>, bulk: bool, cancel: Option<&Cancel>) -> bool {
        let mut queues = lock(&self.queues);
        loop {
            if queues.broken || cancel.is_some_and(Cancel::is_cancelled) {
                return false;
            }
            let (waiting, most) =
                if bulk { (queues.bulk_bytes, BULK) } else { (queues.urgent_bytes, URGENT) };
            // One line of any size may wait, or it would never be sent.
            if waiting == 0 || waiting + bytes.len() <= most {
                break;
            }
            // The timeout is only for a cancel that arrives between check and wait.
            queues = self
                .changed
                .wait_timeout(queues, Duration::from_millis(100))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if bulk {
            queues.bulk_bytes += bytes.len();
            queues.bulk.push_back(bytes);
        } else {
            queues.urgent_bytes += bytes.len();
            queues.urgent.push_back(bytes);
        }
        self.changed.notify_all();
        true
    }

    fn cancel_all(&self) {
        lock(&self.active).values().for_each(Cancel::cancel);
    }

    /// Writes what is queued, small answers first.
    fn write(&self, mut output: impl Write) -> std::io::Result<()> {
        loop {
            let next = {
                let mut queues = lock(&self.queues);
                loop {
                    if let Some(bytes) = queues.urgent.pop_front() {
                        queues.urgent_bytes -= bytes.len();
                        break Some(bytes);
                    }
                    if let Some(bytes) = queues.bulk.pop_front() {
                        queues.bulk_bytes -= bytes.len();
                        break Some(bytes);
                    }
                    if queues.closed {
                        break None;
                    }
                    queues = self.changed.wait(queues).unwrap_or_else(PoisonError::into_inner);
                }
            };
            self.changed.notify_all();
            let Some(bytes) = next else { return Ok(()) };
            if let Err(e) = output.write_all(&bytes).and_then(|()| output.flush()) {
                lock(&self.queues).broken = true;
                self.cancel_all();
                self.changed.notify_all();
                return Err(e);
            }
        }
    }
}

struct Job {
    id: Value,
    request: Request,
    cancel: Cancel,
    size: usize,
}

fn work(shared: &Shared, handler: &Handler, jobs: &Mutex<Receiver<Job>>) {
    loop {
        // The lock is only held while waiting for the next job.
        let Ok(job) = lock(jobs).recv() else { return };
        shared.waiting.fetch_sub(job.size, Ordering::Relaxed);
        let Job { id, request, cancel, .. } = job;
        let mut parts = false;
        let result = catch_unwind(AssertUnwindSafe(|| {
            handler(&request, &cancel, &mut |part| {
                parts = true;
                let bytes = line(&id, json!({"part": part}));
                if shared.send(bytes, true, Some(&cancel)) {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            })
        }));
        let result = result.unwrap_or_else(|_| Err(Error::new(Code::Internal)));
        let bytes = answer(&id, &result);
        // After parts, the reply must not overtake them.
        let bulk = parts || bytes.len() > SMALL;
        // Free before sending, so the id can be used again once the reply is seen.
        lock(&shared.active).remove(&id.to_string());
        shared.send(bytes, bulk, None);
    }
}

/// The next line without its ending, `Err` for one that is too long (and skipped).
fn next_line(input: &mut impl BufRead) -> std::io::Result<Option<std::result::Result<Vec<u8>, ()>>> {
    let (mut line, mut long) = (Vec::new(), false);
    loop {
        let available = match input.fill_buf() {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        if available.is_empty() {
            return Ok((long || !line.is_empty()).then_some(if long { Err(()) } else { Ok(line) }));
        }
        let newline = memchr::memchr(b'\n', available);
        let take = newline.unwrap_or(available.len());
        long |= line.len() + take > MAX_LINE;
        if long {
            line = Vec::new();
        } else {
            line.extend_from_slice(&available[..take]);
        }
        input.consume(take + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(Some(if long { Err(()) } else { Ok(line) }));
        }
    }
}

/// The id of a message and what it asks, or what is wrong with it.
fn parse(bytes: &[u8]) -> (Value, Result<Value>) {
    let bad = |why: String| Error::new(Code::BadRequest).message(why);
    let mut message: Value = match serde_json::from_slice(bytes) {
        Ok(message) => message,
        Err(e) => return (Value::Null, Err(bad(e.to_string()))),
    };
    let Some(map) = message.as_object_mut() else {
        return (Value::Null, Err(bad("a request is an object".into())));
    };
    let id = map.remove("id").unwrap_or_default();
    if !(id.is_number() || id.as_str().is_some_and(|s| s.len() <= 256)) {
        return (Value::Null, Err(bad("`id` must be a number or a short text".into())));
    }
    if let Some(other) = map.keys().find(|k| !matches!(k.as_str(), "command" | "params")) {
        let why = format!("unknown field `{other}`");
        return (id, Err(bad(why)));
    }
    map.entry("params").or_insert_with(|| json!({}));
    (id, Ok(message))
}

/// The typed request. A misspelt field must not be quietly ignored, and serde
/// cannot refuse one where fields are shared between requests.
fn request(message: Value) -> Result<Request> {
    let bad = |why: String| Error::new(Code::BadRequest).message(why);
    let given = message["params"].as_object().map(|p| p.keys().cloned().collect::<Vec<_>>());
    let request: Request = serde_json::from_value(message).map_err(|e| bad(e.to_string()))?;
    let known = serde_json::to_value(&request).map_err(|e| bad(e.to_string()))?;
    match given.into_iter().flatten().find(|k| known["params"].get(k).is_none()) {
        Some(unknown) => Err(bad(format!("unknown field `{unknown}`"))),
        None => Ok(request),
    }
}

fn accept(shared: &Shared, bytes: &[u8], quick: &SyncSender<Job>, long: &SyncSender<Job>) {
    let (id, message) = parse(bytes);
    let refuse = |error: Error| {
        shared.send(answer(&id, &Err::<(), _>(error)), false, None);
    };
    let message = match message {
        Ok(message) => message,
        Err(error) => return refuse(error),
    };
    let bad = |why: &str| Error::new(Code::BadRequest).message(why);
    if message["command"] == "cancel" {
        let Some(target) = message["params"].get("target") else {
            return refuse(bad("`cancel` needs a `target`"));
        };
        let found = lock(&shared.active).get(&target.to_string()).map(Cancel::cancel).is_some();
        shared.changed.notify_all();
        shared.send(answer(&id, &Ok(json!({"cancelled": found}))), false, None);
        return;
    }
    let request = match request(message) {
        Ok(request) => request,
        Err(error) => return refuse(error),
    };
    let cancel = Cancel::default();
    let key = id.to_string();
    {
        let mut active = lock(&shared.active);
        if active.contains_key(&key) {
            drop(active);
            return refuse(bad("this id is still in use"));
        }
        active.insert(key.clone(), cancel.clone());
    }
    let queue = if request.is_bulk() { long } else { quick };
    let size = bytes.len();
    let full = shared.waiting.fetch_add(size, Ordering::Relaxed) + size > MAX_WAITING;
    let job = Job { id: id.clone(), request, cancel, size };
    let sent = !full && !matches!(queue.try_send(job), Err(TrySendError::Full(_)));
    if !sent {
        shared.waiting.fetch_sub(size, Ordering::Relaxed);
        lock(&shared.active).remove(&key);
        refuse(Error::new(Code::Busy));
    }
}

/// [`serve`] with the requests done by `handler`.
pub fn serve_with(
    handler: &Handler,
    mut input: impl BufRead,
    output: impl Write + Send,
) -> std::io::Result<()> {
    let shared = &Shared::default();
    let (quick, quick_jobs) = mpsc::sync_channel::<Job>(QUEUE);
    let (long, long_jobs) = mpsc::sync_channel::<Job>(QUEUE);
    let (quick_jobs, long_jobs) = (&Mutex::new(quick_jobs), &Mutex::new(long_jobs));
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || shared.write(output));
        let workers: Vec<_> = [quick_jobs, long_jobs]
            .into_iter()
            .flat_map(|jobs| (0..WORKERS).map(move |_| jobs))
            .map(|jobs| scope.spawn(move || work(shared, handler, jobs)))
            .collect();
        let read = loop {
            if lock(&shared.queues).broken {
                break Ok(());
            }
            match next_line(&mut input) {
                Err(e) => {
                    shared.cancel_all();
                    break Err(e);
                }
                Ok(None) => break Ok(()),
                Ok(Some(Err(()))) => {
                    let error = Error::new(Code::TooLarge).with("limit", MAX_LINE);
                    shared.send(answer(&Value::Null, &Err::<(), _>(error)), false, None);
                }
                Ok(Some(Ok(bytes))) => {
                    if !bytes.trim_ascii().is_empty() {
                        accept(shared, &bytes, &quick, &long);
                    }
                }
            }
        };
        drop((quick, long));
        for worker in workers {
            let _ = worker.join();
        }
        lock(&shared.queues).closed = true;
        shared.changed.notify_all();
        let written = writer.join().unwrap_or(Ok(()));
        read.and(written)
    })
}
