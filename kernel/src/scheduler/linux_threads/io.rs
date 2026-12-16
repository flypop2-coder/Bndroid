//! Blocking eventfd/epoll calls retain the original open file. Timer wakeups
//! inspect readiness only; user copies and consumption run on the owner's stack.
#[cfg(feature = "apk-runtime")]
mod inet;
mod local;
use super::*;
use alloc::vec::Vec;
use bndroid_kernel::{
    linux_fd::{FileRef, Target},
    linux_poll as poll,
};

#[derive(Clone, Copy, Default)]
struct Segment {
    address: u64,
    length: usize,
}
enum Operation {
    Transfer(local::Transfer),
    #[cfg(feature = "apk-runtime")]
    Flock(u32),
    #[cfg(feature = "apk-runtime")]
    Record(bndroid_kernel::linux_private::RecordLock),
    #[cfg(feature = "apk-tcp")]
    Connect,
    #[cfg(feature = "apk-runtime")]
    Accept {
        flags: u64,
    },
    #[cfg(feature = "apk-runtime")]
    Inotify {
        address: u64,
        count: u64,
    },
    Read([Segment; 8]),
    Write(u64),
    Poll {
        address: u64,
        maximum: usize,
    },
    PollFds {
        select: bool,
        entries: Vec<PollEntry>,
    },
}
struct PollEntry {
    index: usize,
    file: Option<FileRef>,
    ignored: bool,
    events: u16,
}
struct Call {
    file: Option<FileRef>,
    operation: Operation,
    deadline: Option<u64>,
    args: [u64; 6],
    owner: u64,
    tid: u32,
}
struct Calls(UnsafeCell<[Option<Call>; CONTEXT_COUNT]>);
unsafe impl Sync for Calls {}
static CALLS: Calls = Calls(UnsafeCell::new([const { None }; CONTEXT_COUNT]));
static BLOCKED: AtomicU64 = AtomicU64::new(0);
static READY: AtomicU64 = AtomicU64::new(0);
static EXPIRED: AtomicU64 = AtomicU64::new(0);
static CANCELLED: AtomicU64 = AtomicU64::new(0);
fn slot(c: usize) -> &'static mut Option<Call> {
    assert!(crate::arch::aarch64::irq_is_masked());
    unsafe { &mut (*CALLS.0.get())[c] }
}
fn file(fd: u64) -> Result<FileRef, i64> {
    crate::process::with_linux_files(|t| t.file(fd))
}
fn insert(f: FileRef, flags: u64) -> Result<u64, i64> {
    crate::process::with_linux_files(|t| t.insert(f, 0, flags & 0x80000 != 0))
}

pub(super) fn dispatch(frame: *mut TrapFrame, r: &[u64; 31]) -> Option<*mut TrapFrame> {
    let result = match r[8] {
        19 => FileRef::try_eventfd(r[0] as u32, r[1] as u32).and_then(|f| insert(f, r[1])),
        20 => FileRef::try_epoll(r[0] as u32).and_then(|f| insert(f, r[0])),
        21 => control(r),
        22 | 441 => return Some(wait_epoll(frame, r)),
        #[cfg(feature = "apk-runtime")]
        25 if r[1] as u32 == 7 => {
            let opened = file(r[0]).ok()?;
            if !matches!(opened.target(), Target::Private { .. }) {
                return None;
            }
            let _ = signals::restart_deadline(frame, r);
            let mut bytes = [0; 32];
            match runtime::copy_in(r[2], &mut bytes).and_then(|()| {
                crate::process::with_linux_files(|t| t.prepare_record_lock(&opened, &bytes))
            }) {
                Ok(lock) => {
                    return Some(run(
                        frame,
                        Call {
                            file: Some(opened),
                            operation: Operation::Record(lock),
                            deadline: None,
                            args: r[..6].try_into().unwrap(),
                            owner: owner(current_running_context()),
                            tid: current_tid() as u32,
                        },
                    ));
                }
                Err(e) => Err(e),
            }
        }
        #[cfg(feature = "apk-runtime")]
        32 => match file(r[0]) {
            Err(error) => Err(error),
            Ok(f) => {
                let _ = signals::restart_deadline(frame, r);
                return Some(run(
                    frame,
                    Call {
                        file: Some(f),
                        operation: Operation::Flock(r[1] as u32),
                        deadline: None,
                        args: r[..6].try_into().unwrap(),
                        owner: owner(current_running_context()),
                        tid: current_tid() as u32,
                    },
                ));
            }
        },
        72 | 73 => return Some(wait_pollfds(frame, r)),
        #[cfg(feature = "art-runtime")]
        85 => FileRef::try_timerfd(r[0] as u32, r[1] as u32).and_then(|f| insert(f, r[1])),
        #[cfg(feature = "art-runtime")]
        86 | 87 => timer_control(r),
        59 | 199 => local::pair(r),
        #[cfg(feature = "apk-runtime")]
        198 if matches!(r[0], 2 | 10) => inet::socket(r),
        #[cfg(feature = "apk-runtime")]
        200..=205 | 242 => match file(r[0]) {
            Err(err) => Err(err),
            Ok(f) if f.uses_unix_hub() && matches!(r[8], 202 | 242) => {
                return Some(inet::accept(frame, r, f));
            }
            Ok(f) if f.uses_unix_hub() => match local::named(&f, r) {
                Ok(None) => return None, // Reserved Android services are path-based.
                Ok(Some(value)) => Ok(value),
                Err(error) => Err(error),
            },
            Ok(f) if !f.is_tcp() && r[8] == 203 => return None,
            #[cfg(feature = "apk-tcp")]
            Ok(f) if f.is_tcp() && r[8] == 203 => return Some(inet::connect(frame, r, f)),
            Ok(f) if f.is_tcp() && matches!(r[8], 202 | 242) => {
                return Some(inet::accept(frame, r, f));
            }
            Ok(f) => inet::control(f, r),
        },
        29 if r[1] == 0x541b => {
            let f = file(r[0]).ok()?;
            #[cfg(feature = "apk-runtime")]
            if matches!(f.target(), Target::Inotify) {
                let result = poll::with(|hub| hub.inotify_bytes(f.poll().unwrap().id))
                    .and_then(|bytes| output(r[2], &(bytes as i32).to_le_bytes()));
                return Some(runtime::complete(frame, result.map_or_else(errno, |_| 0)));
            }
            if !matches!(f.target(), Target::Local { .. }) {
                return None;
            }
            local::available(f, r[2])
        }
        211 | 212 => {
            let f = file(r[0]).ok()?;
            if let Target::Local { kind, .. } = f.target() {
                return Some(local::transfer(frame, r, f, kind));
            }
            return None;
        }
        63..=66 | 206 | 207 => {
            let f = file(r[0]).ok()?;
            #[cfg(feature = "apk-runtime")]
            if matches!(f.target(), Target::Inotify) && r[8] == 63 {
                let _ = signals::restart_deadline(frame, r);
                return Some(run(
                    frame,
                    Call {
                        file: Some(f),
                        operation: Operation::Inotify {
                            address: r[1],
                            count: r[2],
                        },
                        deadline: None,
                        args: r[..6].try_into().unwrap(),
                        owner: owner(current_running_context()),
                        tid: current_tid() as u32,
                    },
                ));
            }
            if let Target::Local { kind, .. } = f.target() {
                return Some(local::transfer(frame, r, f, kind));
            }
            if matches!(r[8], 206 | 207)
                || !matches!(
                    f.target(),
                    Target::EventFd | Target::TimerFd | Target::Epoll
                )
            {
                return None;
            }
            if matches!(f.target(), Target::Epoll)
                || matches!(f.target(), Target::TimerFd) && matches!(r[8], 64 | 66)
            {
                Err(22)
            } else {
                return Some(counter_io(frame, r, f));
            }
        }
        _ => return None,
    };
    wake_ready(crate::arch::aarch64::timer::counter_value());
    Some(runtime::complete(frame, result.unwrap_or_else(errno)))
}
#[cfg(feature = "art-runtime")]
fn timer_control(r: &[u64; 31]) -> Result<u64, i64> {
    use bndroid_kernel::linux_timerfd::Setting;
    let f = file(r[0])?;
    if !matches!(f.target(), Target::TimerFd) {
        return Err(22);
    }
    let id = f.poll().unwrap().id;
    let (monotonic, realtime) = runtime::event_clock_times();
    let (setting, destination) = if r[8] == 86 {
        if r[1] as u32 & !1 != 0 {
            return Err(22);
        }
        let mut bytes = [0; 32];
        runtime::copy_in(r[2], &mut bytes)?;
        let setting = Setting::decode(&bytes)?;
        if r[3] != 0
            && !crate::process::current_user_range_is_writable(runtime::user_address(r[3]), 32)
        {
            return Err(14);
        }
        (
            poll::with(|h| h.set_timer(id, r[1] as u32, setting, monotonic, realtime))?,
            r[3],
        )
    } else {
        // gettime requires an output pointer, including when it is zero.
        let setting = poll::with(|h| h.timer_setting(id, monotonic, realtime))?;
        output(r[1], &setting.encode())?;
        return Ok(0);
    };
    if destination != 0 {
        output(destination, &setting.encode())?;
    }
    Ok(0)
}
fn advance_timers() {
    #[cfg(feature = "art-runtime")]
    if poll::with(|h| h.has_timers()) {
        let (monotonic, realtime) = runtime::event_clock_times();
        poll::with(|h| h.advance_timers(monotonic, realtime));
    }
}
fn control(r: &[u64; 31]) -> Result<u64, i64> {
    let ep = file(r[0])?;
    let target = file(r[2])?;
    if !matches!(ep.target(), Target::Epoll) {
        return Err(22);
    }
    if let Some(binder) = target.binder() {
        bndroid_kernel::linux_binder::with(|router| {
            router.register_poll(
                binder.id,
                owner(current_running_context()),
                current_tid() as u32,
            )
        })?;
    }
    let target = target.poll().ok_or(1)?.id;
    let mut bytes = [0; 16];
    if r[1] as u32 != 2 {
        runtime::copy_in(r[3], &mut bytes)?;
    }
    let mask = u32::from_le_bytes(bytes[..4].try_into().unwrap());
    let data = u64::from_le_bytes(bytes[8..].try_into().unwrap());
    poll::with(|h| {
        h.control(
            ep.poll().unwrap().id,
            r[1] as u32,
            r[2] as u32,
            target,
            mask,
            data,
        )
    })?;
    Ok(0)
}
fn segments(r: &[u64; 31]) -> Result<[Segment; 8], i64> {
    let mut result = [Segment::default(); 8];
    if r[8] == 63 || r[8] == 64 {
        if r[2] < 8 {
            return Err(22);
        }
        result[0] = Segment {
            address: r[1],
            length: 8,
        };
        return Ok(result);
    }
    if r[2] > 1024 {
        return Err(22);
    }
    let mut total = 0u64;
    let mut used = 0;
    let mut remaining = 8;
    for i in 0..r[2] {
        let mut b = [0; 16];
        runtime::copy_in(r[1].checked_add(i * 16).ok_or(14)?, &mut b)?;
        let address = u64::from_le_bytes(b[..8].try_into().unwrap());
        let length = u64::from_le_bytes(b[8..].try_into().unwrap());
        total = total
            .checked_add(length)
            .filter(|n| *n <= i64::MAX as u64)
            .ok_or(22)?;
        if length != 0 && remaining != 0 {
            let n = length.min(remaining as u64) as usize;
            result[used] = Segment { address, length: n };
            used += 1;
            remaining -= n;
        }
    }
    if total < 8 {
        return Err(22);
    }
    Ok(result)
}
fn counter_io(frame: *mut TrapFrame, r: &[u64; 31], file: FileRef) -> *mut TrapFrame {
    let result = (|| {
        let parts = segments(r)?;
        let operation = if matches!(r[8], 63 | 65) {
            Operation::Read(parts)
        } else {
            let mut b = [0; 8];
            let mut at = 0;
            for s in parts {
                if s.length != 0 {
                    runtime::copy_in(s.address, &mut b[at..at + s.length])?;
                    at += s.length;
                }
            }
            let value = u64::from_le_bytes(b);
            if value == u64::MAX {
                return Err(22);
            }
            Operation::Write(value)
        };
        Ok(Call {
            file: Some(file),
            operation,
            deadline: None,
            args: r[..6].try_into().unwrap(),
            owner: owner(current_running_context()),
            tid: current_tid() as u32,
        })
    })();
    // Consume a signal-restored syscall record; eventfd has no timeout to reuse.
    let _ = signals::restart_deadline(frame, r);
    match result {
        Ok(call) => run(frame, call),
        Err(e) => runtime::complete(frame, errno(e)),
    }
}
fn wait_epoll(frame: *mut TrapFrame, r: &[u64; 31]) -> *mut TrapFrame {
    let result = (|| {
        let file = file(r[0])?;
        if !matches!(file.target(), Target::Epoll) {
            return Err(22);
        }
        let maximum = r[2] as i32;
        if maximum <= 0 || maximum > i32::MAX / 16 {
            return Err(22);
        }
        let now = crate::arch::aarch64::timer::counter_value();
        let frequency = crate::arch::aarch64::timer::frequency_hz();
        let deadline = if r[8] == 441 {
            if r[3] == 0 {
                None
            } else {
                let mut b = [0; 16];
                runtime::copy_in(r[3], &mut b)?;
                Some(linux_sync::deadline(
                    i64::from_le_bytes(b[..8].try_into().unwrap()),
                    i64::from_le_bytes(b[8..].try_into().unwrap()),
                    frequency,
                    now,
                    false,
                )?)
            }
        } else {
            let ms = r[3] as i32;
            if ms < 0 {
                None
            } else {
                Some(linux_sync::deadline(
                    ms as i64 / 1000,
                    ms as i64 % 1000 * 1_000_000,
                    frequency,
                    now,
                    false,
                )?)
            }
        };
        let mask = if r[4] == 0 {
            None
        } else {
            if r[5] != 8 {
                return Err(22);
            }
            let mut b = [0; 8];
            runtime::copy_in(r[4], &mut b)?;
            Some(u64::from_le_bytes(b))
        };
        signals::begin_wait_mask(mask);
        Ok(Call {
            file: Some(file),
            operation: Operation::Poll {
                address: r[1],
                maximum: maximum as usize,
            },
            deadline,
            args: r[..6].try_into().unwrap(),
            owner: owner(current_running_context()),
            tid: current_tid() as u32,
        })
    })();
    match result {
        Ok(call) => run(frame, call),
        Err(e) => runtime::complete(frame, errno(e)),
    }
}
// Bionic implements select and pselect using the arm64 pselect6 ABI.
// Save the user's input before sleeping. No timer wakeup reads fd_set,
// pollfd or signal-mask pointers from another process.
fn mask_at(address: u64, size: u64) -> Result<Option<u64>, i64> {
    if address == 0 {
        return Ok(None);
    }
    if size != 8 {
        return Err(22);
    }
    let mut bytes = [0; 8];
    runtime::copy_in(address, &mut bytes)?;
    Ok(Some(u64::from_le_bytes(bytes)))
}

fn read_pair(address: u64) -> Result<[u64; 2], i64> {
    let mut bytes = [0; 16];
    runtime::copy_in(address, &mut bytes)?;
    Ok([
        u64::from_le_bytes(bytes[..8].try_into().unwrap()),
        u64::from_le_bytes(bytes[8..].try_into().unwrap()),
    ])
}

fn wait_pollfds(frame: *mut TrapFrame, r: &[u64; 31]) -> *mut TrapFrame {
    let result = (|| {
        let select = r[8] == 72;
        let count = if select { r[0] } else { r[1] };
        if count > bndroid_kernel::linux_fd::CAPACITY as u64 {
            return Err(22);
        }
        let timeout = if select { r[4] } else { r[2] };
        let deadline = if timeout == 0 {
            None
        } else {
            let [sec, ns] = read_pair(timeout)?;
            Some(linux_sync::deadline(
                sec as i64,
                ns as i64,
                crate::arch::aarch64::timer::frequency_hz(),
                crate::arch::aarch64::timer::counter_value(),
                false,
            )?)
        };
        let mask = if !select {
            mask_at(r[3], r[4])?
        } else if r[5] != 0 {
            let [address, size] = read_pair(r[5])?;
            mask_at(address, size)?
        } else {
            None
        };
        let mut sets = poll::select::Sets::empty(if select { count } else { 0 })?;
        if select && count != 0 {
            for (&addr, set) in r[1..4].iter().zip(sets.arrays()) {
                if addr != 0 {
                    runtime::copy_in(addr, set)?;
                }
            }
        }
        let mut entries = Vec::new();
        entries.try_reserve_exact(count as usize).map_err(|_| 12)?;
        let owner = owner(current_running_context());
        let tid = current_tid() as u32;
        for index in 0..count as usize {
            let (number, events) = if select {
                let events = sets.interest(index);
                if events == 0 {
                    continue;
                }
                (index as i32, events)
            } else {
                let address = r[0].checked_add(index as u64 * 8).ok_or(14)?;
                let mut bytes = [0; 8];
                runtime::copy_in(address, &mut bytes)?;
                (
                    i32::from_le_bytes(bytes[..4].try_into().unwrap()),
                    u16::from_le_bytes(bytes[4..6].try_into().unwrap()),
                )
            };
            let opened = if number < 0 {
                None
            } else {
                file(number as u64)
                    .ok()
                    .filter(|f| f.flags() & 0x200000 == 0)
            };
            if select && opened.is_none() {
                return Err(9);
            }
            if let Some(f) = &opened {
                if matches!(f.target(), Target::UnixDatagram) {
                    return Err(95);
                }
                if let Some(device) = f.binder() {
                    bndroid_kernel::linux_binder::with(|router| {
                        router.register_poll(device.id, owner, tid)
                    })?;
                }
            }
            entries.push(PollEntry {
                index,
                file: opened,
                ignored: number < 0,
                events,
            });
        }
        signals::begin_wait_mask(mask);
        Ok(Call {
            file: None,
            operation: Operation::PollFds { select, entries },
            deadline,
            args: r[..6].try_into().unwrap(),
            owner,
            tid,
        })
    })();
    match result {
        Ok(call) => run(frame, call),
        Err(error) => runtime::complete(frame, errno(error)),
    }
}

fn pollfds_ready(
    call: &Call,
    entries: &[PollEntry],
    select: bool,
    mut emit: impl FnMut(usize, u16) -> Result<(), i64>,
) -> Result<u64, i64> {
    let snapshot = bndroid_kernel::linux_binder::with(|r| r.readiness(call.owner, call.tid));
    poll::with(|h| h.sync_external(snapshot.revision));
    let mut count = 0;
    for entry in entries {
        let mask = if entry.ignored {
            0
        } else if let Some(f) = &entry.file {
            let mut mask = if let Some(source) = f.poll() {
                poll::with(|h| h.mask_using(source.id, |key| snapshot.mask(key)))? as u16
            } else {
                match f.target() {
                    Target::Random => poll::IN as u16,
                    Target::Console => poll::OUT as u16,
                    Target::Control(kind) => f.control().with(|s| {
                        if s.response.is_some() {
                            (poll::IN
                                | if kind == bndroid_kernel::linux_control::Kind::Property {
                                    0x10
                                } else {
                                    0
                                }) as u16
                        } else {
                            poll::OUT as u16
                        }
                    }),
                    _ => (poll::IN | poll::OUT) as u16,
                }
            };
            if mask & 1 != 0 {
                mask |= 0x40;
            }
            if mask & 4 != 0 {
                mask |= 0x100;
            }
            mask & (entry.events | 0x38)
        } else {
            0x20
        };
        if select {
            let bits = poll::select::ready(entry.events, mask);
            count += bits.count_ones() as u64;
            emit(entry.index, bits)?;
        } else {
            count += u64::from(mask != 0);
            emit(entry.index, mask)?;
        }
    }
    Ok(count)
}
fn ready(call: &Call) -> Result<bool, i64> {
    #[cfg(feature = "apk-runtime")]
    if let Operation::Record(lock) = &call.operation {
        return Ok(lock.blocker()?.is_none());
    }
    #[cfg(feature = "apk-runtime")]
    if let Operation::Flock(op) = call.operation {
        return call.file.as_ref().ok_or(9)?.flock_ready(op);
    }
    if let Operation::PollFds { entries, select } = &call.operation {
        return pollfds_ready(call, entries, *select, |_, _| Ok(())).map(|count| count != 0);
    }
    let id = call.file.as_ref().unwrap().poll().unwrap().id;
    if matches!(call.operation, Operation::Poll { .. }) {
        let snapshot = bndroid_kernel::linux_binder::with(|r| r.readiness(call.owner, call.tid));
        return poll::with(|h| {
            h.sync_external(snapshot.revision);
            h.epoll_ready_using(id, |key| snapshot.mask(key))
        });
    }
    match &call.operation {
        #[cfg(feature = "apk-runtime")]
        Operation::Flock(_) | Operation::Record(_) => unreachable!(),
        #[cfg(feature = "apk-runtime")]
        Operation::Inotify { .. } => poll::with(|h| h.can_read(id)),
        Operation::Read(_) => poll::with(|h| h.can_read(id)),
        #[cfg(feature = "apk-runtime")]
        Operation::Accept { .. } => {
            inet::pending(call.file.as_ref().unwrap()).map(|pending| pending.is_some())
        }
        #[cfg(feature = "apk-tcp")]
        Operation::Connect => poll::with(|h| h.bridge_connected(id)),
        Operation::Transfer(op) => op.ready(id),
        Operation::Write(value) => poll::with(|h| h.can_write(id, *value)),
        Operation::Poll { .. } | Operation::PollFds { .. } => unreachable!(),
    }
}
#[inline(never)]
// This code runs with IRQs masked on the reading thread. Never retain a
// mutable poll reference across a potentially faulting userspace copy.
#[cfg(feature = "apk-runtime")]
fn read_inotify(id: u64, address: u64, count: u64) -> Result<Option<u64>, i64> {
    let mut bytes = [0; poll::inotify::RECORD_SIZE];
    let mut total = 0;
    loop {
        let room = (count - total).min(bytes.len() as u64) as usize;
        let size = match poll::with(|hub| hub.peek_inotify(id, &mut bytes[..room])) {
            Ok(Some(size)) => size,
            Ok(None) if total == 0 => return Ok(None),
            Err(error) if total == 0 => return Err(error),
            _ => break,
        };
        if let Err(error) = address
            .checked_add(total)
            .ok_or(14)
            .and_then(|dest| output(dest, &bytes[..size]))
        {
            if total == 0 {
                return Err(error);
            }
            break;
        }
        poll::with(|hub| hub.consume_inotify(id))?;
        total += size as u64;
        if total == count {
            break;
        }
    }
    Ok(Some(total))
}

// A process can have multiple threads waiting for byte ranges. Follow
// only live dependencies on this same mount. No process state is borrowed
// while inspecting a different blocked call.
#[cfg(feature = "apk-runtime")]
fn lock_cycle(request: &bndroid_kernel::linux_private::RecordLock) -> Result<bool, i64> {
    let Some(first) = request.blocker()? else {
        return Ok(false);
    };
    // One app and its private processes share a mount.
    let mut owners = [0u32; 1 + bndr_sm::workers::SLOTS];
    owners[0] = first;
    let mut n = 1;
    let mut cursor = 0;
    while cursor < n {
        for c in DYNAMIC_USER_CONTEXT_START..CONTEXT_COUNT {
            let Some(Call {
                operation: Operation::Record(other),
                ..
            }) = slot(c).as_ref()
            else {
                continue;
            };
            if other.owner() != owners[cursor] || !request.same_volume(other) {
                continue;
            }
            if let Ok(Some(next)) = other.blocker() {
                if next == request.owner() {
                    return Ok(true);
                }
                if !owners[..n].contains(&next) && n < owners.len() {
                    owners[n] = next;
                    n += 1;
                }
            }
        }
        cursor += 1;
    }
    Ok(false)
}

#[inline(never)]
fn attempt(call: &mut Call) -> Result<Option<u64>, i64> {
    #[cfg(feature = "apk-runtime")]
    if let Operation::Record(lock) = &call.operation {
        if !file(call.args[0])?.same_description(call.file.as_ref().ok_or(9)?) {
            return Err(9);
        }
        let result = lock.attempt()?;
        if result.is_none() && lock_cycle(lock)? {
            return Err(35);
        }
        return Ok(result);
    }
    #[cfg(feature = "apk-runtime")]
    if let Operation::Flock(op) = call.operation {
        return call.file.as_ref().ok_or(9)?.flock(op);
    }
    advance_timers();
    if let Operation::PollFds { entries, select } = &call.operation {
        let expired = call
            .deadline
            .is_some_and(|end| deadline_reached(crate::arch::aarch64::timer::counter_value(), end));
        if *select {
            let mut output_sets = poll::select::Sets::empty(call.args[0])?;
            let count = pollfds_ready(call, entries, true, |index, mask| {
                output_sets.record(index, mask);
                Ok(())
            })?;
            if count == 0 && !expired {
                return Ok(None);
            }
            for (&addr, set) in call.args[1..4].iter().zip(output_sets.arrays()) {
                if addr != 0 && !set.is_empty() {
                    output(addr, set)?;
                }
            }
            return Ok(Some(count));
        }
        if !expired && !ready(call)? {
            return Ok(None);
        }
        return pollfds_ready(call, entries, false, |index, mask| {
            output(
                call.args[0].checked_add(index as u64 * 8 + 6).ok_or(14)?,
                &mask.to_le_bytes(),
            )
        })
        .map(Some);
    }
    let id = call.file.as_ref().unwrap().poll().unwrap().id;
    match &mut call.operation {
        #[cfg(feature = "apk-runtime")]
        Operation::Flock(_) | Operation::Record(_) => unreachable!(),
        #[cfg(feature = "apk-runtime")]
        Operation::Inotify { address, count } => read_inotify(id, *address, *count),
        #[cfg(feature = "apk-tcp")]
        Operation::Connect => {
            if poll::with(|h| h.bridge_connected(id))? {
                Ok(Some(0))
            } else if call
                .deadline
                .is_some_and(|t| deadline_reached(crate::arch::aarch64::timer::counter_value(), t))
            {
                Err(110)
            } else {
                Ok(None)
            }
        }
        #[cfg(feature = "apk-runtime")]
        Operation::Accept { flags } => inet::accept_ready(
            call.file.as_ref().unwrap(),
            *flags,
            call.args[1],
            call.args[2],
            call.deadline,
        ),
        Operation::Transfer(op) => op.attempt(id, call.deadline),
        Operation::PollFds { .. } => unreachable!(),
        Operation::Read(parts) => {
            let Some(value) = poll::with(|h| h.read(id))? else {
                return Ok(None);
            };
            let bytes = value.to_le_bytes();
            let mut at = 0;
            // Like Linux eventfd, a failed copy after consumption reports
            // EFAULT; no unchecked pointer is ever used on the timer path.
            for s in parts {
                if s.length != 0 {
                    output(s.address, &bytes[at..at + s.length])?;
                    at += s.length;
                }
            }
            Ok(Some(8))
        }
        Operation::Write(value) => Ok(poll::with(|h| h.write(id, *value))?.then_some(8)),
        Operation::Poll { address, maximum } => {
            let snapshot =
                bndroid_kernel::linux_binder::with(|r| r.readiness(call.owner, call.tid));
            let events = poll::with(|h| {
                h.sync_external(snapshot.revision);
                h.prepare_using(id, *maximum, |key| snapshot.mask(key))
            })?;
            if events.is_empty() {
                return Ok(call
                    .deadline
                    .filter(|end| {
                        deadline_reached(crate::arch::aarch64::timer::counter_value(), *end)
                    })
                    .map(|_| 0));
            }
            let mut count = 0;
            for event in events {
                let result = address
                    .checked_add(count * 16)
                    .ok_or(14)
                    .and_then(|a| output(a, &event.encode()));
                if let Err(error) = result {
                    return if count == 0 {
                        Err(error)
                    } else {
                        Ok(Some(count))
                    };
                }
                poll::with(|h| h.commit(id, event))?;
                count += 1;
            }
            Ok(Some(count))
        }
    }
}
fn timeout_destination(call: &Call) -> Option<(u64, u64)> {
    let Operation::PollFds { select, .. } = &call.operation else {
        return None;
    };
    Some((call.args[if *select { 4 } else { 2 }], call.deadline?))
}

fn run(frame: *mut TrapFrame, mut call: Call) -> *mut TrapFrame {
    let result = attempt(&mut call);
    wake_ready(crate::arch::aarch64::timer::counter_value());
    let result = match result {
        // flock and F_SETLKW are independent of the open O_NONBLOCK flag.
        #[cfg(feature = "apk-runtime")]
        Ok(None) if matches!(call.operation, Operation::Flock(_) | Operation::Record(_)) => {
            return suspend(frame, call);
        }
        Ok(None) if call.file.as_ref().is_some_and(|f| f.flags() & 0x800 != 0) => Err(11),
        Ok(None) => return suspend(frame, call),
        Ok(Some(value)) => Ok(value),
        Err(e) => Err(e),
    };
    if result.is_ok()
        && let Some((address, deadline)) = timeout_destination(&call)
    {
        // Linux preserves a completed wait if the timeout was read-only.
        let _ = signals::write_remaining(address, deadline);
    }
    signals::restore_wait_mask();
    runtime::complete(frame, result.unwrap_or_else(errno))
}
fn suspend(frame: *mut TrapFrame, call: Call) -> *mut TrapFrame {
    let c = current_running_context();
    // Deadlines belong to this I/O call, not the futex timeout-result slot.
    if let Err(e) = queue().insert(
        c,
        Wait {
            shared: false,
            process: owner(c),
            address: 0,
            bitset: !0,
            deadline: None,
        },
    ) {
        signals::restore_wait_mask();
        return runtime::complete(frame, errno(e));
    }
    if let Some((address, deadline)) = timeout_destination(&call) {
        signals::note_poll_timeout(address, deadline);
    } else if !matches!(
        call.operation,
        Operation::Poll { .. } | Operation::PollFds { .. }
    ) {
        signals::note_restartable(frame, call.args, call.deadline);
    }
    assert!(slot(c).is_none());
    *slot(c) = Some(call);
    BLOCKED.fetch_add(1, Ordering::Relaxed);
    WAITS.fetch_add(1, Ordering::Relaxed);
    block(frame, ThreadState::Waiting)
}
pub(super) fn wake_ready(now: u64) {
    #[cfg(feature = "apk-tcp")]
    crate::linux_tcp::pump();
    advance_timers();
    for (c, state) in CONTEXTS.iter().enumerate().skip(DYNAMIC_USER_CONTEXT_START) {
        if state.state.load(Ordering::Relaxed) != STATE_WAITING {
            continue;
        }
        let Some(call) = slot(c).as_ref() else {
            continue;
        };
        let ready = ready(call).unwrap_or(true);
        let expired = call.deadline.is_some_and(|end| deadline_reached(now, end));
        if ready || expired {
            assert!(queue().cancel(c));
            wake_one(c, 0);
            WAKES.fetch_add(1, Ordering::Relaxed);
            if ready {
                READY.fetch_add(1, Ordering::Relaxed);
            } else {
                EXPIRED.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}
pub(super) fn complete_ready(frame: *mut TrapFrame) -> Option<*mut TrapFrame> {
    let call = slot(current_running_context()).take()?;
    let next = run(frame, call);
    // A competing consumer can drain a ready fd before this context resumes.
    // Recheck and sleep again instead of returning a false success/EAGAIN.
    Some(next)
}
pub(super) fn cancel(c: usize) {
    if slot(c).take().is_some() {
        CANCELLED.fetch_add(1, Ordering::Relaxed);
    }
}
pub(super) fn evidence() {
    #[cfg(feature = "apk-tcp")]
    crate::linux_tcp::evidence();
    assert!((0..CONTEXT_COUNT).all(|c| slot(c).is_none()));
    let s = poll::with(|h| h.stats());
    crate::kprintln!(
        "LINUX_POLL_OK eventfds={} epolls={} closed={} reads={} writes={} delivered={} controls={} blocked={} ready={} expired={} cancelled={} live={} watches={} external={} external_delivered={} timers={} local={} local_reads={} local_writes={} inotify={} watch_adds={} watch_reads={} tcp={} connects={} accepts={} unix={}",
        s.eventfds,
        s.epolls,
        s.closed,
        s.reads,
        s.writes,
        s.delivered,
        s.controls,
        BLOCKED.load(Ordering::Relaxed),
        READY.load(Ordering::Relaxed),
        EXPIRED.load(Ordering::Relaxed),
        CANCELLED.load(Ordering::Relaxed),
        s.live,
        s.watches,
        s.external,
        s.external_delivered,
        s.timers,
        s.local,
        s.local_reads,
        s.local_writes,
        s.inotify,
        s.watch_adds,
        s.watch_reads,
        s.tcp,
        s.connects,
        s.accepts,
        s.unix
    );
    assert_eq!((s.live, s.watches), (0, 0));
}
