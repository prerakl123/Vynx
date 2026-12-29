//! The timed test behind `--script`; see the top of `main.rs`.

use crate::{
    app::{Launch, Shared, Travel},
    commands::Action,
};
use editor_terminal::CommandLine;
use editor_view::Axis;
use slint::{Timer, TimerMode, language::KeyboardModifiers};
use std::{
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    /// Waits for the window to appear.
    Settle,
    Still,
    Blink,
    Type,
    Scroll,
    SplitType,
    SplitScroll,
    /// A terminal opens.
    TermStart,
    /// It does nothing.
    TermStill,
    /// Typing in the editor while a program prints without pause.
    TermFlood,
    /// The program is stopped.
    TermStop,
    TermAfter,
    /// Its tab is closed; what it had kept in memory should be free again.
    TermClosed,
}

const PHASES: [Phase; 13] = [
    Phase::Settle,
    Phase::Still,
    Phase::Blink,
    Phase::Type,
    Phase::Scroll,
    Phase::SplitType,
    Phase::SplitScroll,
    Phase::TermStart,
    Phase::TermStill,
    Phase::TermFlood,
    Phase::TermStop,
    Phase::TermAfter,
    Phase::TermClosed,
];

impl Phase {
    /// How many steps, and the time between them.
    fn plan(self) -> (u32, Duration) {
        let ms = Duration::from_millis;
        match self {
            Phase::Settle => (1, ms(1500)),
            Phase::TermStart | Phase::TermStop | Phase::TermClosed => (1, ms(1000)),
            Phase::Still | Phase::Blink | Phase::TermStill | Phase::TermAfter => (1, ms(5000)),
            Phase::Type | Phase::SplitType | Phase::TermFlood => (200, ms(25)),
            Phase::Scroll | Phase::SplitScroll => (300, ms(16)),
        }
    }
}

/// Prints as fast as anyone reads.
const FLOOD: &str = if cfg!(windows) {
    "for /l %i in (0,0,1) do @echo a line of output from a program"
} else {
    "yes 'a line of output from a program'"
};

/// A plain shell that reads and writes no files of the user.
pub fn launch(home: &Path) -> Launch {
    let command = if cfg!(windows) {
        CommandLine::new("cmd", ["/d", "/q"])
    } else {
        CommandLine::new("/bin/sh", [""; 0])
    };
    let env = [("ENV", "".as_ref()), ("PS1", "$ ".as_ref()), ("HISTFILE", "".as_ref())];
    let homes = [("HOME", home.as_os_str()), ("USERPROFILE", home.as_os_str())];
    let env = env.into_iter().chain(homes).map(|(name, value)| (name.into(), value.into()));
    Launch { command: Some(command), env: env.collect() }
}

struct Meter {
    cpu: f64,
    wall: Instant,
}

impl Meter {
    fn start() -> Self {
        Self { cpu: cpu_ms(), wall: Instant::now() }
    }

    fn report(&self, phase: Phase, mut ours: Vec<Duration>) {
        let (steps, planned) = phase.plan();
        let (cpu, wall) = ((cpu_ms() - self.cpu).max(0.0), self.wall.elapsed().as_secs_f64() * 1e3);
        ours.sort();
        let at = |part: usize| {
            ours.get(ours.len().saturating_sub(1) * part / 100).map_or(0.0, |d| d.as_secs_f64() * 1e3)
        };
        println!(
            "{phase:?}: cpu={:.2}% cpu_ms_per_step={:.2} step_every={:.1}ms(planned {}) \
             our_ms_median={:.2} our_ms_p95={:.2} pss={:.1}MB private_dirty={:.1}MB",
            cpu / wall * 100.0,
            cpu / steps as f64,
            wall / steps as f64,
            planned.as_millis(),
            at(50),
            at(95),
            memory_mb("Pss:"),
            memory_mb("Private_Dirty:"),
        );
    }
}

/// CPU time of all threads that still run. 0 where the system does not say.
fn cpu_ms() -> f64 {
    let tasks = std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten();
    let time = |t: std::fs::DirEntry| -> Option<u64> {
        let line = std::fs::read_to_string(t.path().join("schedstat")).ok()?;
        line.split_whitespace().next()?.parse().ok()
    };
    tasks.filter_map(time).sum::<u64>() as f64 / 1e6
}

fn memory_mb(key: &str) -> f64 {
    let all = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    let line =
        all.lines().find(|l| l.starts_with(key)).and_then(|l| l.split_whitespace().nth(1)?.parse().ok());
    line.unwrap_or(0.0) / 1024.0
}

/// The test runs until the returned timer is dropped, and closes the window at its end.
pub fn start(app: &Shared, began: Instant) -> Rc<Timer> {
    println!("start_to_first_drawing={:.0}ms", began.elapsed().as_secs_f64() * 1e3);
    app.borrow_mut().timings = Some(Vec::new());
    let timer = Rc::new(Timer::default());
    let (handle, app) = (Rc::downgrade(&timer), Rc::downgrade(app));
    let (mut at, mut step, mut meter) = (0, 0, Meter::start());
    Timer::single_shot(Duration::ZERO, move || {
        println!("start_to_event_loop={:.0}ms", began.elapsed().as_secs_f64() * 1e3);
    });
    timer.start(TimerMode::Repeated, PHASES[0].plan().1, move || {
        let (Some(timer), Some(app)) = (handle.upgrade(), app.upgrade()) else { return };
        let mut app = app.borrow_mut();
        step += 1;
        match PHASES[at] {
            Phase::Type | Phase::SplitType | Phase::TermFlood => {
                let key = ["l", "e", "t", " ", "x", "="][step as usize % 6];
                app.key(key, &KeyboardModifiers::default());
            }
            Phase::Scroll | Phase::SplitScroll => app.scroll(0, 0.0, -57.0),
            _ => {}
        }
        if step < PHASES[at].plan().0 {
            return;
        }
        meter.report(PHASES[at], app.timings.replace(Vec::new()).unwrap_or_default());
        if let (count @ 1.., time) = app.terminal_work() {
            let time = time.as_secs_f64() * 1e3 / count as f64;
            println!("    the terminal was drawn {count} times, {time:.2} ms each");
        }
        (at, step) = (at + 1, 0);
        let Some(next) = PHASES.get(at) else {
            timer.stop();
            let _ = slint::quit_event_loop();
            return;
        };
        match next {
            Phase::Still | Phase::TermStill | Phase::TermAfter => app.rest(Duration::from_secs(60)),
            Phase::Blink => app.rest(Duration::ZERO),
            Phase::SplitType => app.act(Action::Split(Axis::Right)),
            Phase::TermStart => {
                app.act(Action::ClosePane);
                app.act(Action::Terminal);
                app.act(Action::Editor);
            }
            Phase::TermFlood => app.terminal_type(FLOOD),
            Phase::TermStop => app.terminal_interrupt(),
            Phase::TermClosed => app.act(Action::CloseTerminal),
            _ => app.refresh(Travel::Jump),
        }
        timer.set_interval(next.plan().1);
        meter = Meter::start();
    });
    timer
}
