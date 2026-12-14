//! Stateless countdown. A positive mark is a deadline in monotonic
//! milliseconds. A negative mark is the exact remaining duration on pause.
//! 0 is a fresh preset. Completion is sticky until restart or reset.
pub const MIN_MS: i64 = 1_000;
pub const MAX_MS: i64 = 86_399_000;
pub const PRESETS: [i64; 6] = [10, 60, 180, 300, 600, 1500];
pub const IDLE: i32 = 0;
pub const RUNNING: i32 = 1;
pub const PAUSED: i32 = 2;
pub const COMPLETE: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Countdown {
    duration: i64,
    mark: i64,
}
impl Countdown {
    pub fn new(duration: i64, mark: i64) -> Self {
        let duration = duration.clamp(MIN_MS, MAX_MS);
        Self {
            duration,
            mark: mark.max(-duration),
        }
    }
    pub fn remaining(self, now: i64) -> i64 {
        match self.mark {
            0 => self.duration,
            value if value < 0 => -value,
            deadline => deadline.saturating_sub(now.max(0)).clamp(0, self.duration),
        }
    }
    pub fn phase(self, now: i64) -> i32 {
        match self.mark {
            0 => IDLE,
            value if value < 0 => PAUSED,
            _ if self.remaining(now) == 0 => COMPLETE,
            _ => RUNNING,
        }
    }
    pub fn toggle(self, now: i64) -> i64 {
        let now = now.clamp(0, i64::MAX - MAX_MS);
        match self.phase(now) {
            RUNNING => -self.remaining(now),
            PAUSED => now + self.remaining(now),
            _ => now + self.duration,
        }
    }
}
/// Return the newly selected duration after a step or preset tap. The UI
/// resets the mark when the user changes duration.
pub fn adjust(duration: i64, action: i32) -> i64 {
    let delta = match action {
        -3 => -3_600_000,
        -2 => -60_000,
        -1 => -1_000,
        1 => 1_000,
        2 => 60_000,
        3 => 3_600_000,
        10..=15 => return PRESETS[(action - 10) as usize] * 1000,
        _ => 0,
    };
    duration.saturating_add(delta).clamp(MIN_MS, MAX_MS)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_keeps_exact_milliseconds_and_expiry_is_sticky() {
        let timer = |mark| Countdown::new(60_000, mark);
        let started = timer(0).toggle(4_800);
        assert_eq!(started, 64_800);
        let paused = timer(started).toggle(12_211);
        assert_eq!(timer(paused).phase(999_000), PAUSED);
        assert_eq!(timer(paused).remaining(999_000), 52_589);
        let resumed = timer(paused).toggle(999_000);
        assert_eq!(timer(resumed).phase(1_051_588), RUNNING);
        assert_eq!(timer(resumed).phase(1_051_589), COMPLETE);
        assert_eq!(timer(resumed).remaining(5_050_000), 0);
        assert_eq!(timer(resumed).toggle(6_000_000), 6_060_000);
    }
    #[test]
    fn invalid_clocks_and_adjustments_are_bounded() {
        assert_eq!(adjust(0, -3), MIN_MS);
        assert_eq!(adjust(i64::MAX, 1), MAX_MS);
        assert_eq!(adjust(60_000, 15), 1_500_000);
        assert_eq!(Countdown::new(30_000, i64::MIN).remaining(1), 30_000);
        assert_eq!(Countdown::new(30_000, i64::MAX).remaining(i64::MIN), 30_000);
        assert_eq!(Countdown::new(30_000, 0).toggle(0), 30_000);
    }
}
