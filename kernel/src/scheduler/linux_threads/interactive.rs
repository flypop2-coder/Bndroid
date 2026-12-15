//! The Android main looper competes with hundreds of workers in a large
//! APK. Give the foreground looper a bounded share of its own process's
//! slices. Preserve the interrupted round-robin cursor, including when the
//! looper immediately blocks on another Binder call.
use super::*;

// The assembly workers prove IRQ preemption and sleep/resume during boot.
// After the Linux monitor takes over, they only spin. Leave time for the
// monitor's reaper and the init supervisor without dedicating whole quanta
// to their polling loops when application work is ready.
static ACTIVE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static MONITOR_TICK: AtomicU64 = AtomicU64::new(0);
static INIT_TICK: AtomicU64 = AtomicU64::new(0);

pub(crate) fn activate() {
    ACTIVE.store(true, Ordering::Release);
}

pub(in crate::scheduler) fn eligible(candidate: usize) -> bool {
    if candidate > USER_INIT_CONTEXT || !ACTIVE.load(Ordering::Acquire) {
        return true;
    }
    let last = match candidate {
        MONITOR_CONTEXT => &MONITOR_TICK,
        USER_INIT_CONTEXT => &INIT_TICK,
        WORKER_0_CONTEXT | WORKER_1_CONTEXT => return false,
        _ => return true,
    };
    let tick = SCHED_CURRENT_TICK.load(Ordering::Relaxed);
    if tick.wrapping_sub(last.load(Ordering::Relaxed)) < 8 {
        return false;
    }
    last.store(tick, Ordering::Relaxed);
    true
}

pub(in crate::scheduler) fn idle() -> Option<usize> {
    // monitor() ends its loop in WFI. Do not spin in init while waiting
    // for the next timer interrupt or a device event.
    (ACTIVE.load(Ordering::Acquire)
        && CONTEXTS[MONITOR_CONTEXT].state.load(Ordering::Relaxed) == STATE_RUNNABLE)
        .then_some(MONITOR_CONTEXT)
}

struct Window {
    process: AtomicU64,
    leader: AtomicUsize,
}
static WINDOWS: [Window; 2] = [const {
    Window {
        process: AtomicU64::new(0),
        leader: AtomicUsize::new(CONTEXT_COUNT),
    }
}; 2];
static CURSOR: AtomicUsize = AtomicUsize::new(CONTEXT_COUNT);
static NEXT: AtomicUsize = AtomicUsize::new(0);
static RECENT: AtomicU64 = AtomicU64::new(0);

pub(crate) fn register(slot: usize, process: u64, lane: usize) {
    let Some(window) = WINDOWS.get(lane) else {
        return;
    };
    window
        .leader
        .store(DYNAMIC_USER_CONTEXT_START + slot, Ordering::Relaxed);
    window.process.store(process, Ordering::Release);
}
pub(crate) fn input() {
    RECENT.store(
        crate::arch::aarch64::timer::counter_value(),
        Ordering::Relaxed,
    );
}

pub(in crate::scheduler) fn resume_cursor(previous: usize) -> usize {
    let cursor = CURSOR.swap(CONTEXT_COUNT, Ordering::Relaxed);
    if cursor < CONTEXT_COUNT {
        cursor
    } else {
        previous
    }
}

pub(in crate::scheduler) fn choose(previous: usize, next: usize) -> usize {
    if next < DYNAMIC_USER_CONTEXT_END {
        return next;
    }
    let process = owner(next);
    if process == 0 {
        return next;
    }
    let Some((lane, window)) = WINDOWS
        .iter()
        .enumerate()
        .find(|(_, window)| window.process.load(Ordering::Acquire) == process)
    else {
        return next;
    };
    #[cfg(feature = "apk-pair")]
    if !crate::linux_display::foreground(lane) {
        return next;
    }
    #[cfg(not(feature = "apk-pair"))]
    let _ = lane;
    let main = window.leader.load(Ordering::Relaxed);
    if main >= DYNAMIC_USER_CONTEXT_END
        || owner(main) != process
        || previous == main
        || CONTEXTS[main].state.load(Ordering::Relaxed) != STATE_RUNNABLE
    {
        return next;
    }
    let credit = NEXT.load(Ordering::Relaxed);
    if credit != 0 {
        NEXT.store(credit - 1, Ordering::Relaxed);
        return next;
    }
    let now = crate::arch::aarch64::timer::counter_value();
    let last = RECENT.load(Ordering::Relaxed);
    let recent =
        last != 0 && now.wrapping_sub(last) < crate::arch::aarch64::timer::frequency_hz() * 3;
    NEXT.store(if recent { 2 } else { 5 }, Ordering::Relaxed);
    // Retry the displaced worker first on the next ordinary selection.
    CURSOR.store(next - 1, Ordering::Relaxed);
    main
}
