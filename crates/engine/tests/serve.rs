mod common;

use common::Project;
use editor_engine::{
    Code, Engine, Error, Handler, Name, Part, Reply, Request, SchemaResponse, serve, serve_with,
};
use serde_json::{Value, json};
use std::{
    io::{self, BufReader, Read, Write},
    ops::ControlFlow,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

/// The input of a server, fed from the test.
struct Feed(mpsc::Receiver<Vec<u8>>, io::Cursor<Vec<u8>>);

impl Read for Feed {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            let n = self.1.read(out)?;
            if n > 0 {
                return Ok(n);
            }
            let Ok(more) = self.0.recv() else { return Ok(0) };
            self.1 = io::Cursor::new(more);
        }
    }
}

/// Its output. Each write waits until the test takes it, like a full pipe.
struct Slow(mpsc::SyncSender<Vec<u8>>);

impl Write for Slow {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.send(bytes.to_vec()).map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Client {
    send: Option<mpsc::Sender<Vec<u8>>>,
    lines: mpsc::Receiver<Vec<u8>>,
    server: Option<thread::JoinHandle<io::Result<()>>>,
}

impl Client {
    fn new(handler: Box<Handler<'static>>) -> Self {
        let (send, feed) = mpsc::channel();
        let (output, lines) = mpsc::sync_channel(0);
        let server = thread::spawn(move || {
            serve_with(&*handler, BufReader::new(Feed(feed, io::Cursor::new(Vec::new()))), Slow(output))
        });
        Self { send: Some(send), lines, server: Some(server) }
    }

    fn send(&self, message: Value) {
        self.send.as_ref().unwrap().send(format!("{message}\n").into_bytes()).unwrap();
    }

    fn next(&self) -> Value {
        let line = self.lines.recv_timeout(Duration::from_secs(20)).expect("a line");
        assert_eq!(line.last(), Some(&b'\n'));
        serde_json::from_slice(&line).unwrap()
    }

    /// Closes the input and waits for the server to leave.
    fn finish(mut self) -> Vec<Value> {
        self.send = None;
        let mut rest = Vec::new();
        while let Ok(line) = self.lines.recv_timeout(Duration::from_secs(20)) {
            rest.push(serde_json::from_slice(&line).unwrap());
        }
        self.server.take().unwrap().join().unwrap().unwrap();
        rest
    }
}

fn small() -> Reply {
    Reply::Schema(SchemaResponse { schema: json!(1) })
}

/// `list` gives 1 KB parts for ever and counts them; `find` panics; others are quick.
fn handler(made: Arc<AtomicUsize>) -> Box<Handler<'static>> {
    Box::new(move |request, _, on| match request {
        Request::List(_) => loop {
            let files = vec![Name("x".repeat(1024).into())];
            made.fetch_add(1, Ordering::SeqCst);
            if on(Part::Files { files }) == ControlFlow::Break(()) {
                return Err(Error::new(Code::Cancelled));
            }
        },
        Request::Find(_) => panic!("a fault in one request"),
        _ => Ok(small()),
    })
}

#[test]
fn a_slow_reader_stops_the_work_and_small_answers_go_first() {
    let made = Arc::new(AtomicUsize::new(0));
    let client = Client::new(handler(made.clone()));
    client.send(json!({"id": "bulk", "command": "list"}));
    thread::sleep(Duration::from_millis(300));
    let waiting = made.load(Ordering::SeqCst);
    // Only what fits in the queue is made while nothing is read.
    assert!((200..300).contains(&waiting), "{waiting} parts were made");
    client.send(json!({"id": 2, "command": "settings.schema"}));
    thread::sleep(Duration::from_millis(200));
    // One part may already be on its way; the small answer is next.
    let (first, second) = (client.next(), client.next());
    assert!(first["id"] == 2 || second["id"] == 2, "{first} {second}");
    client.send(json!({"id": 3, "command": "cancel", "params": {"target": "bulk"}}));
    let mut ends = Vec::new();
    while ends.len() < 2 {
        let line = client.next();
        if line.get("ok").is_some() {
            ends.push(line);
        }
    }
    let of = |id: Value| ends.iter().find(|l| l["id"] == id).unwrap();
    assert_eq!(of(json!(3))["result"], json!({"cancelled": true}));
    assert_eq!(of(json!("bulk"))["error"]["code"], "cancelled");
    // Nothing follows the reply.
    assert_eq!(client.finish(), Vec::<Value>::new());
}

#[test]
fn a_panic_ends_only_its_request() {
    let client = Client::new(handler(Arc::default()));
    for id in 0..5 {
        client.send(json!({"id": id, "command": "find"}));
        assert_eq!(client.next()["error"]["code"], "internal");
        client.send(json!({"id": id, "command": "settings.schema"}));
        assert_eq!(client.next()["ok"], true);
    }
    client.finish();
}

#[test]
fn a_reader_that_goes_away_ends_the_server() {
    let made = Arc::new(AtomicUsize::new(0));
    let mut client = Client::new(handler(made.clone()));
    client.send(json!({"id": 1, "command": "list"}));
    client.next();
    let (_, lines) = mpsc::sync_channel(0);
    drop(std::mem::replace(&mut client.lines, lines));
    client.send = None;
    client.server.take().unwrap().join().unwrap().unwrap_err();
}

#[test]
fn too_many_waiting_requests_are_refused() {
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    let inner = gate.clone();
    let client = Client::new(Box::new(move |_, _, _| {
        drop(inner.lock());
        Ok(small())
    }));
    for id in 0..40 {
        client.send(json!({"id": id, "command": "settings.schema"}));
    }
    let refused = client.next();
    assert_eq!(refused["error"]["code"], "busy", "{refused}");
    client.send(json!({"id": 0, "command": "settings.schema"}));
    let mut lines = Vec::new();
    while !lines.iter().any(|l: &Value| l["error"]["code"] == "bad_request") {
        lines.push(client.next());
    }
    drop(held);
    lines.extend(client.finish());
    lines.push(refused);
    let count = |ok: bool| lines.iter().filter(|l| l["ok"] == ok).count();
    // All forty are answered, and the one with an id still in use.
    assert_eq!(count(true) + count(false), 41);
    assert!(count(true) >= 32);
}

/// Feeds `input` to a real engine and returns every line of the output.
fn answers(engine: &Engine, input: &[u8]) -> Vec<Value> {
    let mut output = Vec::new();
    serve(engine, input, &mut output).unwrap();
    let lines = output.split(|&b| b == b'\n').filter(|l| !l.is_empty());
    lines.map(|l| serde_json::from_slice(l).unwrap()).collect()
}

#[test]
fn bad_input_is_answered_and_the_next_request_still_works() {
    let project = Project::new();
    let engine = Engine::new(project.config()).unwrap();
    let mut input = Vec::new();
    let bad: [&[u8]; 14] = [
        b"nonsense",
        b"[1]",
        b"\"text\"",
        b"{}",
        b"{\"command\":\"read\"}",
        b"{\"id\":{},\"command\":\"read\"}",
        b"{\"id\":1,\"command\":\"format_disk\"}",
        b"{\"id\":1,\"command\":\"read\",\"params\":{\"path\":5}}",
        b"{\"id\":1,\"command\":\"read\",\"params\":{\"path\":\"a\",\"allow_secrets\":true}}",
        b"{\"id\":1,\"command\":\"search\",\"params\":{\"pattern\":\"a\",\"fodler\":\"src\"}}",
        b"{\"id\":1,\"command\":\"read\",\"extra\":1}",
        b"{\"id\":1,\"command\":\"cancel\"}",
        b"\xff\xfe\0",
        &[b'['; 100_000],
    ];
    for line in bad {
        input.extend_from_slice(line);
        input.push(b'\n');
    }
    // A huge line is skipped, not kept.
    input.extend(std::iter::repeat_n(b'a', 20 << 20));
    input.extend_from_slice(b"\n\n\r\n{\"id\":9,\"command\":\"read\",\"params\":{\"path\":\"src/b.rs\"}}");
    let out = answers(&engine, &input);
    assert_eq!(out.len(), bad.len() + 2, "{out:?}");
    let good = out.iter().find(|l| l["id"] == 9).unwrap();
    assert_eq!(good["result"]["content"], "// one\n");
    assert_eq!(out.iter().filter(|l| l["error"]["code"] == "bad_request").count(), bad.len());
    assert!(out.iter().any(|l| l["error"]["code"] == "too_large"));
    assert!(out.iter().all(|l| l["v"] == 1));
}

#[test]
fn parts_come_before_the_reply_and_several_requests_run_together() {
    let project = Project::new();
    for n in 0..300 {
        project.write(&format!("src/f{n}.txt"), "needle\n");
    }
    let engine = Engine::new(project.config()).unwrap();
    let requests = [
        json!({"id": 1, "command": "search", "params": {"pattern": "needle"}}),
        json!({"id": 2, "command": "list"}),
        json!({"id": 3, "command": "read", "params": {"path": "src/a.rs"}}),
    ];
    let input: String = requests.iter().map(|r| format!("{r}\n")).collect();
    let out = answers(&engine, input.as_bytes());
    for (id, field, count) in [(1, "matches", 300), (2, "files", 303)] {
        let mine: Vec<&Value> = out.iter().filter(|l| l["id"] == id).collect();
        let (last, parts) = mine.split_last().unwrap();
        assert_eq!(last["ok"], true);
        assert_eq!(last["result"][field], json!([]));
        let got: usize = parts.iter().map(|p| p["part"][field].as_array().unwrap().len()).sum();
        assert_eq!((got, last["result"]["count"].as_u64().unwrap()), (count, count as u64));
    }
}

#[test]
fn cancelling_stops_a_real_search() {
    let project = Project::new();
    let line = "needle and more text to fill the line out\n".repeat(100);
    for n in 0..2000 {
        project.write(&format!("src/f{n}.txt"), &line);
    }
    let engine = Arc::new(Engine::new(project.config()).unwrap());
    let client = Client::new(Box::new(move |request, cancel, on| engine.run(request, cancel, on)));
    let search = json!({"pattern": "needle", "limit": 100_000});
    client.send(json!({"id": 1, "command": "search", "params": search}));
    assert_eq!(client.next()["id"], 1);
    client.send(json!({"id": 2, "command": "cancel", "params": {"target": 1}}));
    let mut parts = 0;
    let end = loop {
        let line = client.next();
        match line["id"].as_i64() {
            Some(1) if line.get("ok").is_some() => break line,
            Some(1) => parts += 1,
            _ => {}
        }
    };
    assert_eq!(end["error"]["code"], "cancelled", "after {parts} parts: {end}");
    client.finish();
}
