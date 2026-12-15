//! Whole-file advisory locks for the APK's private volume. POSIX record
//! locks in the volume have a different lifetime and do not conflict here.
use super::{EBADF, EINVAL, FileRef, Target};
use core::sync::atomic::{AtomicU32, Ordering};

const SH: u32 = 1;
const EX: u32 = 2;
const NB: u32 = 4;
const UN: u32 = 8;

// Each backing inode carries one aggregate. The per-open mode lives in
// Description, so dup shares ownership while independent opens contend.
#[derive(Default)]
pub(crate) struct Locks {
    readers: u32,
    writer: bool,
}

impl Locks {
    pub(crate) fn request(
        &mut self,
        held: &AtomicU32,
        op: u32,
        apply: bool,
    ) -> Result<Option<u64>, i64> {
        let requested = op & !NB;
        if !matches!(requested, SH | EX | UN) {
            return Err(EINVAL);
        }
        let old = held.load(Ordering::Relaxed);
        if old == requested {
            return Ok(Some(0));
        }
        // Linux conversion releases the old lock even if LOCK_NB then
        // reports a conflict. Readiness checks must never change ownership.
        let readers = self.readers - u32::from(old == SH);
        let writer = self.writer && old != EX;
        let blocked = requested != UN && (writer || (requested == EX && readers != 0));
        if apply {
            self.writer = writer || (!blocked && requested == EX);
            self.readers = readers + u32::from(!blocked && requested == SH);
            held.store(
                if blocked || requested == UN {
                    0
                } else {
                    requested
                },
                Ordering::Relaxed,
            );
        }
        if blocked && op & NB != 0 {
            Err(11)
        } else {
            Ok((!blocked).then_some(0))
        }
    }
}

impl FileRef {
    fn lock_request(&self, op: u32, apply: bool) -> Result<Option<u64>, i64> {
        if self.flags() & 0x200000 != 0 {
            return Err(EBADF);
        }
        if !matches!(self.inner().target, Target::Private { .. }) {
            return Err(95);
        }
        let backing = self
            .inner()
            .native_backing
            .as_ref()
            .and_then(Self::memory)
            .ok_or(EBADF)?;
        backing.flock(&self.inner().flock, op, apply)
    }

    pub fn flock(&self, op: u32) -> Result<Option<u64>, i64> {
        self.lock_request(op, true)
    }
    pub fn flock_ready(&self, op: u32) -> Result<bool, i64> {
        self.lock_request(op, false).map(|result| result.is_some())
    }
    pub(super) fn release_flock(&self) {
        if self.inner().flock.load(Ordering::Relaxed) != 0 {
            let _ = self.flock(UN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_fd::Table;
    #[test]
    fn ownership_tracks_open_descriptions_not_descriptors_or_mappings() {
        let mut table = Table::empty();
        let inode = FileRef::try_memory(b"file", 0).unwrap();
        let a = inode.private_view(false, 2).unwrap();
        let b = inode.private_view(false, 2).unwrap();
        let fd = table.insert(a.clone(), 0, false).unwrap();
        let copy = table.duplicate(fd, 0, false).unwrap();
        assert_eq!(a.flock(SH), Ok(Some(0)));
        assert_eq!(table.file(copy).unwrap().flock(SH), Ok(Some(0)));
        assert_eq!(b.flock(SH), Ok(Some(0)));
        assert_eq!(a.flock(EX | NB), Err(11));
        assert_eq!(b.flock(EX), Ok(Some(0)));
        assert_eq!(a.flock(SH), Ok(None));
        assert_eq!(a.flock_ready(SH), Ok(false));
        assert_eq!(b.flock(UN), Ok(Some(0)));
        assert_eq!(a.flock_ready(EX), Ok(true));
        assert_eq!(a.flock(EX), Ok(Some(0)));
        assert_eq!(a.flock(EX | SH), Err(EINVAL));
        table.close(fd).unwrap();
        assert_eq!(b.flock(SH | NB), Err(11));
        table.close(copy).unwrap();
        assert_eq!(b.flock(EX | NB), Ok(Some(0)));
        drop(b);
        assert_eq!(a.flock(EX | NB), Ok(Some(0)));
    }
}
