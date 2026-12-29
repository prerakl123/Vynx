//! Real programs in pseudo-terminals. Nothing here reads shell start-up files.

use editor_terminal::*;
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

/// Generous, for loaded build machines. Passing tests never wait this long.
const LIMIT: Duration = Duration::from_secs(60);

struct Session {
    terminal: Terminal,
    woken: Receiver<()>,
    snapshot: Snapshot,
    events: Vec<Event>,
    _home: tempfile::TempDir,
}

fn shell(script: &str) -> CommandLine {
    if cfg!(windows) {
        CommandLine::new("cmd", ["/d", "/c", script])
    } else {
        CommandLine::new("/bin/sh", ["-c", script])
    }
}

fn start_with(command: CommandLine, change: impl FnOnce(&mut Options)) -> Session {
    let home = tempfile::tempdir().unwrap();
    let mut options = Options {
        command: Some(command),
        env: ["HOME", "USERPROFILE"].map(|n| (n.into(), home.path().into())).into(),
        ..Default::default()
    };
    change(&mut options);
    let (sender, woken) = mpsc::channel();
    let terminal = Terminal::spawn(options, move || {
        let _ = sender.send(());
    })
    .unwrap();
    Session { terminal, woken, snapshot: Snapshot::default(), events: Vec::new(), _home: home }
}

fn start(script: &str) -> Session {
    start_with(shell(script), |_| {})
}

impl Session {
    /// Waits on wake-ups until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + LIMIT;
        loop {
            self.events.extend(self.terminal.update(&mut self.snapshot));
            if done(self) {
                return;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(self.woken.recv_timeout(left).is_ok(), "no {what}: {:?} {:?}", self.text(), self.events);
        }
    }

    fn text(&self) -> String {
        (0..self.snapshot.rows).map(|r| self.snapshot.row_text(r) + "\n").collect()
    }

    fn expect(&mut self, wanted: &str) {
        self.until(wanted, |s| s.text().contains(wanted));
    }

    fn exit(&mut self) -> Exit {
        self.until("exit", |s| s.events.iter().any(|e| matches!(e, Event::Exited(_))));
        let exit = self.events.iter().find_map(|e| match e {
            Event::Exited(exit) => Some(*exit),
            _ => None,
        });
        exit.unwrap()
    }

    fn close(self) {
        assert!(self.terminal.close().wait(LIMIT));
    }
}

#[test]
fn output_and_exit_status() {
    let mut s = start(if cfg!(windows) { "echo hello& exit 3" } else { "echo hello; exit 3" });
    assert_eq!(s.exit(), Exit { code: Some(3), signal: None });
    // All output is there once the end is reported.
    assert!(s.text().contains("hello"), "{}", s.text());
    // Input after the end is ignored, not an error.
    s.terminal.send(b"late").unwrap();
    s.close();
}

#[test]
fn working_folder_environment_and_size() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("marker.txt"), "").unwrap();
    let script =
        if cfg!(windows) { "dir /b& echo %ADDED% %TERM%" } else { "ls; echo $ADDED $TERM; stty size" };
    let mut s = start_with(shell(script), |o| {
        o.working_folder = Some(folder.path().into());
        o.env.push(("ADDED".into(), "value".into()));
        o.size = Size::new(30, 90);
    });
    s.exit();
    assert!(s.text().contains("marker.txt") && s.text().contains("value xterm-256color"), "{}", s.text());
    if cfg!(unix) {
        assert!(s.text().contains("30 90"), "{}", s.text());
    }
    s.close();
}

#[test]
fn errors_are_typed() {
    let missing =
        Options { command: Some(CommandLine::new("no-such-program-here", [""; 0])), ..Default::default() };
    assert!(matches!(Terminal::spawn(missing, || {}), Err(Error::Spawn(_))));
    let folder = Options { working_folder: Some("no/such/folder".into()), ..Default::default() };
    assert!(matches!(Terminal::spawn(folder, || {}), Err(Error::WorkingFolder(_))));
    assert!(Path::new(&default_shell().program).components().count() > 0);
}

#[test]
fn typing_reaches_the_program_and_resize_is_seen() {
    // `set /p` and `read` wait for one line.
    let script = if cfg!(windows) {
        "set /p x=ready& call echo got %^x%"
    } else {
        "printf ready; read x; echo got $x; stty size"
    };
    let mut s = start(script);
    s.expect("ready");
    s.terminal.resize(Size::new(20, 60)).unwrap();
    s.terminal.paste("abc").unwrap();
    s.terminal.key(Key::Enter, Mods::NONE).unwrap();
    s.expect("got abc");
    if cfg!(unix) {
        s.expect("20 60");
    }
    s.exit();
    s.close();
}

#[test]
fn flood_is_bounded_and_wakes_once() {
    let flood = if cfg!(windows) {
        "for /l %i in (1,1,200000) do @echo line %i"
    } else {
        "yes line | head -c 20000000; echo done"
    };
    let mut s = start(flood);
    // Not looking for a while must not queue wake-ups.
    let first = s.woken.recv_timeout(LIMIT);
    assert!(first.is_ok());
    assert!(s.woken.recv_timeout(Duration::from_millis(100)).is_err());
    s.terminal.resize(Size::new(40, 100)).unwrap();
    // The screen stays reachable while output pours in.
    for n in 0..20 {
        s.terminal.resize(Size::new(20 + n, 60 + n)).unwrap();
        s.terminal.screen().scroll(Scroll::Lines(5));
        s.terminal.update(&mut s.snapshot);
    }
    s.terminal.screen().scroll(Scroll::Bottom);
    if cfg!(unix) {
        s.expect("done");
    }
    s.exit();
    assert!(s.snapshot.history <= Config::default().scrollback);
    s.close();
}

#[test]
fn closing_during_a_flood_does_not_block() {
    let endless = if cfg!(windows) { "for /l %i in (1,0,2) do @echo y" } else { "exec yes" };
    let mut s = start(endless);
    s.expect("y");
    let started = Instant::now();
    let closing = s.terminal.close();
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(closing.wait(LIMIT));
}

#[test]
fn a_terminal_that_is_not_watched_only_reports_events() {
    let flood = if cfg!(windows) {
        "set /p x=ready& for /l %i in (1,1,2000) do @echo line %i& title mine& set /p y=done"
    } else {
        "printf ready; read x; yes line | head -c 2000000; printf '\\033]2;mine\\007done'; read y"
    };
    let mut s = start(flood);
    s.expect("ready");
    while s.woken.recv_timeout(Duration::from_millis(300)).is_ok() {
        s.terminal.update(&mut s.snapshot);
    }
    s.terminal.watch(false);
    s.terminal.key(Key::Enter, Mods::NONE).unwrap();
    assert!(s.woken.recv_timeout(LIMIT).is_ok());
    let title = || s.terminal.screen().title();
    assert!(title().is_some_and(|t| t.contains("mine")), "woken for the title and not before");
    assert!(s.terminal.events().contains(&Event::TitleChanged));
    s.terminal.watch(true);
    s.expect("done");
    s.close();
}

#[test]
fn nothing_happens_while_idle() {
    let script = if cfg!(windows) { "set /p x=ready" } else { "printf ready; read x" };
    let mut s = start(script);
    s.expect("ready");
    while s.woken.recv_timeout(Duration::from_millis(500)).is_ok() {
        s.terminal.update(&mut s.snapshot);
    }
    assert!(s.woken.recv_timeout(Duration::from_millis(500)).is_err());
    s.close();
}

#[cfg(unix)]
mod unix {
    use super::*;

    /// Whether a process still runs; one waiting to be collected does not.
    fn running(pid: &str) -> bool {
        let state = std::process::Command::new("ps").args(["-o", "state=", "-p", pid]).output().unwrap();
        let state = String::from_utf8_lossy(&state.stdout);
        !state.trim().is_empty() && !state.trim().starts_with('Z')
    }

    #[test]
    fn closing_kills_programs_that_ignore_hang_up() {
        // The second is a background job in its own process group.
        let mut s = start("trap '' HUP; set -m; sleep 600 & echo pids $$ $! end; while :; do sleep 1; done");
        s.expect("end");
        let text = s.text();
        let pids: Vec<String> = text.split_whitespace().skip(1).take(2).map(String::from).collect();
        assert_eq!(pids[0], s.terminal.process_id().to_string());
        assert!(pids.iter().all(|p| running(p)), "{pids:?}");
        s.close();
        assert!(!pids.iter().any(|p| running(p)), "{pids:?}");
    }

    #[test]
    fn a_hurried_close_is_quick_and_leaves_nothing() {
        let mut s = start("trap '' HUP; set -m; sleep 600 & echo pids $$ $! end; while :; do sleep 1; done");
        s.expect("end");
        let pids: Vec<String> = s.text().split_whitespace().skip(1).take(2).map(String::from).collect();
        assert!(pids.iter().all(|p| running(p)), "{pids:?}");
        let started = Instant::now();
        let closing = s.terminal.close();
        assert!(!closing.is_done());
        closing.hurry();
        assert!(closing.wait(LIMIT));
        // The usual patience is a second; the margin is for busy build machines.
        assert!(started.elapsed() < Duration::from_millis(900), "{:?}", started.elapsed());
        assert!(!pids.iter().any(|p| running(p)), "{pids:?}");
    }

    #[test]
    fn jobs_left_behind_are_ended_on_close() {
        let mut s = start("trap '' HUP; sleep 600 & echo job $! end");
        // The job keeps the terminal open, yet the end is still reported.
        assert_eq!(s.exit().code, Some(0));
        s.expect("end");
        let pid = s.text().split_whitespace().nth(1).unwrap().to_string();
        assert!(running(&pid));
        s.close();
        assert!(!running(&pid));
    }

    #[test]
    fn jobs_that_let_go_of_the_terminal_are_ended_too() {
        let mut s = start("trap '' HUP; sleep 600 </dev/null >/dev/null 2>&1 & echo job $! end");
        assert_eq!(s.exit().code, Some(0));
        s.expect("end");
        let pid = s.text().split_whitespace().nth(1).unwrap().to_string();
        assert!(running(&pid));
        s.close();
        assert!(!running(&pid));
    }

    #[test]
    fn signal_is_reported() {
        let mut s = start("kill -TERM $$");
        assert_eq!(s.exit(), Exit { code: None, signal: Some(15) });
        s.close();
    }

    #[test]
    fn large_paste_is_queued_without_blocking() {
        let mut s = start("stty raw -echo; printf ready; sleep 1; head -c 3000000 | wc -c; echo end");
        s.expect("ready");
        s.terminal.paste(&"x".repeat(3_000_000)).unwrap();
        s.expect("3000000");
        s.close();
    }

    #[test]
    fn a_held_back_update_is_shown_without_more_output() {
        let mut s = start("printf '\\033[?2026hheld'; read x");
        s.expect("held");
        s.close();
    }
}
