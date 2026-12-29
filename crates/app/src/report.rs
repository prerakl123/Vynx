//! What starting up cost. Measuring reads the clock twice for each step and nothing
//! else, so it is always on; the text is only made when someone asks for it.

use crate::strings::{Key, fill, text};
use editor_settings::Cost;
use std::{
    fmt::Write,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub struct Step {
    name: Key,
    from: Duration,
    time: Duration,
    /// On another thread, so it may not have made anything wait.
    beside: bool,
}

/// Counts from the start of the program.
#[derive(Clone, Copy)]
pub struct Watch(pub Instant);

impl Watch {
    pub fn step<T>(self, steps: &mut Vec<Step>, name: Key, beside: bool, work: impl FnOnce() -> T) -> T {
        let from = self.0.elapsed();
        let out = work();
        steps.push(Step { name, from, time: self.0.elapsed() - from, beside });
        out
    }
}

#[derive(Default)]
pub struct Report {
    pub steps: Vec<Step>,
    pub files: Vec<Cost>,
    /// When the first drawing was finished.
    pub drawn: Option<Duration>,
}

fn ms(time: Duration) -> String {
    format!("{:.2} ms", time.as_secs_f64() * 1e3)
}

impl Report {
    pub fn add(&mut self, name: Key, from: Duration, to: Duration, beside: bool) {
        self.steps.push(Step { name, from, time: to.saturating_sub(from), beside });
    }

    /// When the last step so far ended.
    pub fn end(&self) -> Duration {
        self.steps.iter().filter(|s| !s.beside).map(|s| s.from + s.time).max().unwrap_or_default()
    }

    pub fn text(&self) -> String {
        let mut steps = self.steps.clone();
        steps.sort_by_key(|s| s.from);
        let mut out = format!("{}\n\n", text(Key::ReportTitle));
        let drawn = self.drawn.map(|d| fill(Key::ReportDrawn, &[&ms(d)]));
        let _ = write!(out, "{} ", drawn.unwrap_or_else(|| text(Key::ReportNotDrawn).into()));
        if let Some(slowest) = steps.iter().max_by_key(|s| s.time) {
            let total = fill(Key::ReportSlowStep, &[text(slowest.name), &ms(slowest.time)]);
            let _ = writeln!(out, "{total}\n");
        }
        let _ = writeln!(out, "{}", text(Key::ReportSteps));
        for s in &steps {
            let beside = if s.beside { text(Key::ReportBeside) } else { "" };
            let line = format!(
                "  {:<26} {} {:>10}   {} {:>10}   {beside}",
                text(s.name),
                text(Key::ReportStep),
                ms(s.from),
                text(Key::ReportTook),
                ms(s.time)
            );
            let _ = writeln!(out, "{}", line.trim_end());
        }
        let _ = writeln!(out, "\n{}", text(Key::ReportFiles));
        for f in &self.files {
            let how = match (f.exists, f.cached) {
                (false, _) => Key::ReportAbsent,
                (true, true) => Key::ReportCached,
                (true, false) => Key::ReportRead,
            };
            let _ = writeln!(out, "  {:>10}  {:<16} {}", ms(f.time), text(how), f.file.display());
        }
        match self.files.iter().max_by_key(|f| f.time) {
            Some(slowest) => {
                let name = slowest.file.display().to_string();
                let _ = writeln!(out, "\n{}", fill(Key::ReportSlowest, &[&name, &ms(slowest.time)]));
            }
            None => {
                let _ = writeln!(out, "  {}", text(Key::ReportNoFiles));
            }
        }
        out
    }
}
