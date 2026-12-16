//! Private POSIX record locks are owned by PID, independent of descriptor
//! aliases. An application's other processes may share reads. A conflicting
//! update never replaces an existing lock or writes partial state.
use super::Volume;
use crate::linux_fd::{FileRef, Target};
use alloc::vec::Vec;

const READ: i16 = 0;
const WRITE: i16 = 1;
const UNLOCK: i16 = 2;
const END: u64 = 1 << 63;
const MAX_LOCKS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lock {
    owner: u32,
    start: u64,
    end: u64, // exclusive
    kind: i16,
}

impl Lock {
    fn decode(bytes: &[u8; 32], position: u64, size: u64) -> Result<Self, i64> {
        let kind = i16::from_le_bytes(bytes[..2].try_into().unwrap());
        let base = match i16::from_le_bytes(bytes[2..4].try_into().unwrap()) {
            0 => 0,
            1 => position,
            2 => size,
            _ => return Err(22),
        };
        let offset = i64::from_le_bytes(bytes[8..16].try_into().unwrap());
        let length = i64::from_le_bytes(bytes[16..24].try_into().unwrap());
        let at = base as i128 + offset as i128;
        if !matches!(kind, READ | WRITE | UNLOCK) || at < 0 {
            return Err(22);
        }
        let (start, end) = match length {
            0 => (at, END as i128),
            1.. => (at, at + length as i128),
            _ => (at + length as i128, at),
        };
        if start < 0 {
            return Err(22);
        }
        if at >= END as i128 || end > END as i128 {
            return Err(75);
        }
        Ok(Self {
            owner: 0,
            start: start as u64,
            end: end as u64,
            kind,
        })
    }
}

#[derive(Default)]
pub(super) struct Ranges(Vec<Lock>);

impl Ranges {
    fn conflict(&self, request: Lock) -> Option<Lock> {
        if request.kind == UNLOCK {
            return None;
        }
        self.0
            .iter()
            .copied()
            .filter(|lock| {
                lock.owner != request.owner
                    && (lock.kind == WRITE || request.kind == WRITE)
                    && lock.start < request.end
                    && request.start < lock.end
            })
            .min_by_key(|lock| (lock.start, lock.owner))
    }
    fn apply(&mut self, edit: Lock) -> Result<(), i64> {
        // An overwrite can split a range in two, then insert one new range.
        // Commit only after coalescing, so allocation failures are atomic.
        let mut next = Vec::new();
        next.try_reserve_exact(self.0.len() + 2).map_err(|_| 12)?;
        for &lock in &self.0 {
            if lock.owner != edit.owner || lock.end <= edit.start || lock.start >= edit.end {
                next.push(lock);
                continue;
            }
            if lock.start < edit.start {
                next.push(Lock {
                    end: edit.start,
                    ..lock
                });
            }
            if edit.end < lock.end {
                next.push(Lock {
                    start: edit.end,
                    ..lock
                });
            }
        }
        if edit.kind != UNLOCK {
            next.push(edit);
        }
        next.sort_unstable_by_key(|lock| (lock.owner, lock.start));
        next.dedup_by(|right, left| {
            if left.owner == right.owner && left.end == right.start && left.kind == right.kind {
                left.end = right.end;
                true
            } else {
                false
            }
        });
        if next.len() > MAX_LOCKS {
            return Err(37); // ENOLCK
        }
        self.0 = next;
        Ok(())
    }
}

/// A sleeping request retains the original inode and absolute byte range.
/// Moving a shared descriptor or truncating the file cannot retarget it.
pub struct RecordLock {
    volume: alloc::rc::Rc<core::cell::RefCell<Volume>>,
    inode: u64,
    request: Lock,
}
impl RecordLock {
    pub(crate) fn prepare(
        volume: &alloc::rc::Rc<core::cell::RefCell<Volume>>,
        owner: u32,
        file: &FileRef,
        bytes: &[u8; 32],
    ) -> Result<Self, i64> {
        let (inode, request) = volume.borrow().request(owner, file, bytes, false)?;
        Ok(Self {
            volume: volume.clone(),
            inode,
            request,
        })
    }
    pub fn owner(&self) -> u32 {
        self.request.owner
    }
    pub fn same_volume(&self, other: &Self) -> bool {
        alloc::rc::Rc::ptr_eq(&self.volume, &other.volume)
    }
    pub fn blocker(&self) -> Result<Option<u32>, i64> {
        let volume = self.volume.borrow();
        let index = volume.by_inode(self.inode)?;
        Ok(volume.entries[index]
            .locks
            .conflict(self.request)
            .map(|l| l.owner))
    }
    pub fn attempt(&self) -> Result<Option<u64>, i64> {
        self.volume
            .borrow_mut()
            .update_lock(self.inode, self.request)
    }
}

impl Volume {
    fn request(
        &self,
        owner: u32,
        file: &FileRef,
        bytes: &[u8; 32],
        query: bool,
    ) -> Result<(u64, Lock), i64> {
        let Target::Private {
            inode,
            directory: false,
        } = file.target()
        else {
            return Err(22);
        };
        if !file.readable() && !file.writable() {
            return Err(9);
        }
        let index = self.by_inode(inode)?;
        let entry = &self.entries[index];
        let mut request = Lock::decode(bytes, file.position(), entry.length())?;
        request.owner = owner;
        if query && request.kind == UNLOCK {
            return Err(22);
        }
        if !query
            && ((request.kind == WRITE && !file.writable())
                || (request.kind == READ && !file.readable()))
        {
            return Err(9);
        }
        Ok((inode, request))
    }

    fn update_lock(&mut self, inode: u64, request: Lock) -> Result<Option<u64>, i64> {
        let index = self.by_inode(inode)?;
        let entry = &mut self.entries[index];
        if entry.locks.conflict(request).is_some() {
            return Ok(None);
        }
        entry.locks.apply(request)?;
        self.lock_updates = self.lock_updates.saturating_add(1);
        Ok(Some(0))
    }

    pub(crate) fn record_lock(
        &mut self,
        owner: u32,
        file: &FileRef,
        command: u64,
        bytes: &mut [u8; 32],
    ) -> Result<u64, i64> {
        let (inode, request) = self.request(owner, file, bytes, command == 5)?;
        if command == 5 {
            let conflict = self.entries[self.by_inode(inode)?].locks.conflict(request);
            if let Some(lock) = conflict {
                let length = if lock.end == END {
                    0
                } else {
                    lock.end - lock.start
                };
                bytes.fill(0);
                bytes[..2].copy_from_slice(&lock.kind.to_le_bytes());
                bytes[8..16].copy_from_slice(&lock.start.to_le_bytes());
                bytes[16..24].copy_from_slice(&length.to_le_bytes());
                bytes[24..28].copy_from_slice(&lock.owner.to_le_bytes());
            } else {
                bytes[..2].copy_from_slice(&UNLOCK.to_le_bytes());
            }
            return Ok(0);
        }
        if !matches!(command, 6 | 7) {
            return Err(22);
        }
        self.update_lock(inode, request)?.ok_or(11)
    }

    /// POSIX releases this process's record locks on close of any ordinary
    /// descriptor for this inode, including implicit close by dup3.
    pub(crate) fn unlock_inode(&mut self, owner: u32, inode: u64) {
        if let Ok(index) = self.by_inode(inode) {
            self.entries[index]
                .locks
                .0
                .retain(|lock| lock.owner != owner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{linux_fd::Table, linux_fs::Path, linux_memfd::MemoryFile};

    fn no_resize(_: &MemoryFile, _: u64) -> Result<u64, i64> {
        panic!("unexpected resize")
    }

    fn bytes(kind: i16, whence: i16, start: i64, len: i64) -> [u8; 32] {
        let mut result = [0; 32];
        result[..2].copy_from_slice(&kind.to_le_bytes());
        result[2..4].copy_from_slice(&whence.to_le_bytes());
        result[8..16].copy_from_slice(&start.to_le_bytes());
        result[16..24].copy_from_slice(&len.to_le_bytes());
        result
    }

    #[test]
    fn arm64_offsets_are_signed_and_zero_length_includes_future_growth() {
        assert_eq!(
            Lock::decode(&bytes(READ, 1, -5, 0), 12, 900),
            Ok(Lock {
                owner: 0,
                start: 7,
                end: END,
                kind: READ
            })
        );
        assert_eq!(
            Lock::decode(&bytes(WRITE, 2, 3, -4), 4, 8),
            Ok(Lock {
                owner: 0,
                start: 7,
                end: 11,
                kind: WRITE
            })
        );
        for invalid in [
            bytes(WRITE, 1, -5, 1),
            bytes(READ, 0, 0, -1),
            bytes(3, 0, 0, 1),
            bytes(READ, 3, 0, 1),
        ] {
            assert_eq!(Lock::decode(&invalid, 4, 12), Err(22));
        }
        assert_eq!(Lock::decode(&bytes(READ, 0, i64::MAX, 2), 0, 0), Err(75));
    }

    #[test]
    fn ranges_split_merge_and_fail_without_losing_the_previous_lock() {
        let mut ranges = Ranges::default();
        let all = Lock {
            owner: 4,
            start: 0,
            end: END,
            kind: READ,
        };
        let edit = Lock {
            owner: 4,
            start: 4,
            end: 9,
            kind: WRITE,
        };
        ranges.apply(all).unwrap();
        ranges.apply(edit).unwrap();
        assert_eq!(
            ranges.0,
            [Lock { end: 4, ..all }, edit, Lock { start: 9, ..all }]
        );
        ranges
            .apply(Lock {
                kind: UNLOCK,
                ..edit
            })
            .unwrap();
        assert_eq!(ranges.0.len(), 2);
        ranges.apply(Lock { kind: READ, ..edit }).unwrap();
        assert_eq!(ranges.0, [all]);
        ranges
            .apply(Lock {
                kind: UNLOCK,
                ..all
            })
            .unwrap();
        for n in 0..MAX_LOCKS as u64 {
            ranges
                .apply(Lock {
                    owner: 4,
                    start: 2 * n,
                    end: 2 * n + 1,
                    kind: WRITE,
                })
                .unwrap();
        }
        let old = ranges.0.clone();
        assert_eq!(ranges.apply(Lock { start: 4096, ..all }), Err(37));
        assert_eq!(ranges.0, old);
    }

    #[test]
    fn shared_volume_has_separate_descriptors_and_pid_owned_locks() {
        let mut app = Table::standard().unwrap();
        let mut worker = Table::standard().unwrap();
        assert_eq!(worker.share_volume(&app, 6), Err(13));
        app.mount(Volume::new("org.example").unwrap(), 4);
        assert_eq!(worker.share_volume(&app, 4), Err(13));
        worker.share_volume(&app, 6).unwrap();
        let path = Path::normalize("", "/data/user/0/org.example/files/db").unwrap();
        let a = app.open_private(&path, 0x42, 0o600, 1, no_resize).unwrap();
        assert!(worker.file(a).is_err());
        let b = worker.open_private(&path, 2, 0, 2, no_resize).unwrap();
        let one = app.file(a).unwrap();
        let two = worker.file(b).unwrap();
        one.set_position(10);
        assert_eq!(two.position(), 0);
        app.record_lock(&one, 6, &mut bytes(READ, 0, 2, 8)).unwrap();
        worker
            .record_lock(&two, 6, &mut bytes(READ, 0, 0, 0))
            .unwrap();
        assert_eq!(
            worker.record_lock(&two, 6, &mut bytes(WRITE, 0, 5, 1)),
            Err(11)
        );
        let mut result = bytes(WRITE, 0, 2, 1);
        worker.record_lock(&two, 5, &mut result).unwrap();
        let mut expected = bytes(READ, 0, 2, 8);
        expected[24..28].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(result, expected);
        two.set_position(9);
        let pending = worker
            .prepare_record_lock(&two, &bytes(WRITE, 1, -7, 1))
            .unwrap();
        assert_eq!(pending.blocker(), Ok(Some(4)));
        assert_eq!(pending.attempt(), Ok(None));
        two.set_position(19);
        assert_eq!(pending.attempt(), Ok(None));
        app.close(a).unwrap();
        assert_eq!(pending.blocker(), Ok(None));
        assert_eq!(pending.attempt(), Ok(Some(0)));
        worker
            .record_lock(&two, 6, &mut bytes(WRITE, 0, 0, 0))
            .unwrap();
        let next = app.open_private(&path, 2, 0, 3, no_resize).unwrap();
        let three = app.file(next).unwrap();
        assert_eq!(
            app.record_lock(&three, 6, &mut bytes(WRITE, 0, 3, 4)),
            Err(11)
        );
        drop(worker);
        app.record_lock(&three, 6, &mut bytes(WRITE, 0, 3, 4))
            .unwrap();
    }

    #[test]
    fn private_process_locks_follow_inode_until_close_or_replacement() {
        let mut table = Table::standard().unwrap();
        table.mount(Volume::new("org.example").unwrap(), 4);
        let path = Path::normalize("", "/data/user/0/org.example/files/db").unwrap();
        let rw = table
            .open_private(&path, 0x42, 0o600, 1, no_resize)
            .unwrap();
        let ro = table.open_private(&path, 0, 0, 2, no_resize).unwrap();
        let file = table.file(rw).unwrap();
        let other = table.file(ro).unwrap();
        let mut request = bytes(WRITE, 0, 0x4000_0000, 1);
        let index = table.volume().lookup(&path).unwrap();
        assert_eq!(table.record_lock(&other, 6, &mut request), Err(9));
        table.record_lock(&file, 7, &mut request).unwrap();
        table.record_lock(&other, 5, &mut request).unwrap();
        assert_eq!(request, bytes(UNLOCK, 0, 0x4000_0000, 1));
        assert_eq!(table.volume().entries[index].locks.0.len(), 1);
        table.duplicate_to(rw, ro, false).unwrap();
        assert!(table.volume().entries[index].locks.0.is_empty());
        table
            .record_lock(&file, 6, &mut bytes(READ, 0, 0, 0))
            .unwrap();
        table.volume().unlink(&path, false, 3).unwrap();
        assert_eq!(table.volume().entries[index].locks.0.len(), 1);
        table.close(ro).unwrap();
        assert!(table.volume().entries[index].locks.0.is_empty());
        assert!(!file.executable_backing());
    }
}
