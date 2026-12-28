use crate::proto::*;
use std::{io::Write, process::{Child, Command, Stdio}, sync::mpsc::{self, RecvTimeoutError, Sender}, time::{Duration, Instant}};

enum Net { Up(Sender<ToAgent>), Msg(ToClient), Lost, Resumed }

struct Link { id: u32, ssh: Child, tx: Sender<ToAgent>, began: Instant }

impl Drop for Link {
    fn drop(&mut self) { let _ = self.ssh.kill(); let _ = self.ssh.wait(); }
}

/// Start one ssh. Everything it says, and its end (None), goes to `ev`.
fn dial(cmd: &[String], id: u32, session: u64, epoch: u64, ev: Sender<(u32, Option<ToClient>)>) -> Link {
    let mut ssh = Command::new(&cmd[0]).args(&cmd[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let (mut i, mut o) = (ssh.stdin.take().unwrap(), ssh.stdout.take().unwrap());
    let (tx, rx) = mpsc::channel::<ToAgent>();
    std::thread::spawn(move || {
        while let Ok(m) = recv::<ToClient>(&mut o) { if ev.send((id, Some(m))).is_err() { return; } }
        let _ = ev.send((id, None));
    });
    std::thread::spawn(move || {
        if send(&mut i, &ToAgent::Hello { session, epoch }).is_err() { return; }
        loop {
            let m = match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => ToAgent::Ping,
                Err(_) => return,
            };
            if send(&mut i, &m).is_err() { return; }
        }
    });
    Link { id, ssh, tx, began: Instant::now() }
}

/// Looks after the connection on its own thread. The typing loop never touches the network.
///
/// After 1.5 s of silence the link counts as lost. It is kept, because it may recover by
/// itself, while new attempts start every 400 ms. Whichever speaks first wins.
fn network(cmd: Vec<String>, session: u64, ui: Sender<Net>) {
    std::thread::spawn(move || {
        let (ev, rx) = mpsc::channel();
        let (mut next, mut epoch, mut lost, mut heard) = (1u32, 1u64, false, Instant::now());
        let mut active: Option<Link> = None;
        let mut tries = vec![dial(&cmd, 0, session, epoch, ev.clone())];
        loop {
            let got = rx.recv_timeout(Duration::from_millis(50)).ok();
            let from_active = got.as_ref().is_some_and(|(id, _)| active.as_ref().is_some_and(|l| l.id == *id));
            let ok = match got {
                Some((_, Some(m))) if from_active => {
                    heard = Instant::now();
                    if lost { lost = false; tries.clear(); let _ = ui.send(Net::Resumed); }
                    ui.send(Net::Msg(m)).is_ok()
                }
                Some((id, Some(m))) => match tries.iter().position(|l| l.id == id) {
                    Some(i) => {
                        let l = tries.swap_remove(i);
                        tries.clear();
                        (heard, lost) = (Instant::now(), false);
                        let _ = ui.send(Net::Up(l.tx.clone()));
                        active = Some(l);
                        ui.send(Net::Msg(m)).is_ok()
                    }
                    None => true,
                },
                Some((id, None)) => { if from_active { active = None; } tries.retain(|l| l.id != id); true }
                None => true,
            };
            if !ok { return; }
            let silent = active.is_some() && heard.elapsed() > Duration::from_millis(1500);
            if !lost && (silent || (active.is_none() && tries.is_empty())) {
                lost = true;
                epoch += 1;
                let _ = ui.send(Net::Lost);
            }
            if lost {
                tries.retain(|l| l.began.elapsed() < Duration::from_secs(8));
                if tries.len() < 8 && tries.last().is_none_or(|l| l.began.elapsed() > Duration::from_millis(400)) {
                    tries.push(dial(&cmd, next, session, epoch, ev.clone()));
                    next += 1;
                }
            }
        }
    });
}

fn stat(name: &str, v: &mut [f64]) -> String {
    if v.is_empty() { return format!("{name}: none"); }
    v.sort_by(|a, b| a.total_cmp(b));
    let p = |q: usize| v[(v.len() - 1) * q / 100];
    format!("{name}: median={:.3}ms p95={:.3}ms max={:.3}ms n={}", p(50), p(95), v[v.len() - 1], v.len())
}

struct Editor { text: ropey::Rope, pending: Vec<(Edit, Instant)>, seq: u64, cursor: usize, start: usize, typed: String, link: Option<Sender<ToAgent>>, down: bool }

impl Editor {
    fn edit(&mut self, at: usize, del: usize, ins: String) {
        self.text.remove(at..at + del);
        self.text.insert(at, &ins);
        self.seq += 1;
        let e = Edit { seq: self.seq, at, del, ins };
        if let Some(l) = &self.link { let _ = l.send(ToAgent::Edit(e.clone())); }
        self.pending.push((e, Instant::now()));
    }
}

/// client <keys> <bulk bytes> <window> <outage ms, 0 for none> <control file> <command...>
pub fn run(a: &[String]) {
    let n = |i: usize| a[i].parse::<usize>().unwrap();
    let (keys, bulk, window, outage) = (n(0), n(1), n(2), n(3) as u64);
    let session = std::process::id() as u64;
    let (tx, rx) = mpsc::channel();
    let t0 = Instant::now();
    network(a[5..].to_vec(), session, tx);
    let mut ed = Editor { text: document(), pending: vec![], seq: 0, cursor: 0, start: 0, typed: String::new(), link: None, down: false };
    let control = |s: &str| { std::fs::OpenOptions::new().append(true).open(&a[4]).unwrap().write_all(s.as_bytes()).unwrap() };
    // Wait for the first connection before typing.
    while ed.link.is_none() { if let Net::Up(l) = rx.recv().unwrap() { ed.link = Some(l); } }
    println!("first connection: {:.0}ms", t0.elapsed().as_secs_f64() * 1e3);

    let (mut typing, mut inbound, mut acks, mut completions) = (vec![], vec![], vec![], vec![]);
    let (mut asked, mut accepted, mut refused, mut marks_ok, mut marks_bad, mut segments_ok, mut segments_bad) = (vec![], 0, 0, 0, 0, 0, 0);
    let (mut received, mut cut, mut back, mut resent, mut offline, mut host_task, mut losses) = (0usize, None, None, 0, 0, 0, 0);
    let begin = Instant::now();
    let gap = Duration::from_millis(25);
    let (mut k, mut done_typing, mut last_typed, mut bulk_time) = (0usize, None, Instant::now(), None);
    let result = loop {
        let due = begin + gap * k as u32;
        if k < keys && Instant::now() >= due {
            if k == 40 && bulk > 0 { ed.link.as_ref().unwrap().send(ToAgent::Fetch { bytes: bulk, window }).unwrap(); }
            if k == 60 && outage > 0 { control("down\n"); cut = Some(Instant::now()); }
            if k % 80 == 0 {
                // Finish this piece of typing, check that nothing disturbed it, and move elsewhere.
                if k > 0 { if ed.text.slice(ed.start..ed.cursor) == ed.typed.as_str() { segments_ok += 1 } else { segments_bad += 1 } }
                let line = (k * 7919) % (ed.text.len_lines() - 2);
                ed.cursor = ed.text.line_to_char(line + 1) - 1;
                ed.start = ed.cursor;
                ed.typed.clear();
            }
            if k % 13 == 12 && !ed.typed.is_empty() {
                ed.cursor -= 1; ed.typed.pop(); let c = ed.cursor; ed.edit(c, 1, String::new());
            } else {
                let ch = if k % 9 == 8 { 'é' } else { (b'a' + (k % 26) as u8) as char };
                let c = ed.cursor; ed.edit(c, 0, ch.into()); ed.typed.push(ch); ed.cursor += 1;
            }
            // From when the key was due until the new text is ready to draw.
            typing.push((Instant::now() - due).as_secs_f64() * 1e3);
            if ed.down { offline += 1; }
            if k % 20 == 19 { if let Some(l) = &ed.link { let _ = l.send(ToAgent::Complete { id: asked.len() as u32, at: ed.cursor }); asked.push(Instant::now()); } }
            k += 1;
            last_typed = Instant::now();
            continue;
        }
        if let (Some(c), None, true) = (cut, back, outage > 0) {
            if c.elapsed() >= Duration::from_millis(outage) { control("up\n"); back = Some(Instant::now()); }
        }
        if k == keys && done_typing.is_none() && ed.pending.is_empty() && received >= bulk && (outage == 0 || back.is_some()) {
            if let Some(l) = &ed.link { let _ = l.send(ToAgent::Check); done_typing = Some(Instant::now()); }
        }
        if last_typed.elapsed() > Duration::from_secs(60) { break None; }
        let wait = if k < keys { due.saturating_duration_since(Instant::now()).min(Duration::from_millis(5)) } else { Duration::from_millis(5) };
        let Ok(m) = rx.recv_timeout(wait) else { continue };
        let t = Instant::now();
        match m {
            Net::Lost => { ed.down = true; losses += 1; done_typing = None; }
            Net::Resumed => {
                ed.down = false;
                if let Some(b) = back { println!("old connection recovered {:.0}ms after the network returned", b.elapsed().as_secs_f64() * 1e3); }
            }
            Net::Up(l) => { ed.link = Some(l); ed.down = false; }
            Net::Msg(ToClient::Welcome { applied, .. }) => {
                ed.pending.retain(|(e, _)| e.seq > applied);
                if losses > 0 {
                    resent += ed.pending.len();
                    for (e, _) in &ed.pending { let _ = ed.link.as_ref().unwrap().send(ToAgent::Edit(e.clone())); }
                    if let Some(b) = back { println!("new connection {:.0}ms after the network returned; {} edits resent", b.elapsed().as_secs_f64() * 1e3, ed.pending.len()); }
                }
            }
            Net::Msg(ToClient::Ack(s)) => {
                while ed.pending.first().is_some_and(|(e, _)| e.seq <= s) { acks.push(ed.pending.remove(0).1.elapsed().as_secs_f64() * 1e3); }
            }
            Net::Msg(ToClient::Marks { seq, at }) => for a in at {
                // Results describe older text; move them past what was typed since.
                let moved = ed.pending.iter().filter(|(e, _)| e.seq > seq).try_fold(a, |a, (e, _)| shift(a, 4, e));
                if let Some(a) = moved { if ed.text.slice(a..a + 4) == "MARK" { marks_ok += 1 } else { marks_bad += 1 } }
            },
            Net::Msg(ToClient::Proposal { seq, at, del, ins }) => {
                let moved = ed.pending.iter().filter(|(e, _)| e.seq > seq).try_fold(at, |a, (e, _)| shift(a, del, e));
                let line = ed.text.char_to_line(ed.cursor);
                // The person always wins on the line they are typing in.
                match moved.filter(|&p| p > ed.text.line_to_char(line + 1) - 1 || p + del < ed.text.line_to_char(line) + (del == 0) as usize) {
                    Some(p) => {
                        let size = ins.chars().count();
                        ed.edit(p, del, ins);
                        if p < ed.start { ed.start = ed.start + size - del; ed.cursor = ed.cursor + size - del; }
                        accepted += 1;
                    }
                    None => refused += 1,
                }
            }
            Net::Msg(ToClient::Completion { id, items }) => { assert_eq!(items.len(), 50); completions.push(asked[id as usize].elapsed().as_secs_f64() * 1e3); }
            Net::Msg(ToClient::Chunk(c)) => {
                received += c.len();
                if let Some(l) = &ed.link { let _ = l.send(ToAgent::Credit(c.len())); }
                if received >= bulk { bulk_time = Some(begin.elapsed()); }
            }
            Net::Msg(ToClient::Pong) => {}
            Net::Msg(ToClient::Checked { applied, hash: h, task: now }) => {
                host_task = now;
                // Late suggestions may have added edits after the check was sent.
                if applied == ed.seq { break Some(h == hash(&ed.text)); }
                done_typing = None;
            }
        }
        inbound.push(t.elapsed().as_secs_f64() * 1e3);
    };
    println!("{}", stat("typing (key due to text ready)", &mut typing));
    println!("{}", stat("round trip (key to host and back)", &mut acks));
    println!("{}", stat("completion list", &mut completions));
    println!("{}", stat("handling one message", &mut inbound));
    println!("tool edits: applied={accepted} refused={refused}; marker positions: right={marks_ok} wrong={marks_bad}; typed pieces: intact={segments_ok} damaged={segments_bad}");
    if bulk > 0 { println!("background transfer: {:.1}MB done {:.1}s after start", received as f64 / 1e6, bulk_time.map_or(-1.0, |t| t.as_secs_f64())); }
    if outage > 0 { println!("outage {outage}ms: keys typed while disconnected={offline} connections lost={losses} edits resent={resent} host task ran without a break={}", host_task * 100 + 500 >= begin.elapsed().as_millis() as u64); }
    println!("both copies identical: {}", match result { Some(true) => "yes", Some(false) => "NO", None => "TIMED OUT" });
    std::process::exit(if result == Some(true) { 0 } else { 1 });
}
