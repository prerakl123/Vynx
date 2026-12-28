use crate::proto::*;
use std::{collections::{HashMap, VecDeque}, io, os::unix::net::{UnixListener, UnixStream}, process::{Command, Stdio},
    sync::{atomic::{AtomicU64, Ordering}, mpsc, Arc, Condvar, Mutex}, time::{Duration, Instant}};

/// Urgent messages always go before bulk data, and bulk data waits for the reader's credit.
#[derive(Default)]
struct Out { urgent: VecDeque<ToClient>, bulk: usize, credit: usize, closed: bool }
type Queue = Arc<(Mutex<Out>, Condvar)>;

fn writer(q: Queue, mut s: UnixStream) {
    loop {
        let msg = {
            let mut o = q.0.lock().unwrap();
            loop {
                if o.closed { return; }
                if let Some(m) = o.urgent.pop_front() { break m; }
                let n = o.bulk.min(o.credit).min(16 * 1024);
                if n > 0 { o.bulk -= n; o.credit -= n; break ToClient::Chunk(vec![b'x'; n]); }
                o = q.1.wait(o).unwrap();
            }
        };
        if send(&mut s, &msg).is_err() { return; }
    }
}

struct Session { text: ropey::Rope, applied: u64, rng: u64, task: Arc<AtomicU64> }

/// Stands in for a build or test run that must survive a lost connection.
fn background() -> Arc<AtomicU64> {
    let n = Arc::new(AtomicU64::new(0));
    let m = n.clone();
    std::thread::spawn(move || loop { std::thread::sleep(Duration::from_millis(100)); m.fetch_add(1, Ordering::Relaxed); });
    n
}

pub fn serve(path: &str) {
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).unwrap();
    let (tx, rx) = mpsc::channel::<(u32, Option<UnixStream>, Option<ToAgent>)>();
    std::thread::spawn(move || for (n, s) in listener.incoming().flatten().enumerate() {
        let (tx, mut r) = (tx.clone(), s.try_clone().unwrap());
        let _ = tx.send((n as u32, Some(s), None));
        std::thread::spawn(move || while let Ok(m) = recv(&mut r) {
            if tx.send((n as u32, None, Some(m))).is_err() { break; }
        });
    });
    let mut sessions: HashMap<u64, Session> = HashMap::new();
    let mut waiting: HashMap<u32, UnixStream> = HashMap::new();
    // Connection number, session, epoch, its outgoing messages, its socket.
    let mut live: Option<(u32, u64, u64, Queue, UnixStream)> = None;
    for (n, stream, msg) in rx {
        if let Some(s) = stream { waiting.insert(n, s); continue; }
        let msg = msg.unwrap();
        if let ToAgent::Hello { session, epoch } = msg {
            let Some(s) = waiting.remove(&n) else { continue };
            if live.as_ref().is_some_and(|l| l.1 == session && epoch <= l.2) {
                let _ = s.shutdown(std::net::Shutdown::Both);
                continue;
            }
            // The old connection may be a dead link that has not noticed yet.
            if let Some((_, _, _, q, old)) = live.take() {
                q.0.lock().unwrap().closed = true;
                q.1.notify_all();
                let _ = old.shutdown(std::net::Shutdown::Both);
            }
            let q = Queue::default();
            let (q2, s2) = (q.clone(), s.try_clone().unwrap());
            std::thread::spawn(move || writer(q2, s2));
            let d = sessions.entry(session).or_insert_with(|| Session { text: document(), applied: 0, rng: session | 1, task: background() });
            q.0.lock().unwrap().urgent.push_back(ToClient::Welcome { applied: d.applied });
            q.1.notify_all();
            live = Some((n, session, epoch, q, s));
            continue;
        }
        let Some((id, sid, _, q, _)) = live.as_mut() else { continue };
        if *id != n { continue; }
        let say = |m| { q.0.lock().unwrap().urgent.push_back(m); q.1.notify_all(); };
        let Some(s) = sessions.get_mut(sid) else { continue };
        match msg {
            ToAgent::Hello { .. } => {}
            ToAgent::Edit(e) => {
                // Edits resent after a reconnection may already be here.
                if e.seq != s.applied + 1 { continue; }
                s.text.remove(e.at..e.at + e.del);
                s.text.insert(e.at, &e.ins);
                s.applied = e.seq;
                say(ToClient::Ack(e.seq));
                if e.seq % 10 == 0 { say(ToClient::Marks { seq: e.seq, at: marks(&s.text) }); }
                if e.seq % 7 == 0 {
                    s.rng = s.rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let r = (s.rng >> 33) as usize;
                    let line = s.text.char_to_line(e.at);
                    let (at, del, ins) = match r % 4 {
                        // Aim at the line being typed, to test clashes.
                        0 => (e.at.saturating_sub(2), 2, String::new()),
                        1 => (s.text.line_to_char((line + 1).min(s.text.len_lines() - 1)), 0, "# note from a tool\n".into()),
                        2 => (s.text.line_to_char(line.saturating_sub(r / 4 % 300)), 0, "# note from a tool\n".into()),
                        _ => (s.text.line_to_char(r / 4 % (s.text.len_lines() - 2)), 1, "V".into()),
                    };
                    say(ToClient::Proposal { seq: e.seq, at, del, ins });
                }
            }
            ToAgent::Complete { id, at } => {
                let l = s.text.char_to_line(at.min(s.text.len_chars()));
                let items = (0..50).map(|i| s.text.line((l + i) % s.text.len_lines()).to_string()).collect();
                say(ToClient::Completion { id, items });
            }
            ToAgent::Fetch { bytes, window } => { let mut o = q.0.lock().unwrap(); o.bulk = bytes; o.credit = window; q.1.notify_all(); }
            ToAgent::Credit(n) => { q.0.lock().unwrap().credit += n; q.1.notify_all(); }
            ToAgent::Ping => say(ToClient::Pong),
            ToAgent::Check => say(ToClient::Checked { applied: s.applied, hash: hash(&s.text), task: s.task.load(Ordering::Relaxed) }),
        }
    }
}

pub fn attach(path: &str) {
    let s = UnixStream::connect(path).or_else(|_| {
        // Not running yet: start it on its own, so it outlives this connection.
        use std::os::unix::process::CommandExt;
        let mut c = Command::new(std::env::current_exe()?);
        c.args(["agent", path]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // SAFETY: setsid is safe to call between fork and exec.
        unsafe { c.pre_exec(|| { libc::setsid(); Ok(()) }) };
        c.spawn()?;
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            match UnixStream::connect(path) {
                Err(e) if Instant::now() > end => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
                ok => return ok,
            }
        }
    }).unwrap();
    let mut up = s.try_clone().unwrap();
    std::thread::spawn(move || { relay(0, &mut up); std::process::exit(0); });
    use std::os::fd::{AsRawFd, FromRawFd};
    // SAFETY: standard output stays open for the life of the program.
    let mut out = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(1) });
    relay(s.as_raw_fd(), &mut *out);
}

/// Pass bytes on as soon as they arrive. `io::copy` can hold small messages back here,
/// because it hands the copying to the kernel.
fn relay(from: i32, to: &mut impl io::Write) {
    let mut buf = [0u8; 32 * 1024];
    loop {
        // SAFETY: `buf` is valid for its whole length and `from` stays open.
        let n = unsafe { libc::read(from, buf.as_mut_ptr() as _, buf.len()) };
        if n <= 0 || to.write_all(&buf[..n as usize]).is_err() { return; }
    }
}
