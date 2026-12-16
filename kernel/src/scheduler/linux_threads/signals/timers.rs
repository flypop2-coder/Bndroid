//! Linux timer_create through timer_delete. Kernel timer IDs and queues
//! belong to a process generation. Bionic turns SIGEV_THREAD into a
//! directed realtime signal consumed by a dedicated sigtimedwait worker.
use super::*;
use bndroid_kernel::linux_posix_timer::{Clock, Event};
use bndroid_kernel::linux_timerfd::Setting;

fn find(process: u64, tid: u32) -> Option<usize> {
    (DYNAMIC_USER_CONTEXT_START..CONTEXT_COUNT).find(|&c| live(c, process) && super::tid(c) == tid)
}
fn time(clock: Clock, process: u64, times: (u128, u128)) -> Result<u128, i64> {
    let counter = match clock {
        Clock::Monotonic => return Ok(times.0),
        Clock::Realtime => return Ok(times.1),
        Clock::Process => task_cpu_counter(process, None),
        Clock::Thread(tid) => task_cpu_counter(process, Some(find(process, tid).ok_or(22)?)),
    };
    Ok(counter as u128 * 1_000_000_000 / u128::from(crate::arch::aarch64::timer::frequency_hz()))
}
fn retract(current: usize, id: u32) {
    let pid = owner(current);
    group(current).pending.discard_timer(id);
    for c in DYNAMIC_USER_CONTEXT_START..CONTEXT_COUNT {
        if owner(c) == pid {
            thread(c).pending.discard_timer(id);
        }
    }
}

pub(super) fn dispatch(r: &[u64; 31]) -> Result<u64, i64> {
    let current = current_running_context();
    let pid = owner(current);
    if r[8] == 107 {
        let clock = Clock::decode(r[0] as u32, current_tid() as u32)?;
        let event = if r[1] != 0 {
            let mut bytes = [0; 64];
            runtime::copy_in(r[1], &mut bytes)?;
            let event = Event::decode(&bytes)?;
            if let Some(tid) = event.thread
                && find(pid, tid).is_none()
            {
                return Err(22);
            }
            Some(event)
        } else {
            None
        };
        let id = group(current).timers.create(clock, event)?;
        if let Err(e) = output(r[2], &id.to_le_bytes()) {
            group(current).timers.delete(id)?;
            return Err(e);
        }
        return Ok(0);
    }
    let id = r[0] as u32;
    let index = group(current).timers.index(id)?;
    match r[8] {
        109 => return group(current).timers.overrun(id).map(u64::from),
        111 => {
            retract(current, id);
            group(current).timers.delete(id)?;
            return Ok(0);
        }
        _ => {}
    }
    let times = runtime::event_clock_times();
    let clock = group(current).timers.clock(index);
    let now = time(clock, pid, times)?;
    if r[8] == 108 {
        let value = group(current).timers.get(id, now)?;
        output(r[1], &value.encode())?;
    } else {
        let mut bytes = [0; 32];
        runtime::copy_in(r[2], &mut bytes)?;
        let new = Setting::decode(&bytes)?;
        if r[3] != 0 && !writable(runtime::user_address(r[3]), 32) {
            return Err(14);
        }
        let old = group(current).timers.set(id, r[1] as u32, new, now)?;
        retract(current, id);
        if r[3] != 0 {
            output(r[3], &old.encode())?;
        }
        // A past TIMER_ABSTIME may expire before returning to userspace.
        expire(leader(pid), index, now);
    }
    Ok(0)
}

pub(in crate::scheduler::linux_threads) fn expire_timers() {
    let mut times = None;
    for main in DYNAMIC_USER_CONTEXT_START..DYNAMIC_USER_CONTEXT_END {
        let process = owner(main);
        if process == 0 {
            continue;
        }
        let count = group(main).timers.count();
        for i in 0..count {
            let clock = group(main).timers.clock(i);
            let sample = *times.get_or_insert_with(runtime::event_clock_times);
            if let Ok(now) = time(clock, process, sample) {
                expire(main, i, now);
            }
        }
    }
}

fn expire(main: usize, index: usize, now: u128) {
    let Some((to, info)) = group(main).timers.due(index, now) else {
        return;
    };
    let process = owner(main);
    let signal = info.signal;
    let set_bit = wire::bit(signal);
    let mut candidate = None;
    let mut found = false;
    for context in DYNAMIC_USER_CONTEXT_START..CONTEXT_COUNT {
        if !live(context, process) || to.is_some_and(|id| id != tid(context)) {
            continue;
        }
        found = true;
        if let Waiting::Signal {
            set,
            info: destination,
        } = thread(context).wait
            && set & set_bit != 0
            && queue().cancel(context)
        {
            let info = group(main).timers.take(info).unwrap();
            if destination != 0 {
                thread(context).deferred = Some(Deferred::Signal { destination, info });
            }
            wake_one(context, u64::from(signal));
            return;
        }
        if local(context).signal_mask & set_bit == 0 && candidate.is_none() {
            candidate = Some(context)
        }
    }
    if !found || ignored(main, signal) {
        group(main).timers.discard(index);
        return;
    }
    let pending = if let Some(id) = to {
        let Some(c) = find(process, id) else {
            group(main).timers.discard(index);
            return;
        };
        &mut thread(c).pending
    } else {
        &mut group(main).pending
    };
    // A pending standard signal coalesces, but each timer must retain
    // its own overrun count until it can queue the next notification.
    if (signal < 32 && pending.mask() & set_bit != 0) || pending.push(info).is_err() {
        group(main).timers.retry(index);
        return;
    }
    if let Some(c) = candidate {
        interrupt(c);
    }
}
