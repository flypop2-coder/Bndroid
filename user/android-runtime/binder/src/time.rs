//! Time domains are distinct. Boot time includes suspend, monotonic time
//! governs the controller and wall time is used for RTC and visible dates.
use crate::{FAILED, Result};
pub fn nanos(clock: libc::clockid_t) -> Result<i64> {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    if unsafe { libc::clock_gettime(clock, &mut now) } != 0 {
        return Err(FAILED);
    }
    now.tv_sec
        .checked_mul(1_000_000_000)
        .and_then(|s| s.checked_add(now.tv_nsec))
        .ok_or(FAILED)
}
pub fn millis(clock: libc::clockid_t) -> i64 {
    nanos(clock).map_or(-1, |t| t / 1_000_000)
}
pub fn wall() -> i64 {
    millis(libc::CLOCK_REALTIME)
}
#[cfg(target_os = "android")]
pub fn elapsed() -> i64 {
    millis(libc::CLOCK_BOOTTIME)
}
pub fn uptime() -> i64 {
    millis(libc::CLOCK_MONOTONIC)
}

pub struct Watchdog {
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Watchdog {
    pub fn start(seconds: u32, step_ms: u32, label: &'static str) -> Self {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        let thread = std::thread::spawn(move || {
            for _ in 0..seconds * 1000 / step_ms {
                if flag.load(Ordering::Acquire) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(step_ms.into()));
            }
            eprintln!("{label}_TIMEOUT");
            unsafe { libc::_exit(82) }
        });
        Self {
            done,
            thread: Some(thread),
        }
    }
}
impl Drop for Watchdog {
    fn drop(&mut self) {
        self.done.store(true, std::sync::atomic::Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
