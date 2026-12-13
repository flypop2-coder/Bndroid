//! Inode watches for the foreground Android session. Only the private volume
//! can resolve a name or produce events. Readers retain no directory handles.
use super::{Hub, IN, Object};
use alloc::{collections::VecDeque, vec::Vec};

pub const ACCESS: u32 = 0x01;
pub const MODIFY: u32 = 0x02;
pub const ATTRIB: u32 = 0x04;
pub const CLOSE_WRITE: u32 = 0x08;
pub const CLOSE_NOWRITE: u32 = 0x10;
pub const OPEN: u32 = 0x20;
pub const MOVED_FROM: u32 = 0x40;
pub const MOVED_TO: u32 = 0x80;
pub const CREATE: u32 = 0x100;
pub const DELETE: u32 = 0x200;
pub const DELETE_SELF: u32 = 0x400;
pub const MOVE_SELF: u32 = 0x800;
const EVENTS: u32 = 0xfff;
const OVERFLOW: u32 = 0x4000;
const IGNORED: u32 = 0x8000;
const ONLYDIR: u32 = 0x0100_0000;
const NOFOLLOW: u32 = 0x0200_0000;
const MASK_CREATE: u32 = 0x1000_0000;
const MASK_ADD: u32 = 0x2000_0000;
const ISDIR: u32 = 0x4000_0000;
const ONESHOT: u32 = 0x8000_0000;
const MAX_INSTANCES: usize = 16;
const MAX_WATCHES: usize = 64;
const MAX_QUEUE: usize = 64;
pub const RECORD_SIZE: usize = 16 + 256;

#[derive(PartialEq, Eq)]
struct Event {
    wd: i32,
    mask: u32,
    cookie: u32,
    name: [u8; 256],
    length: u32,
}

impl Event {
    fn new(wd: i32, mask: u32, cookie: u32, name: &[u8]) -> Self {
        let mut event = Self {
            wd,
            mask,
            cookie,
            name: [0; 256],
            length: 0,
        };
        if !name.is_empty() {
            event.name[..name.len()].copy_from_slice(name);
            event.length = (name.len() as u32 + 1).next_multiple_of(16);
        }
        event
    }
    fn size(&self) -> usize {
        16 + self.length as usize
    }
    fn encode(&self, buffer: &mut [u8]) {
        buffer[0..4].copy_from_slice(&self.wd.to_le_bytes());
        buffer[4..8].copy_from_slice(&self.mask.to_le_bytes());
        buffer[8..12].copy_from_slice(&self.cookie.to_le_bytes());
        buffer[12..16].copy_from_slice(&self.length.to_le_bytes());
        buffer[16..self.size()].copy_from_slice(&self.name[..self.length as usize]);
    }
}

struct Watch {
    inode: u64,
    wd: i32,
    mask: u32,
}

pub(super) struct Instance {
    last: i32,
    watches: Vec<Watch>,
    events: VecDeque<Event>,
}

impl Instance {
    pub(super) fn ready(&self) -> bool {
        !self.events.is_empty()
    }

    fn add(&mut self, inode: u64, directory: bool, flags: u32) -> Result<i32, i64> {
        // The guest volume has no symlinks. Honor IN_DONT_FOLLOW without
        // admitting immutable system paths or any other package's data.
        if inode == 0
            || flags & EVENTS == 0
            || flags & (MASK_CREATE | MASK_ADD) == MASK_CREATE | MASK_ADD
            || flags & !(EVENTS | ONESHOT | MASK_ADD | MASK_CREATE | ONLYDIR | NOFOLLOW) != 0
        {
            return Err(22);
        }
        if flags & ONLYDIR != 0 && !directory {
            return Err(20);
        }
        let mask = flags & (EVENTS | ONESHOT);
        if let Some(watch) = self.watches.iter_mut().find(|watch| watch.inode == inode) {
            if flags & MASK_CREATE != 0 {
                return Err(17);
            }
            watch.mask = if flags & MASK_ADD != 0 {
                watch.mask | mask
            } else {
                mask
            };
            return Ok(watch.wd);
        }
        if self.watches.len() >= MAX_WATCHES {
            return Err(28);
        }
        self.last = self.last.checked_add(1).ok_or(28)?;
        self.watches.push(Watch {
            inode,
            mask,
            wd: self.last,
        });
        Ok(self.last)
    }

    // Pre-reserve one overflow record. A committed filesystem operation
    // never needs an allocation and cannot fail because a reader fell behind.
    fn push(&mut self, event: Event) -> bool {
        if self.events.back() == Some(&event) {
            return false;
        }
        if self.events.len() >= MAX_QUEUE {
            if self.events.back().is_some_and(|e| e.mask == OVERFLOW) {
                return false;
            }
            self.events.push_back(Event::new(-1, OVERFLOW, 0, &[]));
        } else {
            self.events.push_back(event);
        }
        true
    }

    fn remove(&mut self, index: usize) -> bool {
        let wd = self.watches.swap_remove(index).wd;
        self.push(Event::new(wd, IGNORED, 0, &[]))
    }

    fn record(&mut self, inode: u64, mask: u32, cookie: u32, name: &[u8]) -> bool {
        let Some(index) = self.watches.iter().position(|w| w.inode == inode) else {
            return false;
        };
        let watch = &self.watches[index];
        let matched = watch.mask & mask & EVENTS != 0;
        let remove = (matched && watch.mask & ONESHOT != 0) || mask & DELETE_SELF != 0;
        let mut changed = matched && self.push(Event::new(watch.wd, mask, cookie, name));
        if remove {
            changed |= self.remove(index);
        }
        changed
    }
}

impl Hub {
    pub(crate) fn stats_inotify(&self) -> u64 {
        self.stats.inotify
    }

    pub fn inotify(&mut self) -> Result<u64, i64> {
        if self
            .entries
            .iter()
            .filter(|e| matches!(e.object, Object::Inotify(_)))
            .count()
            >= MAX_INSTANCES
        {
            return Err(24);
        }
        let mut watches = Vec::new();
        let mut events = VecDeque::new();
        watches.try_reserve_exact(MAX_WATCHES).map_err(|_| 12)?;
        events.try_reserve_exact(MAX_QUEUE + 1).map_err(|_| 12)?;
        let id = self.create(Object::Inotify(Instance {
            last: 0,
            watches,
            events,
        }))?;
        self.stats.inotify += 1;
        Ok(id)
    }

    fn instance(&mut self, id: u64) -> Result<&mut Instance, i64> {
        let index = self.index(id)?;
        match &mut self.entries[index].object {
            Object::Inotify(state) => Ok(state),
            _ => Err(22),
        }
    }

    pub fn add_watch(
        &mut self,
        id: u64,
        inode: u64,
        directory: bool,
        flags: u32,
    ) -> Result<i32, i64> {
        let wd = self.instance(id)?.add(inode, directory, flags)?;
        self.stats.watch_adds += 1;
        Ok(wd)
    }

    pub fn remove_watch(&mut self, id: u64, wd: i32) -> Result<(), i64> {
        let instance = self.instance(id)?;
        let index = instance.watches.iter().position(|w| w.wd == wd).ok_or(22)?;
        if instance.remove(index) {
            self.notify(id, IN);
        }
        Ok(())
    }

    pub(crate) fn file_event(
        &mut self,
        inode: u64,
        mask: u32,
        directory: bool,
        cookie: u32,
        name: &str,
    ) {
        if self.stats.inotify == 0 || name.len() > 255 {
            return;
        }
        let event = mask
            | if directory && !matches!(mask, MOVE_SELF | DELETE_SELF) {
                ISDIR
            } else {
                0
            };
        for index in 0..self.entries.len() {
            let entry = &mut self.entries[index];
            if let Object::Inotify(state) = &mut entry.object
                && state.record(inode, event, cookie, name.as_bytes())
            {
                let id = entry.id;
                self.notify(id, IN);
            }
        }
    }

    pub fn inotify_bytes(&mut self, id: u64) -> Result<usize, i64> {
        Ok(self.instance(id)?.events.iter().map(Event::size).sum())
    }

    // Return one complete record. The caller copies to userspace outside the
    // global poll lock and only commits after a successful copy.
    pub fn peek_inotify(&mut self, id: u64, out: &mut [u8]) -> Result<Option<usize>, i64> {
        let Some(event) = self.instance(id)?.events.front() else {
            return Ok(None);
        };
        if out.len() < event.size() {
            return Err(22);
        }
        event.encode(out);
        Ok(Some(event.size()))
    }

    pub fn consume_inotify(&mut self, id: u64) -> Result<(), i64> {
        self.instance(id)?.events.pop_front().ok_or(11)?;
        self.stats.watch_reads += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_survive_short_reads_and_rearm_edge_waiters() {
        let mut hub = Hub::new();
        let id = hub.inotify().unwrap();
        let ep = hub.epoll().unwrap();
        hub.control(ep, 1, 4, id, IN | super::super::EDGE, 11)
            .unwrap();
        assert_eq!(hub.add_watch(ep, 12, true, CREATE), Err(22));
        let wd = hub.add_watch(id, 12, true, CREATE | ONLYDIR).unwrap();
        hub.file_event(13, CREATE, true, 0, "other");
        assert_eq!(hub.can_read(id), Ok(false));
        for _ in 0..2 {
            hub.file_event(12, CREATE, true, 0, "data");
        }
        assert_eq!(hub.inotify_bytes(id), Ok(32));
        let event = hub.prepare(ep, 1).unwrap()[0];
        hub.commit(ep, event).unwrap();
        assert!(!hub.epoll_ready(ep).unwrap());
        assert_eq!(hub.mask_using(id, |_| 0), Ok(IN));
        let mut buf = [0xff; 32];
        assert_eq!(hub.peek_inotify(id, &mut buf[..31]), Err(22));
        assert_eq!(hub.peek_inotify(id, &mut buf), Ok(Some(32)));
        assert_eq!(buf[..4], wd.to_le_bytes());
        assert_eq!(buf[4..8], (CREATE | ISDIR).to_le_bytes());
        assert_eq!(buf[12..16], 16u32.to_le_bytes());
        assert_eq!(&buf[16..20], b"data");
        assert_eq!(buf[20..], [0; 12]);
        assert_eq!(hub.inotify_bytes(id), Ok(32));
        hub.consume_inotify(id).unwrap();
        assert_eq!(hub.peek_inotify(id, &mut buf), Ok(None));
        hub.remove_watch(id, wd).unwrap();
        assert_eq!(hub.remove_watch(id, wd), Err(22));
        assert!(hub.epoll_ready(ep).unwrap());
        hub.close(id);
        assert_eq!(hub.stats().watches, 0);
        assert_eq!(hub.inotify_bytes(id), Err(9));
        hub.close(ep);
        assert_eq!(hub.stats().live, 0);
    }

    #[test]
    fn mask_updates_oneshot_and_inode_removal() {
        let mut hub = Hub::new();
        let id = hub.inotify().unwrap();
        assert_eq!(hub.add_watch(id, 7, false, 0), Err(22));
        assert_eq!(
            hub.add_watch(id, 7, false, MASK_CREATE | MASK_ADD | MODIFY),
            Err(22)
        );
        assert_eq!(hub.add_watch(id, 7, false, ONLYDIR | MODIFY), Err(20));
        let wd = hub.add_watch(id, 7, false, ACCESS).unwrap();
        assert_eq!(hub.add_watch(id, 7, false, MASK_CREATE | MODIFY), Err(17));
        assert_eq!(hub.add_watch(id, 7, false, MODIFY), Ok(wd));
        assert_eq!(
            hub.add_watch(id, 7, false, ATTRIB | MASK_ADD | ONESHOT),
            Ok(wd)
        );
        hub.file_event(7, ACCESS, false, 0, "");
        hub.file_event(7, MODIFY, false, 0, "");
        hub.file_event(7, ATTRIB, false, 0, "");
        assert_eq!(hub.remove_watch(id, wd), Err(22));
        let next = hub.add_watch(id, 7, false, OPEN).unwrap();
        hub.file_event(7, DELETE_SELF, false, 0, "");
        assert_eq!(hub.remove_watch(id, next), Err(22));
        let mut buf = [0; 16];
        for (expected, mask) in [(wd, MODIFY), (wd, IGNORED), (next, IGNORED)] {
            assert_eq!(hub.peek_inotify(id, &mut buf), Ok(Some(16)));
            assert_eq!(buf[..4], expected.to_le_bytes());
            assert_eq!(buf[4..8], mask.to_le_bytes());
            hub.consume_inotify(id).unwrap();
        }
        assert_eq!(hub.consume_inotify(id), Err(11));
    }

    #[test]
    fn queue_overflow_is_visible_and_limits_recover_after_close() {
        let mut hub = Hub::new();
        let id = hub.inotify().unwrap();
        for inode in 1..=MAX_WATCHES {
            hub.add_watch(id, inode as u64, false, OPEN).unwrap();
        }
        assert_eq!(hub.add_watch(id, 500, false, OPEN), Err(28));
        for i in 0..3 * MAX_QUEUE {
            hub.file_event(1 + (i % 2) as u64, OPEN, false, 0, "");
        }
        assert_eq!(hub.inotify_bytes(id), Ok((MAX_QUEUE + 1) * 16));
        for _ in 0..MAX_QUEUE {
            hub.consume_inotify(id).unwrap();
        }
        let mut buf = [0; 16];
        assert_eq!(hub.peek_inotify(id, &mut buf), Ok(Some(16)));
        assert_eq!(buf[..4], (-1i32).to_le_bytes());
        assert_eq!(buf[4..8], OVERFLOW.to_le_bytes());
        for _ in 1..MAX_INSTANCES {
            hub.inotify().unwrap();
        }
        assert_eq!(hub.inotify(), Err(24));
        hub.close(id);
        let next = hub.inotify().unwrap();
        assert_eq!(hub.inotify_bytes(next), Ok(0));
    }
}
