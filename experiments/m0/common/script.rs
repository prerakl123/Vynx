//! The scripted test both experiments run, and how they are measured.
//! Phases: settle, no blink, on/off blink, smooth blink, typing, scrolling.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase { Settle, Still, HardBlink, SmoothBlink, Type, Scroll, Done }

impl Phase {
    /// (steps, time between steps)
    pub fn plan(self) -> (u32, Duration) {
        let ms = Duration::from_millis;
        match self {
            Phase::Settle => (1, ms(1500)),
            Phase::Still => (1, ms(5000)),
            Phase::HardBlink => (10, ms(500)),
            Phase::SmoothBlink => (150, ms(33)),
            Phase::Type => (200, ms(25)),
            Phase::Scroll => (300, ms(16)),
            Phase::Done => (0, ms(0)),
        }
    }
    pub fn next(self) -> Self {
        use Phase::*;
        match self {
            Settle => Still, Still => HardBlink, HardBlink => SmoothBlink,
            SmoothBlink => Type, Type => Scroll, Scroll | Done => Done,
        }
    }
}

pub struct Meter { cpu: f64, wall: Instant, pub frames: Vec<f64> }

fn cpu_ms() -> f64 {
    // Nanosecond CPU time for each thread, summed.
    let mut ns = 0u64;
    for t in std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten() {
        if let Ok(s) = std::fs::read_to_string(t.path().join("schedstat")) {
            ns += s.split_whitespace().next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        }
    }
    ns as f64 / 1e6
}

fn mem_mb(key: &str) -> f64 {
    std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default().lines()
        .find(|l| l.starts_with(key))
        .and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok())
        .unwrap_or(0.0) / 1024.0
}

impl Meter {
    pub fn start() -> Self { Self { cpu: cpu_ms(), wall: Instant::now(), frames: vec![] } }
    pub fn report(&mut self, phase: Phase) {
        let (steps, _) = phase.plan();
        let (cpu, wall) = (cpu_ms() - self.cpu, self.wall.elapsed().as_secs_f64() * 1e3);
        self.frames.sort_by(|a, b| a.total_cmp(b));
        let p95 = if self.frames.is_empty() { "n/a".into() }
            else { format!("{:.2}", self.frames[(self.frames.len() - 1) * 95 / 100]) };
        println!("{phase:?}: cpu={:.2}% cpu_ms_per_step={:.2} step_every={:.1}ms(planned {}) draws={} draw_p95_ms={p95} pss={:.1}MB private_dirty={:.1}MB",
            cpu / wall * 100.0, cpu / steps as f64, wall / steps as f64, phase.plan().1.as_millis(), self.frames.len(), mem_mb("Pss:"), mem_mb("Private_Dirty:"));
        *self = Self::start();
    }
}

/// Eased blink: mostly solid, soft fade out and back. `t` is 0..1 over one cycle.
pub fn soft_blink(t: f32) -> f32 {
    let wave = 0.5 + 0.5 * (t * std::f32::consts::TAU).cos();
    wave * wave * (3.0 - 2.0 * wave)
}
