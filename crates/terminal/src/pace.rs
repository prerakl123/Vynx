//! Keeps a flood of output from taking the time that others need.
//!
//! A program can print faster than its output can be applied, and would then keep one
//! processor busy for good. That harms nobody on a machine with processors to spare. On one
//! without, pieces of output suddenly take many times as long as usual, because something
//! else is running; then reading pauses after each piece, and the program waits.

use std::time::{Duration, Instant};

/// Less output than this at once is not a flood.
const FLOOD: usize = 4096;
/// Anything shorter is a delay that nobody notices.
const STALL: Duration = Duration::from_millis(5);
/// Bounds of a pause, in times the usual cost of the piece before it.
const PAUSES: (f64, f64) = (4.0, 32.0);
const LONGEST: Duration = Duration::from_millis(100);
/// How long to go without a delay before trying to go faster again.
const TRY_AGAIN: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Pace {
    /// Usual cost of a byte, in seconds.
    usual: f64,
    pause: f64,
    changed: Option<Instant>,
}

impl Pace {
    /// How long to wait before taking more output, after `bytes` of it took `took`.
    pub(crate) fn pause(&mut self, bytes: usize, took: Duration, now: Instant) -> Duration {
        if bytes < FLOOD {
            return Duration::ZERO;
        }
        let cost = took.as_secs_f64() / bytes as f64;
        if self.usual == 0.0 {
            self.usual = cost;
        }
        let stalled = took > STALL && cost > 4.0 * self.usual;
        // Costly output becomes the usual after a while; a delay hardly counts.
        self.usual += (cost.min(4.0 * self.usual) - self.usual) * 0.02;
        if stalled {
            self.pause = (self.pause * 2.0).clamp(PAUSES.0, PAUSES.1);
            self.changed = Some(now);
        } else if self.changed.is_some_and(|c| now.duration_since(c) > TRY_AGAIN) {
            self.pause = if self.pause > PAUSES.0 { self.pause / 2.0 } else { 0.0 };
            self.changed = (self.pause > 0.0).then_some(now);
        }
        Duration::from_secs_f64(self.usual * bytes as f64 * self.pause).min(LONGEST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_pauses_only_when_time_is_short() {
        let (mut pace, mut now) = (Pace::default(), Instant::now());
        let ms = Duration::from_millis;
        for _ in 0..1000 {
            now += ms(1);
            assert_eq!(pace.pause(64 << 10, ms(1), now), Duration::ZERO);
        }
        assert!(pace.pause(64 << 10, ms(80), now) > ms(3));
        for _ in 0..5 {
            pace.pause(64 << 10, ms(80), now);
        }
        assert!(pace.pause(64 << 10, ms(1), now) > ms(20));
        // Typing is never held back.
        assert_eq!(pace.pause(10, ms(80), now), Duration::ZERO);
        // Some seconds without delays, and it runs freely again.
        for _ in 0..10_000 {
            now += ms(1);
            pace.pause(64 << 10, ms(1), now);
        }
        assert_eq!(pace.pause(64 << 10, ms(1), now), Duration::ZERO);
    }

    #[test]
    fn output_that_costs_more_is_not_a_delay_for_long() {
        let (mut pace, mut now) = (Pace::default(), Instant::now());
        pace.pause(64 << 10, Duration::from_millis(1), now);
        for _ in 0..1000 {
            now += Duration::from_millis(20);
            pace.pause(64 << 10, Duration::from_millis(20), now);
        }
        assert_eq!(pace.pause(64 << 10, Duration::from_millis(20), now), Duration::ZERO);
    }
}
