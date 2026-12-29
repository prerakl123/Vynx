//! Animation as functions of time, so that a frame can be late or left out without
//! changing where anything ends up. Times count from any fixed moment.

use std::{f32::consts::TAU, time::Duration};

/// Every glide ends within this, below the limit of 150 ms (D-025).
pub const GLIDE: Duration = Duration::from_millis(120);
/// How far behind the far end of a smear is, in time.
const SMEAR: Duration = Duration::from_millis(30);
/// Stiffness of the spring. At the end of [`GLIDE`] less than 1% of the way is left.
const SPRING: f64 = 60.0;

/// A value moving to its target like a spring that never overshoots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    from: f64,
    speed: f64,
    to: f64,
    began: Duration,
}

impl Glide {
    pub fn still(at: f64) -> Self {
        Self { from: at, speed: 0.0, to: at, began: Duration::ZERO }
    }

    pub fn target(&self) -> f64 {
        self.to
    }

    /// Changes course, keeping the current position and speed. Starts at most `reach`
    /// away from the target, so a long jump does not race past everything between.
    pub fn toward(&self, to: f64, reach: f64, now: Duration) -> Self {
        let (at, speed) = self.state(now);
        let from = at.clamp(to - reach, to + reach);
        // More speed than this towards the target would carry it past.
        let most = SPRING * (from - to).abs();
        let speed = if from > to { speed.max(-most) } else { speed.min(most) };
        Self { from, speed, to, began: now }
    }

    pub fn position(&self, now: Duration) -> f64 {
        self.state(now).0
    }

    /// The length of the whole way.
    pub fn distance(&self) -> f64 {
        (self.to - self.from).abs()
    }

    /// Where the value was a moment ago: the far end of the smear behind it. The same
    /// as the position once it has arrived.
    pub fn tail(&self, now: Duration) -> f64 {
        let then = now.saturating_sub(SMEAR).max(self.began);
        if self.finished(now) { self.to } else { self.position(then) }
    }

    pub fn finished(&self, now: Duration) -> bool {
        (self.from == self.to && self.speed == 0.0) || now >= self.began + GLIDE
    }

    fn state(&self, now: Duration) -> (f64, f64) {
        if self.finished(now) {
            return (self.to, 0.0);
        }
        let t = now.saturating_sub(self.began).as_secs_f64();
        let away = self.from - self.to;
        let push = self.speed + SPRING * away;
        let fade = (-SPRING * t).exp();
        (self.to + (away + push * t) * fade, (self.speed - SPRING * push * t) * fade)
    }
}

const BLINK_AFTER: f32 = 0.5;
const BLINK_UNTIL: f32 = 10.0;
/// Nine whole blinks, so that the cursor is already solid when it stops.
const BLINK: f32 = (BLINK_UNTIL - BLINK_AFTER) / 9.0;
/// Part of each blink during which the cursor stays solid, and needs no drawing.
const SOLID: f32 = 0.5;
const FRAME: f32 = 1.0 / 30.0;

/// How solid the cursor is, from 0 to 1, this long after the last key press or click.
pub fn blink(idle: Duration) -> f32 {
    let t = idle.as_secs_f32();
    if !(BLINK_AFTER..BLINK_UNTIL).contains(&t) {
        return 1.0;
    }
    let part = ((t - BLINK_AFTER) / BLINK).fract();
    if part < SOLID {
        return 1.0;
    }
    0.5 + 0.5 * ((part - SOLID) / (1.0 - SOLID) * TAU).cos()
}

/// How long until [`blink`] changes, or `None` once it never will.
pub fn next_blink(idle: Duration) -> Option<Duration> {
    let t = idle.as_secs_f32();
    if t >= BLINK_UNTIL {
        return None;
    }
    let part = ((t - BLINK_AFTER) / BLINK).max(0.0).fract();
    let start = t.max(BLINK_AFTER) - part * BLINK;
    let wait = if part < SOLID { start + SOLID * BLINK - t } else { 0.0 };
    // The last frame lands on the end, where the cursor is solid for good.
    let wait = wait.max(FRAME);
    Some(Duration::from_secs_f32(if t + wait > BLINK_UNTIL { BLINK_UNTIL - t + 0.001 } else { wait }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn glide_ends_in_time_without_passing_its_target() {
        let glide = Glide::still(0.0).toward(100.0, 1e9, ms(1000));
        let mut last = 0.0;
        for t in 1000..1120 {
            let at = glide.position(ms(t));
            assert!(at >= last && at <= 100.0, "{at} at {t}");
            last = at;
        }
        assert!(last > 99.0, "the last visible step is small: {last}");
        assert_eq!(glide.position(ms(1120)), 100.0);
        assert!(glide.finished(ms(1120)) && !glide.finished(ms(1119)));
        assert!(GLIDE <= ms(150));
    }

    #[test]
    fn glide_changes_course_smoothly() {
        let glide = Glide::still(0.0).toward(100.0, 1e9, ms(0));
        for target in [30.0, -50.0, 100.0, 45.0] {
            let turned = glide.toward(target, 1e9, ms(20));
            assert_eq!(turned.position(ms(20)), glide.position(ms(20)));
            let side = (turned.position(ms(20)) - target).signum();
            for t in 20..140 {
                let away = turned.position(ms(t)) - target;
                assert!(away * side >= 0.0, "passed {target} at {t}");
            }
        }
    }

    #[test]
    fn long_jumps_start_near_their_end() {
        let glide = Glide::still(0.0).toward(1e7, 40.0, ms(0));
        assert_eq!(glide.position(ms(0)), 1e7 - 40.0);
    }

    #[test]
    fn the_smear_trails_behind_and_closes_up() {
        let glide = Glide::still(10.0).toward(100.0, 1e9, ms(0));
        assert_eq!((glide.distance(), glide.tail(ms(0))), (90.0, 10.0));
        assert!(glide.tail(ms(40)) < glide.position(ms(40)));
        assert_eq!(glide.tail(GLIDE), glide.position(GLIDE));
    }

    #[test]
    fn blink_is_solid_after_a_key_and_when_idle() {
        for t in [0, 100, 499, 10_000, 10_001, 3_600_000] {
            assert_eq!(blink(ms(t)), 1.0, "{t}");
        }
        let lowest = (500..10_000).map(|t| blink(ms(t))).fold(1.0, f32::min);
        assert!(lowest < 0.01);
        let jump = (0..10_100).map(|t| (blink(ms(t + 1)) - blink(ms(t))).abs()).fold(0.0, f32::max);
        assert!(jump < 0.02, "soft, but jumps by {jump}");
    }

    #[test]
    fn blink_draws_few_frames_then_stops() {
        let (mut t, mut frames) = (Duration::ZERO, 0);
        while let Some(wait) = next_blink(t) {
            // Nothing may change while we wait, except by one frame's worth.
            assert!(wait >= ms(1));
            t += wait;
            frames += 1;
            assert!(frames < 200);
        }
        assert_eq!(blink(t), 1.0);
        assert!(t >= ms(10_000) && t < ms(10_100));
        assert!((100..170).contains(&frames), "{frames}");
    }

    #[test]
    fn blink_never_changes_while_waiting() {
        let mut t = Duration::ZERO;
        while let Some(wait) = next_blink(t) {
            if wait > ms(40) {
                for part in 0..100 {
                    assert!(blink(t + wait * part / 100) > 0.98);
                }
            }
            t += wait;
        }
    }
}
