//! Event counters and epoll ownership. No user pointers or FileRefs live here:
//! watches do not retain their targets and cannot create reference cycles.
#[cfg(feature = "apk-runtime")]
pub mod inotify;
mod local;
#[cfg(feature = "apk-tcp")]
pub use local::bridge;
#[cfg(feature = "apk-runtime")]
pub use local::inet;
pub mod select;
pub use local::{LOCAL_CAPACITY, LocalKind, RDHUP, messages};
#[cfg(test)]
mod tests;
use alloc::vec::Vec;
use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, Ordering},
};

pub const IN: u32 = 1;
pub const OUT: u32 = 4;
pub const ERR: u32 = 8;
pub const HUP: u32 = 16;
pub const EDGE: u32 = 1 << 31;
pub const ONESHOT: u32 = 1 << 30;
// This table is shared by all processes. Large Android guests can have
// hundreds of Looper eventfd/epoll pairs plus renderer channels. Entries
// are allocated only on creation and retired on last close.
pub const MAX_OBJECTS: usize = if cfg!(feature = "apk-expanded-rootfs") {
    2 * crate::linux_fd::CAPACITY
} else {
    256
};
pub const MAX_WATCHES: usize = 256;
const MAX_TOTAL_WATCHES: usize = 4096;
const MAX_DEPTH: u8 = 5;
const MAX_COUNTER: u64 = u64::MAX - 1;

#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    pub eventfds: u64,
    pub epolls: u64,
    pub timers: u64,
    pub inotify: u64,
    pub watch_adds: u64,
    pub watch_reads: u64,
    pub local: u64,
    pub unix: u64,
    pub tcp: u64,
    pub connects: u64,
    pub accepts: u64,
    pub local_reads: u64,
    pub local_writes: u64,
    pub external: u64,
    pub external_delivered: u64,
    pub closed: u64,
    pub reads: u64,
    pub writes: u64,
    pub delivered: u64,
    pub controls: u64,
    pub live: usize,
    pub watches: usize,
}
struct Watch {
    id: u64,
    target: u64,
    fd: u32,
    mask: u32,
    data: u64,
    armed: bool,
    pending: bool,
}
enum Object {
    Counter {
        value: u64,
        semaphore: bool,
    },
    Epoll {
        watches: Vec<Watch>,
        cursor: usize,
    },
    External {
        key: u64,
    },
    Timer(crate::linux_timerfd::Timer),
    #[cfg(feature = "apk-runtime")]
    Inotify(inotify::Instance),
    Local(local::Endpoint),
}
struct Entry {
    id: u64,
    object: Object,
    notified: u64,
}
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub mask: u32,
    pub data: u64,
    watch: u64,
}
impl Event {
    // AArch64 epoll_event has four padding bytes, unlike packed x86-64.
    pub fn encode(self) -> [u8; 16] {
        let mut b = [0; 16];
        b[..4].copy_from_slice(&self.mask.to_le_bytes());
        b[8..].copy_from_slice(&self.data.to_le_bytes());
        b
    }
}
pub struct Hub {
    #[cfg(feature = "apk-tcp")]
    bridge: bridge::Bridge,
    entries: Vec<Entry>,
    next: u64,
    notification: u64,
    stats: Stats,
    external_revision: u64,
}
impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}
impl Hub {
    pub const fn new() -> Self {
        Self {
            #[cfg(feature = "apk-tcp")]
            bridge: bridge::Bridge::new(),
            entries: Vec::new(),
            next: 1,
            notification: 0,
            external_revision: 0,
            stats: Stats {
                eventfds: 0,
                epolls: 0,
                timers: 0,
                inotify: 0,
                watch_adds: 0,
                watch_reads: 0,
                local: 0,
                unix: 0,
                tcp: 0,
                connects: 0,
                accepts: 0,
                local_reads: 0,
                local_writes: 0,
                external: 0,
                external_delivered: 0,
                closed: 0,
                reads: 0,
                writes: 0,
                delivered: 0,
                controls: 0,
                live: 0,
                watches: 0,
            },
        }
    }
    fn index(&self, id: u64) -> Result<usize, i64> {
        // Tokens increase monotonically. close() preserves entry order.
        self.entries
            .binary_search_by_key(&id, |entry| entry.id)
            .map_err(|_| 9)
    }
    fn token(&mut self) -> Result<u64, i64> {
        let id = self.next;
        self.next = id.checked_add(1).ok_or(75)?;
        Ok(id)
    }
    fn create(&mut self, object: Object) -> Result<u64, i64> {
        if self.entries.len() >= MAX_OBJECTS {
            return Err(23);
        }
        self.entries.try_reserve(1).map_err(|_| 12)?;
        let id = self.token()?;
        self.entries.push(Entry {
            id,
            object,
            notified: 0,
        });
        Ok(id)
    }
    pub fn eventfd(&mut self, value: u32, semaphore: bool) -> Result<u64, i64> {
        let id = self.create(Object::Counter {
            value: value as u64,
            semaphore,
        })?;
        self.stats.eventfds += 1;
        Ok(id)
    }
    pub fn epoll(&mut self) -> Result<u64, i64> {
        let id = self.create(Object::Epoll {
            watches: Vec::new(),
            cursor: 0,
        })?;
        self.stats.epolls += 1;
        Ok(id)
    }
    pub fn timerfd(&mut self, clock: u32) -> Result<u64, i64> {
        let id = self.create(Object::Timer(crate::linux_timerfd::Timer::new(clock)?))?;
        self.stats.timers += 1;
        Ok(id)
    }
    pub fn has_timers(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| matches!(entry.object, Object::Timer(_)))
    }
    pub fn advance_timers(&mut self, monotonic: u128, realtime: u128) {
        for i in 0..self.entries.len() {
            if let Object::Timer(timer) = &mut self.entries[i].object
                && timer.advance(monotonic, realtime)
            {
                self.notify(self.entries[i].id, IN);
            }
        }
    }
    pub fn timer_setting(
        &mut self,
        id: u64,
        monotonic: u128,
        realtime: u128,
    ) -> Result<crate::linux_timerfd::Setting, i64> {
        let i = self.index(id)?;
        let Object::Timer(timer) = &mut self.entries[i].object else {
            return Err(22);
        };
        let changed = timer.advance(monotonic, realtime);
        let setting = timer.setting(monotonic, realtime);
        if changed {
            self.notify(id, IN);
        }
        Ok(setting)
    }
    pub fn set_timer(
        &mut self,
        id: u64,
        flags: u32,
        setting: crate::linux_timerfd::Setting,
        monotonic: u128,
        realtime: u128,
    ) -> Result<crate::linux_timerfd::Setting, i64> {
        let i = self.index(id)?;
        let Object::Timer(timer) = &mut self.entries[i].object else {
            return Err(22);
        };
        let old = timer.set(flags, setting, monotonic, realtime)?;
        if timer.advance(monotonic, realtime) {
            self.notify(id, IN);
        }
        Ok(old)
    }
    pub fn external(&mut self, key: u64) -> Result<u64, i64> {
        let id = self.create(Object::External { key })?;
        self.stats.external += 1;
        Ok(id)
    }
    /// Conservative wake notifications are filtered by the caller's immutable
    /// readiness snapshot. Propagation also rearms edge watches on nested epoll.
    pub fn sync_external(&mut self, revision: u64) {
        if self.external_revision == revision {
            return;
        }
        self.external_revision = revision;
        for i in 0..self.entries.len() {
            if matches!(self.entries[i].object, Object::External { .. }) {
                self.notify(self.entries[i].id, IN | ERR | HUP);
            }
        }
    }
    pub fn can_read(&self, id: u64) -> Result<bool, i64> {
        match self.entries[self.index(id)?].object {
            Object::Counter { value, .. } => Ok(value != 0),
            Object::Timer(ref timer) => Ok(timer.ready()),
            #[cfg(feature = "apk-runtime")]
            Object::Inotify(ref instance) => Ok(instance.ready()),
            _ => Err(22),
        }
    }
    pub fn can_write(&self, id: u64, add: u64) -> Result<bool, i64> {
        if add == u64::MAX {
            return Err(22);
        }
        match self.entries[self.index(id)?].object {
            Object::Counter { value, .. } => Ok(add <= MAX_COUNTER - value),
            _ => Err(22),
        }
    }
    pub fn read(&mut self, id: u64) -> Result<Option<u64>, i64> {
        let i = self.index(id)?;
        if let Object::Timer(timer) = &mut self.entries[i].object {
            let value = timer.read();
            self.stats.reads += u64::from(value.is_some());
            return Ok(value);
        }
        let Object::Counter { value, semaphore } = &mut self.entries[i].object else {
            return Err(22);
        };
        if *value == 0 {
            return Ok(None);
        }
        let result = if *semaphore { 1 } else { *value };
        *value -= result;
        self.stats.reads += 1;
        self.notify(id, OUT);
        Ok(Some(result))
    }
    pub fn write(&mut self, id: u64, add: u64) -> Result<bool, i64> {
        if !self.can_write(id, add)? {
            return Ok(false);
        }
        let i = self.index(id)?;
        let Object::Counter { value, .. } = &mut self.entries[i].object else {
            return Err(22);
        };
        *value += add;
        self.stats.writes += 1;
        self.notify(id, IN);
        Ok(true)
    }
    fn notify(&mut self, id: u64, mask: u32) {
        self.notification = self.notification.wrapping_add(1);
        if self.notification == 0 {
            for e in &mut self.entries {
                e.notified = 0;
            }
            self.notification = 1;
        }
        self.propagate(id, mask);
    }
    fn propagate(&mut self, id: u64, mask: u32) {
        for i in 0..self.entries.len() {
            let e = &mut self.entries[i];
            let Object::Epoll { watches, .. } = &mut e.object else {
                continue;
            };
            let mut changed = false;
            for w in watches {
                if w.target == id && w.armed && w.mask & mask != 0 {
                    w.pending = true;
                    changed = true;
                }
            }
            if changed && e.notified != self.notification {
                e.notified = self.notification;
                let parent = e.id;
                self.propagate(parent, IN);
            }
        }
    }
    fn watches(&self, id: u64) -> Result<(&[Watch], usize), i64> {
        match &self.entries[self.index(id)?].object {
            Object::Epoll { watches, cursor } => Ok((watches, *cursor)),
            _ => Err(22),
        }
    }
    fn graph_depth(&self, i: usize, depths: &mut [u8; MAX_OBJECTS]) -> Result<u8, i64> {
        if depths[i] == 255 {
            return Err(40);
        }
        if depths[i] != 0 {
            return Ok(depths[i] - 1);
        }
        depths[i] = 255;
        let mut depth = 0;
        if let Object::Epoll { watches, .. } = &self.entries[i].object {
            depth = 1;
            for w in watches {
                depth = depth.max(self.graph_depth(self.index(w.target)?, depths)? + 1);
                if depth > MAX_DEPTH {
                    return Err(40);
                }
            }
        }
        depths[i] = depth + 1;
        Ok(depth)
    }
    pub fn control(
        &mut self,
        id: u64,
        operation: u32,
        fd: u32,
        target: u64,
        mask: u32,
        data: u64,
    ) -> Result<(), i64> {
        if id == target {
            return Err(22);
        }
        let nested = matches!(
            self.entries[self.index(target)?].object,
            Object::Epoll { .. }
        );
        let (watches, _) = self.watches(id)?;
        let found = watches
            .iter()
            .position(|w| w.target == target && w.fd == fd);
        if !matches!(operation, 1..=3) {
            return Err(22);
        }
        // Power-management and exclusive wait-queue policies are unsupported.
        if operation != 2 && mask & !(0x3fff | EDGE | ONESHOT) != 0 {
            return Err(22);
        }
        if operation == 1 && found.is_some() {
            return Err(17);
        }
        if operation != 1 && found.is_none() {
            return Err(2);
        }
        if operation == 1
            && (watches.len() >= MAX_WATCHES || self.stats().watches >= MAX_TOTAL_WATCHES)
        {
            return Err(28);
        }
        let i = self.index(id)?;
        let token = if operation == 1 { self.token()? } else { 0 };
        let Object::Epoll { watches, .. } = &mut self.entries[i].object else {
            unreachable!()
        };
        match operation {
            1 => {
                watches.try_reserve(1).map_err(|_| 12)?;
                watches.push(Watch {
                    id: token,
                    target,
                    fd,
                    mask: mask | ERR | HUP,
                    data,
                    armed: true,
                    pending: true,
                });
            }
            2 => {
                watches.remove(found.unwrap());
            }
            3 => {
                let w = &mut watches[found.unwrap()];
                w.mask = mask | ERR | HUP;
                w.data = data;
                w.armed = true;
                w.pending = true;
            }
            _ => unreachable!(),
        }
        // Adding a non-epoll leaf cannot create a cycle or another level.
        if operation == 1 && nested {
            let mut depths = [0; MAX_OBJECTS];
            for at in 0..self.entries.len() {
                if let Err(error) = self.graph_depth(at, &mut depths) {
                    let Object::Epoll { watches, .. } = &mut self.entries[i].object else {
                        unreachable!()
                    };
                    watches.pop();
                    return Err(error);
                }
            }
        }
        self.stats.controls += 1;
        self.notify(id, IN);
        Ok(())
    }
    // Resolve only the requested subtree. The registration check bounds
    // recursion, and per-query memoization visits each shared epoll once.
    // Never reuse results between callers with different Binder snapshots.
    fn ready_at(
        &self,
        at: usize,
        external: &impl Fn(u64) -> u32,
        memo: &mut [u8; MAX_OBJECTS],
    ) -> u32 {
        match &self.entries[at].object {
            Object::Counter { value, .. } => {
                (if *value > 0 { IN } else { 0 }) | if *value < MAX_COUNTER { OUT } else { 0 }
            }
            #[cfg(feature = "apk-runtime")]
            Object::Inotify(instance) => {
                if instance.ready() {
                    IN
                } else {
                    0
                }
            }
            Object::Local(endpoint) => self.local_mask(endpoint),
            Object::External { key } => external(*key),
            Object::Timer(timer) => {
                if timer.ready() {
                    IN
                } else {
                    0
                }
            }
            Object::Epoll { watches, .. } => {
                if memo[at] == 0 {
                    let readable = watches.iter().any(|w| {
                        w.armed
                            && (w.mask & EDGE == 0 || w.pending)
                            && self.index(w.target).is_ok_and(|child| {
                                self.ready_at(child, external, memo) & w.mask != 0
                            })
                    });
                    memo[at] = 1 + u8::from(readable);
                }
                if memo[at] == 2 { IN } else { 0 }
            }
        }
    }
    pub fn epoll_ready(&self, id: u64) -> Result<bool, i64> {
        self.epoll_ready_using(id, |_| 0)
    }
    pub fn mask_using(&self, id: u64, external: impl Fn(u64) -> u32) -> Result<u32, i64> {
        Ok(self.ready_at(self.index(id)?, &external, &mut [0; MAX_OBJECTS]))
    }
    pub fn epoll_ready_using(&self, id: u64, external: impl Fn(u64) -> u32) -> Result<bool, i64> {
        self.watches(id)?;
        Ok(self.mask_using(id, external)? != 0)
    }
    pub fn prepare(&self, id: u64, maximum: usize) -> Result<Vec<Event>, i64> {
        self.prepare_using(id, maximum, |_| 0)
    }
    pub fn prepare_using(
        &self,
        id: u64,
        maximum: usize,
        external: impl Fn(u64) -> u32,
    ) -> Result<Vec<Event>, i64> {
        if maximum == 0 {
            return Err(22);
        }
        let (watches, cursor) = self.watches(id)?;
        let mut result = Vec::new();
        result
            .try_reserve_exact(maximum.min(watches.len()))
            .map_err(|_| 12)?;
        let mut memo = [0; MAX_OBJECTS];
        for at in 0..watches.len() {
            let w = &watches[(at + cursor) % watches.len()];
            if !w.armed || w.mask & EDGE != 0 && !w.pending {
                continue;
            }
            let mask = self.ready_at(self.index(w.target)?, &external, &mut memo) & w.mask;
            if mask != 0 {
                result.push(Event {
                    mask,
                    data: w.data,
                    watch: w.id,
                });
                if result.len() == maximum {
                    break;
                }
            }
        }
        Ok(result)
    }
    pub fn commit(&mut self, id: u64, event: Event) -> Result<(), i64> {
        let i = self.index(id)?;
        let Object::Epoll { watches, cursor } = &mut self.entries[i].object else {
            return Err(22);
        };
        let at = watches.iter().position(|w| w.id == event.watch).ok_or(2)?;
        let w = &mut watches[at];
        let target = w.target;
        w.pending = false;
        if w.mask & ONESHOT != 0 {
            w.armed = false;
        }
        *cursor = (at + 1) % watches.len();
        self.stats.delivered += 1;
        if self
            .index(target)
            .is_ok_and(|i| matches!(self.entries[i].object, Object::External { .. }))
        {
            self.stats.external_delivered += 1;
        }
        Ok(())
    }
    /// Return queued handles so last-close cannot re-enter the hub lock.
    pub fn close(&mut self, id: u64) -> messages::Queue {
        let Ok(i) = self.index(id) else {
            return messages::Queue::default();
        };
        let mut retired = messages::Queue::default();
        if let Object::Local(endpoint) = self.entries.remove(i).object {
            #[cfg(feature = "apk-tcp")]
            self.bridge.close(id);
            self.local_closed(&endpoint);
            retired = endpoint.messages;
        }
        for e in &mut self.entries {
            if let Object::Epoll { watches, .. } = &mut e.object {
                watches.retain(|w| w.target != id);
            }
        }
        self.stats.closed += 1;
        retired
    }
    pub fn stats(&self) -> Stats {
        Stats {
            live: self.entries.len(),
            watches: self
                .entries
                .iter()
                .map(|e| match &e.object {
                    Object::Epoll { watches, .. } => watches.len(),
                    _ => 0,
                })
                .sum(),
            ..self.stats
        }
    }
}
struct Device {
    busy: AtomicBool,
    hub: UnsafeCell<Hub>,
}
unsafe impl Sync for Device {}
static DEVICE: Device = Device {
    busy: AtomicBool::new(false),
    hub: UnsafeCell::new(Hub::new()),
};
pub fn with<R>(f: impl FnOnce(&mut Hub) -> R) -> R {
    while DEVICE
        .busy
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    struct Unlock;
    impl Drop for Unlock {
        fn drop(&mut self) {
            DEVICE.busy.store(false, Ordering::Release);
        }
    }
    let _unlock = Unlock;
    f(unsafe { &mut *DEVICE.hub.get() })
}
