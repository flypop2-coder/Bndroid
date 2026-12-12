//! POSIX process-owned record locks on the private volume. There is one
//! process per volume and private file descriptions cannot be transferred.
//! Threads and separate opens share this owner. F_GETLK never reports the
//! caller's own lock, and F_SETLKW has no competing owner to wait for.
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
            start: start as u64,
            end: end as u64,
            kind,
        })
    }
}

#[derive(Default)]
pub(super) struct Ranges(Vec<Lock>);

impl Ranges {
    fn apply(&mut self, edit: Lock) -> Result<(), i64> {
        // An overwrite can split a range in two, then insert one new range.
        // Commit only after coalescing, so allocation failures are atomic.
        let mut next = Vec::new();
        next.try_reserve_exact(self.0.len() + 2).map_err(|_| 12)?;
        for &lock in &self.0 {
            if lock.end <= edit.start || lock.start >= edit.end {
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
        next.sort_unstable_by_key(|lock| lock.start);
        next.dedup_by(|right, left| {
            if left.end == right.start && left.kind == right.kind {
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

impl Volume {
    pub fn record_lock(
        &mut self,
        file: &FileRef,
        command: u64,
        bytes: &mut [u8; 32],
    ) -> Result<u64, i64> {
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
        let entry = &mut self.entries[index];
        let request = Lock::decode(bytes, file.position(), entry.length())?;
        if command == 5 && request.kind != UNLOCK {
            bytes[..2].copy_from_slice(&UNLOCK.to_le_bytes());
            return Ok(0);
        }
        if !matches!(command, 6 | 7) {
            return Err(22);
        }
        if (request.kind == WRITE && !file.writable()) || (request.kind == READ && !file.readable())
        {
            return Err(9);
        }
        entry.locks.apply(request)?;
        self.lock_updates = self.lock_updates.saturating_add(1);
        Ok(0)
    }

    /// POSIX releases this process's record locks on close of any ordinary
    /// descriptor for this inode, including implicit close by dup3.
    pub(crate) fn unlock_inode(&mut self, inode: u64) {
        if let Ok(index) = self.by_inode(inode) {
            self.entries[index].locks.0.clear();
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
                start: 7,
                end: END,
                kind: READ
            })
        );
        assert_eq!(
            Lock::decode(&bytes(WRITE, 2, 3, -4), 4, 8),
            Ok(Lock {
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
            start: 0,
            end: END,
            kind: READ,
        };
        let edit = Lock {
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
    fn private_process_locks_follow_inode_until_close_or_replacement() {
        let mut table = Table::standard().unwrap();
        table.private = Volume::new("org.example").unwrap();
        let path = Path::normalize("", "/data/user/0/org.example/files/db").unwrap();
        let rw = table
            .open_private(&path, 0x42, 0o600, 1, no_resize)
            .unwrap();
        let ro = table.open_private(&path, 0, 0, 2, no_resize).unwrap();
        let file = table.file(rw).unwrap();
        let other = table.file(ro).unwrap();
        let mut request = bytes(WRITE, 0, 0x4000_0000, 1);
        let index = table.private.lookup(&path).unwrap();
        assert_eq!(table.private.record_lock(&other, 6, &mut request), Err(9));
        table.private.record_lock(&file, 7, &mut request).unwrap();
        table.private.record_lock(&other, 5, &mut request).unwrap();
        assert_eq!(request, bytes(UNLOCK, 0, 0x4000_0000, 1));
        assert_eq!(table.private.entries[index].locks.0.len(), 1);
        table.duplicate_to(rw, ro, false).unwrap();
        assert!(table.private.entries[index].locks.0.is_empty());
        table
            .private
            .record_lock(&file, 6, &mut bytes(READ, 0, 0, 0))
            .unwrap();
        table.private.unlink(&path, false, 3).unwrap();
        assert_eq!(table.private.entries[index].locks.0.len(), 1);
        table.close(ro).unwrap();
        assert!(table.private.entries[index].locks.0.is_empty());
        assert!(!file.executable_backing());
    }
}
