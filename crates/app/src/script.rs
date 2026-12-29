//! The timed test behind `--script`; see the top of `main.rs`.

use crate::{
    app::{Shared, Travel},
    commands::Action,
};
use editor_view::Axis;
use slint::{Timer, TimerMode, language::KeyboardModifiers};
use std::{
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
}

const PHASES: [Phase; 7] = [
    Phase::Settle,
    Phase::Still,
    Phase::Blink,
    Phase::Type,
    Phase::Scroll,
    Phase::SplitType,
    Phase::SplitScroll,
];

impl Phase {
    /// How many steps, and the time between them.
    fn plan(self) -> (u32, Duration) {
        let ms = Duration::from_millis;
        match self {
            Phase::Settle => (1, ms(1500)),
            Phase::Still | Phase::Blink => (1, ms(5000)),
            Phase::Type | Phase::SplitType => (200, ms(25)),
            Phase::Scroll | Phase::SplitScroll => (300, ms(16)),
        }
    }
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
        let (cpu, wall) = (cpu_ms() - self.cpu, self.wall.elapsed().as_secs_f64() * 1e3);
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

/// CPU time of all threads. 0 where the system does not say.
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
            Phase::Type | Phase::SplitType => {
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
        (at, step) = (at + 1, 0);
        let Some(next) = PHASES.get(at) else {
            timer.stop();
            let _ = slint::quit_event_loop();
            return;
        };
        match next {
            Phase::Still => app.rest(Duration::from_secs(60)),
            Phase::Blink => app.rest(Duration::ZERO),
            Phase::SplitType => app.act(Action::Split(Axis::Right)),
            _ => app.refresh(Travel::Jump),
        }
        timer.set_interval(next.plan().1);
        meter = Meter::start();
    });
    timer
}
