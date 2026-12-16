//! Bounded POSIX timer state. The scheduler owns one set per process.
//! No user address is retained. Values in sigev_value remain opaque.
use crate::{
    linux_signal::{self as signal, Info},
    linux_timerfd::{Setting, Timer},
};
use alloc::vec::Vec;

const MAX_TIMERS: usize = 128;
pub const SI_TIMER: i32 = -2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    Realtime,
    Monotonic,
    Process,
    Thread(u32),
}
impl Clock {
    pub fn decode(raw: u32, current: u32) -> Result<Self, i64> {
        match raw {
            0 => Ok(Self::Realtime),
            1 | 7 => Ok(Self::Monotonic),
            2 => Ok(Self::Process),
            3 => Ok(Self::Thread(current)),
            8 | 9 => Err(1), // privileged wake alarms
            _ => Err(22),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub thread: Option<u32>,
    signal: u8,
    value: u64,
}
impl Event {
    pub fn decode(bytes: &[u8; 64]) -> Result<Self, i64> {
        let mode = signal::u32_at(bytes, 12);
        if mode == 1 {
            return Ok(Self {
                thread: None,
                signal: 0,
                value: 0,
            });
        }
        let signal = signal::number(signal::u32_at(bytes, 8) as u64)?;
        let thread = match mode {
            0 => None,
            4 => {
                let tid = signal::u32_at(bytes, 16);
                if tid == 0 || tid > i32::MAX as u32 {
                    return Err(22);
                }
                Some(tid)
            }
            _ => return Err(22),
        };
        Ok(Self {
            thread,
            signal,
            value: signal::u64_at(bytes, 0),
        })
    }
}

struct Slot {
    id: u32,
    clock: Clock,
    event: Event,
    timer: Timer,
    queued: bool,
    expirations: u64,
    last_overrun: u32,
}

#[derive(Default)]
pub struct Timers {
    next: u32,
    entries: Vec<Slot>,
}

impl Timers {
    pub const fn new() -> Self {
        Self {
            next: 0,
            entries: Vec::new(),
        }
    }
    pub fn count(&self) -> usize {
        self.entries.len()
    }
    pub fn create(&mut self, clock: Clock, event: Option<Event>) -> Result<u32, i64> {
        if self.entries.len() >= MAX_TIMERS || self.next > i32::MAX as u32 {
            return Err(11);
        }
        let id = self.next;
        self.entries.try_reserve(1).map_err(|_| 12)?;
        self.entries.push(Slot {
            id,
            clock,
            event: event.unwrap_or(Event {
                thread: None,
                signal: 14,
                value: id as u64,
            }),
            timer: Timer::new(1)?,
            queued: false,
            expirations: 0,
            last_overrun: 0,
        });
        self.next += 1;
        Ok(id)
    }
    pub fn index(&self, id: u32) -> Result<usize, i64> {
        self.entries.iter().position(|s| s.id == id).ok_or(22)
    }
    pub fn clock(&self, index: usize) -> Clock {
        self.entries[index].clock
    }
    pub fn delete(&mut self, id: u32) -> Result<(), i64> {
        let at = self.index(id)?;
        self.entries.swap_remove(at);
        Ok(())
    }
    pub fn overrun(&self, id: u32) -> Result<u32, i64> {
        Ok(self.entries[self.index(id)?].last_overrun)
    }
    pub fn get(&mut self, id: u32, now: u128) -> Result<Setting, i64> {
        let at = self.index(id)?;
        let slot = &mut self.entries[at];
        slot.timer.advance(now, 0);
        Ok(slot.timer.setting(now, 0))
    }
    pub fn set(&mut self, id: u32, flags: u32, new: Setting, now: u128) -> Result<Setting, i64> {
        let at = self.index(id)?;
        let slot = &mut self.entries[at];
        let old = slot.timer.set(flags, new, now, 0)?;
        slot.queued = false;
        slot.expirations = 0;
        slot.last_overrun = 0;
        Ok(old)
    }
    /// A ticking interval may have at most one signal queued. Keep counting
    /// missed intervals until the pending signal is actually dequeued.
    pub fn due(&mut self, index: usize, now: u128) -> Option<(Option<u32>, Info)> {
        let slot = &mut self.entries[index];
        slot.timer.advance(now, 0);
        if slot.event.signal == 0 {
            slot.timer.read();
            return None;
        }
        if let Some(n) = slot.timer.read() {
            slot.expirations = slot.expirations.saturating_add(n);
        }
        if slot.queued || slot.expirations == 0 {
            return None;
        }
        slot.queued = true;
        Some((
            slot.event.thread,
            Info {
                signal: slot.event.signal,
                code: SI_TIMER,
                // siginfo's SI_TIMER union shares the pid/uid offsets.
                pid: slot.id,
                uid: 0,
                address: 0,
                value: slot.event.value,
            },
        ))
    }
    pub fn retry(&mut self, index: usize) {
        self.entries[index].queued = false;
    }
    pub fn discard(&mut self, index: usize) {
        let s = &mut self.entries[index];
        s.queued = false;
        s.expirations = 0;
    }
    pub fn discard_signal(&mut self, signal: u8) {
        for s in &mut self.entries {
            if s.event.signal == signal {
                s.queued = false;
                s.expirations = 0;
            }
        }
    }
    pub fn take(&mut self, mut info: Info) -> Option<Info> {
        let at = self.index(info.pid).ok()?;
        let slot = &mut self.entries[at];
        if !slot.queued {
            return None;
        }
        slot.last_overrun = slot.expirations.saturating_sub(1).min(i32::MAX as u64) as u32;
        info.uid = slot.last_overrun;
        slot.queued = false;
        slot.expirations = 0;
        Some(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const INTERVAL: Setting = Setting {
        interval: 20,
        value: 10,
    };

    #[test]
    fn coalescing_preserves_phase_timer_id_and_payload() {
        let mut timers = Timers::new();
        let id = timers
            .create(
                Clock::Monotonic,
                Some(Event {
                    thread: Some(1024),
                    signal: 37,
                    value: 0xabcdef0123456789,
                }),
            )
            .unwrap();
        timers.set(id, 0, INTERVAL, 100).unwrap();
        assert!(timers.due(0, 109).is_none());
        let (tid, info) = timers.due(0, 110).unwrap();
        assert_eq!(tid, Some(1024));
        assert!(timers.due(0, 150).is_none());
        assert_eq!(
            timers.get(id, 151).unwrap(),
            Setting {
                interval: 20,
                value: 19
            }
        );
        let info = timers.take(info).unwrap();
        let encoded = info.encode(false);
        assert_eq!(signal::u32_at(&encoded, 8) as i32, SI_TIMER);
        assert_eq!(signal::u32_at(&encoded, 16), id);
        assert_eq!(signal::u32_at(&encoded, 20), 2);
        assert_eq!(signal::u64_at(&encoded, 24), 0xabcdef0123456789);
        assert_eq!(timers.overrun(id), Ok(2));
        assert!(timers.due(0, 169).is_none());
        assert!(timers.due(0, 170).is_some());
    }

    #[test]
    fn rearm_delete_and_capacity() {
        let mut t = Timers::new();
        let id = t.create(Clock::Process, None).unwrap();
        t.set(id, 1, INTERVAL, 8).unwrap();
        let (_, event) = t.due(0, 10).unwrap();
        assert_eq!(event.signal, 14);
        assert_eq!(t.set(id, 2, INTERVAL, 15), Err(22));
        assert_eq!(t.set(id, 0, Setting::default(), 15).unwrap().value, 15);
        assert!(t.take(event).is_none());
        assert!(t.due(0, 300).is_none());
        t.delete(id).unwrap();
        assert_eq!(t.delete(id), Err(22));
        for _ in 0..MAX_TIMERS {
            t.create(Clock::Realtime, None).unwrap();
        }
        assert_eq!(t.create(Clock::Realtime, None), Err(11));
        assert_eq!(t.index(id), Err(22));
    }

    #[test]
    fn validate_notification_layout_and_clocks() {
        let mut wire = [0; 64];
        assert_eq!(Event::decode(&wire), Err(22));
        wire[8] = 64;
        wire[12] = 4;
        assert_eq!(Event::decode(&wire), Err(22));
        wire[16] = 1;
        assert_eq!(Event::decode(&wire).unwrap().thread, Some(1));
        wire[12] = 1;
        let mut t = Timers::new();
        let id = t
            .create(Clock::Realtime, Some(Event::decode(&wire).unwrap()))
            .unwrap();
        t.set(id, 0, INTERVAL, 100).unwrap();
        assert!(t.due(0, 5500).is_none());
        assert_eq!(t.get(id, 5500).unwrap().value, 10);
        assert_eq!(Clock::decode(3, 351), Ok(Clock::Thread(351)));
        assert_eq!(Clock::decode(7, 351), Ok(Clock::Monotonic));
        assert_eq!(Clock::decode(9, 351), Err(1));
        assert_eq!(Clock::decode(33, 351), Err(22));
    }
}
