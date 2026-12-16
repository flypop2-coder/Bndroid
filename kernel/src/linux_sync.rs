//! Linux thread flags, futex identities and deadline calculations without
//! scheduler or page-table side effects.
pub const EINVAL: i64 = 22;
pub const EAGAIN: i64 = 11;

/// Android init sets RLIMIT_NICE to 40. Only threads in the caller's
/// process participate. No nice value selects a realtime scheduling class.
pub const MIN_NICE: i8 = -20;
pub const NICE_LIMIT: u64 = (20 - MIN_NICE) as u64;

#[derive(Clone, Copy, Default)]
pub struct Niceness {
    value: i8,
    credit: u8,
}

impl Niceness {
    pub const NORMAL: Self = Self {
        value: 0,
        credit: 0,
    };

    pub fn value(self) -> i8 {
        self.value
    }

    pub fn set(&mut self, requested: i32) -> Result<(), i64> {
        let value = requested.clamp(i32::from(MIN_NICE), 19) as i8;
        if self.value != value {
            self.value = value;
            self.credit = 0;
        }
        Ok(())
    }

    /// Bound interference between siblings without depriving a background
    /// thread of progress. An uncontended thread always runs at full speed.
    pub fn eligible(&mut self, best: Self) -> bool {
        if self.value <= best.value || best.value > 0 {
            return true;
        }
        let period = 20 + 3 * self.value.abs_diff(best.value);
        self.credit += 20;
        if self.credit < period {
            return false;
        }
        self.credit -= period;
        true
    }
}

pub const CLONE_VM: u64 = 0x100;
pub const CLONE_FS: u64 = 0x200;
pub const CLONE_FILES: u64 = 0x400;
pub const CLONE_SIGHAND: u64 = 0x800;
pub const CLONE_THREAD: u64 = 0x10000;
pub const CLONE_SYSVSEM: u64 = 0x40000;
pub const CLONE_SETTLS: u64 = 0x80000;
pub const CLONE_PARENT_SETTID: u64 = 0x100000;
pub const CLONE_CHILD_CLEARTID: u64 = 0x200000;
pub const CLONE_CHILD_SETTID: u64 = 0x1000000;

/// RTC seconds sampled with an architectural counter. The RTC sets the Unix
/// epoch; elapsed counter ticks supply subsecond time without repeated RTC
/// reads causing jumps. Initial accuracy is limited by the one-second RTC.
#[derive(Clone, Copy)]
pub struct RealtimeAnchor {
    pub seconds: u64,
    pub counter: u64,
}
impl RealtimeAnchor {
    pub fn timespec(self, now: u64, frequency: u64) -> Option<[u8; 16]> {
        let mut bytes =
            crate::linux_abi::monotonic_timespec(now.wrapping_sub(self.counter), frequency)?;
        let elapsed = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        let seconds = i64::try_from(self.seconds.checked_add(elapsed)?).ok()?;
        bytes[..8].copy_from_slice(&seconds.to_le_bytes());
        Some(bytes)
    }
    pub fn deadline(self, seconds: i64, nanos: i64, frequency: u64) -> Result<u64, i64> {
        if seconds < 0 || !(0..1_000_000_000).contains(&nanos) || frequency == 0 {
            return Err(EINVAL);
        }
        if (seconds as u64) < self.seconds {
            return Ok(self.counter); // Already expired before this anchor.
        }
        deadline(
            (seconds as u64 - self.seconds) as i64,
            nanos,
            frequency,
            self.counter,
            false,
        )
    }
}

pub fn validate_clone(flags: u64) -> Result<(), i64> {
    const REQUIRED: u64 =
        CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD | CLONE_SYSVSEM;
    const OPTIONAL: u64 =
        CLONE_SETTLS | CLONE_PARENT_SETTID | CLONE_CHILD_CLEARTID | CLONE_CHILD_SETTID;
    if flags & REQUIRED != REQUIRED || flags & !(REQUIRED | OPTIONAL) != 0 {
        return Err(EINVAL);
    }
    Ok(())
}

/// Convert a relative wait's remaining ticks without overflowing a 64-bit
/// nanosecond total. Use the same wraparound ordering as the wakeup queue.
pub fn remaining_timespec(now: u64, deadline: u64, frequency: u64) -> [u8; 16] {
    let mut bytes = [0; 16];
    if frequency > 0 && !crate::time::deadline_reached(now, deadline) {
        let ticks = deadline.wrapping_sub(now);
        let seconds = ticks / frequency;
        let nanos = (u128::from(ticks % frequency) * 1_000_000_000 / u128::from(frequency)) as u64;
        bytes[..8].copy_from_slice(&seconds.to_le_bytes());
        bytes[8..].copy_from_slice(&nanos.to_le_bytes());
    }
    bytes
}

#[test]
fn remaining_time_handles_expiry_wrap_and_large_timeouts() {
    assert_eq!(remaining_timespec(20, 20, 2), [0; 16]);
    assert_eq!(remaining_timespec(21, 20, 2), [0; 16]);
    let ticks = remaining_timespec(u64::MAX - 1, 1, 2);
    assert_eq!(ticks[..8], 1u64.to_le_bytes());
    assert_eq!(ticks[8..], 500_000_000u64.to_le_bytes());
    let large = remaining_timespec(0, i64::MAX as u64, 1);
    assert_eq!(large[..8], i64::MAX.to_le_bytes());
}

/// CLOCK_MONOTONIC counter deadline. Round upward to avoid early expiry.
pub fn deadline(
    seconds: i64,
    nanos: i64,
    frequency: u64,
    now: u64,
    absolute: bool,
) -> Result<u64, i64> {
    if seconds < 0 || !(0..1_000_000_000).contains(&nanos) || frequency == 0 {
        return Err(EINVAL);
    }
    let ns = seconds as u128 * 1_000_000_000 + nanos as u128;
    let ticks = ns
        .checked_mul(frequency as u128)
        .ok_or(EINVAL)?
        .div_ceil(1_000_000_000);
    if ticks > i64::MAX as u128 {
        return Err(EINVAL);
    }
    if absolute {
        Ok(ticks as u64)
    } else {
        Ok(now.wrapping_add(ticks as u64))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Wait {
    /// Shared keys use a retained memory-file inode and byte offset. Private
    /// keys use a generation-qualified process and virtual address.
    pub shared: bool,
    pub process: u64,
    pub address: u64,
    pub bitset: u32,
    pub deadline: Option<u64>,
}

// Context numbers include kernel workers and process leaders. Walk just
// the selected contexts in ascending order without allocating on wake.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WakeMask([u64; 8]);

impl WakeMask {
    const BITS: usize = core::mem::size_of::<Self>() * 8;

    fn insert(&mut self, context: usize) {
        self.0[context / 64] |= 1 << (context % 64);
    }

    pub fn count_ones(self) -> u32 {
        self.0.into_iter().map(u64::count_ones).sum()
    }
}

impl Iterator for WakeMask {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        let (index, word) = self
            .0
            .iter_mut()
            .enumerate()
            .find(|(_, word)| **word != 0)?;
        let offset = word.trailing_zeros() as usize;
        *word &= *word - 1;
        Some(index * 64 + offset)
    }
}

pub const APK_THREAD_SLOTS: usize = if crate::memory::LARGE_GUEST {
    // Leave room for the overlap between app initialization, media
    // workers, and a new renderer. Stacks are allocated only on clone.
    // The wake bitmap also needs slots for kernel and process leaders.
    480
} else if cfg!(feature = "apk-demand-paging") {
    224
} else {
    96
};

pub struct FutexQueue<const N: usize> {
    slots: [Option<Wait>; N],
}
impl<const N: usize> Default for FutexQueue<N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<const N: usize> FutexQueue<N> {
    pub const fn new() -> Self {
        assert!(N <= WakeMask::BITS);
        Self { slots: [None; N] }
    }
    pub fn insert(&mut self, context: usize, wait: Wait) -> Result<(), i64> {
        if wait.process == 0 || !wait.address.is_multiple_of(4) || wait.bitset == 0 {
            return Err(EINVAL);
        }
        let slot = self.slots.get_mut(context).ok_or(EINVAL)?;
        if slot.is_some() {
            return Err(EAGAIN);
        }
        *slot = Some(wait);
        Ok(())
    }
    pub fn cancel(&mut self, context: usize) -> bool {
        self.slots[context].take().is_some()
    }
    pub fn wake(&mut self, process: u64, address: u64, count: u32, bitset: u32) -> WakeMask {
        self.wake_key((false, process, address), count, bitset)
    }
    pub fn wake_key(&mut self, key: (bool, u64, u64), count: u32, bitset: u32) -> WakeMask {
        let (shared, process, address) = key;
        let mut selected = WakeMask::default();
        let mut remaining = count;
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if remaining == 0 {
                break;
            }
            if slot.is_some_and(|w| {
                w.shared == shared
                    && w.process == process
                    && w.address == address
                    && w.bitset & bitset != 0
            }) {
                *slot = None;
                selected.insert(index);
                remaining -= 1;
            }
        }
        selected
    }
    /// Wake first, then transfer remaining waiters without changing their
    /// deadlines or bitsets. The caller serializes comparison and this update.
    pub fn requeue(
        &mut self,
        process: u64,
        source: u64,
        target: u64,
        wake_count: u32,
        move_count: u32,
    ) -> (WakeMask, u32) {
        self.requeue_keys(
            (false, process, source),
            (false, process, target),
            wake_count,
            move_count,
        )
    }
    pub fn requeue_keys(
        &mut self,
        source: (bool, u64, u64),
        target: (bool, u64, u64),
        wake_count: u32,
        move_count: u32,
    ) -> (WakeMask, u32) {
        let selected = self.wake_key(source, wake_count, !0);
        let mut moved = 0;
        for wait in self.slots.iter_mut().flatten() {
            if moved == move_count {
                break;
            }
            if (wait.shared, wait.process, wait.address) == source {
                (wait.shared, wait.process, wait.address) = target;
                moved += 1;
            }
        }
        (selected, moved)
    }
    pub fn expire(&mut self, now: u64) -> WakeMask {
        let mut selected = WakeMask::default();
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if slot.is_some_and(|w| {
                w.deadline
                    .is_some_and(|end| crate::time::deadline_reached(now, end))
            }) {
                *slot = None;
                selected.insert(index);
            }
        }
        selected
    }
    pub fn len(&self) -> usize {
        self.slots.iter().flatten().count()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected(indices: &[usize]) -> WakeMask {
        let mut mask = WakeMask::default();
        for &i in indices {
            mask.insert(i);
        }
        assert_eq!(mask.count_ones() as usize, indices.len());
        assert!(mask.eq(indices.iter().copied()));
        mask
    }

    #[test]
    fn niceness_caps_weight_and_allows_restoring_normal() {
        let mut nice = Niceness::NORMAL;
        assert_eq!(NICE_LIMIT, 40);
        let mut foreground = Niceness::NORMAL;
        foreground.set(-2).unwrap();
        assert_eq!(foreground.value(), -2);
        assert!(foreground.eligible(Niceness::NORMAL));
        assert_eq!((0..26).filter(|_| nice.eligible(foreground)).count(), 20);
        foreground.set(i32::MIN).unwrap();
        assert_eq!(foreground.value(), -20);
        assert_eq!((0..80).filter(|_| nice.eligible(foreground)).count(), 20);
        assert!(nice.eligible(Niceness::NORMAL));
        nice.set(40).unwrap();
        assert_eq!(nice.value(), 19);
        assert!((0..100).all(|_| nice.eligible(nice)));
        assert_eq!(
            (0..77).filter(|_| nice.eligible(Niceness::NORMAL)).count(),
            20
        );
        nice.set(0).unwrap();
        assert!((0..77).all(|_| nice.eligible(Niceness::NORMAL)));
    }
    #[test]
    fn shared_keys_separate_private_addresses_and_requeue_between_files() {
        let mut q = FutexQueue::<4>::new();
        q.insert(
            0,
            Wait {
                shared: true,
                process: 9,
                address: 4,
                bitset: 1,
                deadline: Some(20),
            },
        )
        .unwrap();
        q.insert(
            1,
            Wait {
                shared: false,
                process: 9,
                address: 4,
                bitset: 1,
                deadline: Some(20),
            },
        )
        .unwrap();
        assert_eq!(
            q.requeue_keys((true, 9, 4), (true, 10, 8), 0, 3),
            (selected(&[]), 1)
        );
        assert_eq!(q.wake_key((true, 9, 4), 4, !0), selected(&[]));
        assert_eq!(q.wake_key((true, 10, 8), 4, !0), selected(&[0]));
        assert_eq!(q.wake(9, 4, 4, !0), selected(&[1]));
        assert!(q.is_empty());
    }
    #[test]
    fn rtc_epoch_and_counter_share_read_and_absolute_wait_time() {
        let anchor = RealtimeAnchor {
            seconds: 1_800_000_000,
            counter: u64::MAX - 4,
        };
        let value = anchor.timespec(10, 10).unwrap();
        assert_eq!(
            i64::from_le_bytes(value[..8].try_into().unwrap()),
            1_800_000_001
        );
        assert_eq!(
            i64::from_le_bytes(value[8..].try_into().unwrap()),
            500_000_000
        );
        assert_eq!(anchor.deadline(1_800_000_001, 500_000_000, 10), Ok(10));
        assert_eq!(anchor.deadline(1_800_000_001, 500_000_001, 10), Ok(11));
        assert_eq!(anchor.deadline(1, 0, 10), Ok(anchor.counter));
        assert!(anchor.deadline(-1, 0, 10).is_err());
        assert!(anchor.deadline(1_800_000_001, 1_000_000_000, 10).is_err());
        assert!(anchor.deadline(i64::MAX, 0, u64::MAX).is_err());
        assert!(anchor.timespec(10, 0).is_none());
        assert!(
            RealtimeAnchor {
                seconds: i64::MAX as u64,
                counter: 0
            }
            .timespec(10, 10)
            .is_none()
        );
    }
    #[test]
    fn requires_one_shared_thread_group_without_process_fork() {
        let flags = 0x3d0f00;
        assert_eq!(validate_clone(flags), Ok(()));
        for bad in [
            flags | 17,
            flags & !CLONE_VM,
            flags & !CLONE_THREAD,
            flags | 0x40000000,
        ] {
            assert_eq!(validate_clone(bad), Err(EINVAL));
        }
    }
    #[test]
    fn generation_and_bitsets_separate_futex_waiters() {
        let mut q = FutexQueue::<8>::new();
        for (context, process, bitset) in [
            (1, 0x100000002, 1),
            (2, 0x200000002, 1),
            (3, 0x100000002, 2),
        ] {
            q.insert(
                context,
                Wait {
                    shared: false,
                    process,
                    address: 4096,
                    bitset,
                    deadline: None,
                },
            )
            .unwrap();
        }
        assert_eq!(q.wake(0x100000002, 4096, 0, !0), selected(&[]));
        assert_eq!(q.wake(0x100000002, 4096, 8, 1), selected(&[1]));
        assert_eq!(q.wake(0x100000002, 4096, 8, 1), selected(&[]));
        assert_eq!(q.wake(0x100000002, 4096, 1, !0), selected(&[3]));
        assert_eq!(q.len(), 1);
        assert!(q.cancel(2));
        assert!(q.is_empty());
    }
    #[test]
    fn high_contexts_remain_distinct_during_wake_requeue_timeout_and_reuse() {
        let mut q = FutexQueue::<512>::new();
        let wait = Wait {
            shared: false,
            process: 2,
            address: 4096,
            bitset: 3,
            deadline: Some(100),
        };
        for i in [
            0, 63, 64, 95, 127, 128, 223, 255, 256, 319, 320, 383, 384, 447, 448, 492, 511,
        ] {
            q.insert(i, wait).unwrap();
        }
        assert_eq!(q.insert(512, wait), Err(EINVAL));
        assert_eq!(q.requeue(2, 4096, 8192, 2, 2), (selected(&[0, 63]), 2));
        assert_eq!(q.wake(2, 8192, 4, 2), selected(&[64, 95]));
        assert_eq!(q.expire(99), selected(&[]));
        assert_eq!(
            q.expire(100),
            selected(&[
                127, 128, 223, 255, 256, 319, 320, 383, 384, 447, 448, 492, 511
            ])
        );
        q.insert(511, wait).unwrap();
        assert_eq!(q.wake(2, 4096, 1, 1).collect::<alloc::vec::Vec<_>>(), [511]);
        q.insert(492, wait).unwrap();
        assert!(q.cancel(492));
        assert!(q.is_empty());
    }

    #[test]
    fn deadlines_do_not_expire_early_or_reappear_after_cancel() {
        assert_eq!(deadline(0, 1, 62500000, 99, false), Ok(100));
        assert_eq!(deadline(1, 0, 100, 50, true), Ok(100));
        assert!(deadline(i64::MAX, 0, u64::MAX, 0, false).is_err());
        assert!(deadline(-1, 0, 100, 0, false).is_err());
        assert!(deadline(0, 1_000_000_000, 100, 0, false).is_err());
        let mut q = FutexQueue::<4>::new();
        q.insert(
            1,
            Wait {
                shared: false,
                process: 2,
                address: 4096,
                bitset: !0,
                deadline: Some(100),
            },
        )
        .unwrap();
        assert_eq!(q.expire(99), selected(&[]));
        assert_eq!(q.expire(100), selected(&[1]));
        assert_eq!(q.expire(101), selected(&[]));
        q.insert(
            1,
            Wait {
                shared: false,
                process: 2,
                address: 4096,
                bitset: !0,
                deadline: Some(102),
            },
        )
        .unwrap();
        assert!(q.cancel(1));
        assert_eq!(q.expire(102), selected(&[]));
    }
    #[test]
    fn requeue_keeps_owner_deadline_bitset_and_counts_each_waiter_once() {
        let mut q = FutexQueue::<8>::new();
        for (context, process, bitset) in [(1, 2, 1), (2, 2, 2), (3, 2, 4), (4, 3, 1)] {
            q.insert(
                context,
                Wait {
                    shared: false,
                    process,
                    address: 4096,
                    bitset,
                    deadline: Some(100),
                },
            )
            .unwrap();
        }
        assert_eq!(q.requeue(2, 4096, 8192, 1, 2), (selected(&[1]), 2));
        assert_eq!(q.wake(2, 4096, 8, !0), selected(&[]));
        assert_eq!(q.wake(2, 8192, 8, 2), selected(&[2]));
        assert_eq!(q.expire(99), selected(&[]));
        assert_eq!(q.expire(100), selected(&[3, 4]));
        assert!(q.is_empty());
        q.insert(
            0,
            Wait {
                shared: false,
                process: 2,
                address: 4096,
                bitset: 1,
                deadline: None,
            },
        )
        .unwrap();
        assert_eq!(q.requeue(2, 4096, 4096, 0, 8), (selected(&[]), 1));
        assert_eq!(q.wake(2, 4096, 8, !0), selected(&[0]));
    }
}
