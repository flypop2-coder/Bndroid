//! Resident-set accounting and clocks for live and joined threads.
use super::{INVALID, PAGE, PRIVATE, RW, Region, process};
use bndroid_abi_probes::{now, rejected, report};
use libc::*;
use std::{hint::black_box, thread};

pub fn nanos(clock: i32) -> i64 {
    let t = now(clock);
    t.tv_sec * 1_000_000_000 + t.tv_nsec
}
pub fn busy(clock: i32, interval: i64) -> i64 {
    let start = nanos(clock);
    let mut sum = 0u64;
    loop {
        for n in 0..10_000 {
            sum = black_box(sum.wrapping_add(n));
        }
        let elapsed = nanos(clock) - start;
        if elapsed >= interval {
            return elapsed;
        }
    }
}
fn clocks() {
    let start = nanos(CLOCK_MONOTONIC);
    busy(CLOCK_THREAD_CPUTIME_ID, 10_000_000);
    let ran = nanos(CLOCK_THREAD_CPUTIME_ID);
    assert!(nanos(CLOCK_PROCESS_CPUTIME_ID) >= ran);
    let cpu = nanos(CLOCK_THREAD_CPUTIME_ID);
    // SAFETY: scalar duration with no concurrent handler.
    assert_eq!(unsafe { usleep(100_000) }, 0);
    assert!(nanos(CLOCK_THREAD_CPUTIME_ID) - cpu < 50_000_000);
    assert!(nanos(CLOCK_MONOTONIC) - start >= 100_000_000);
    let before = nanos(CLOCK_THREAD_CPUTIME_ID);
    let group = nanos(CLOCK_PROCESS_CPUTIME_ID);
    let worker = thread::spawn(|| busy(CLOCK_THREAD_CPUTIME_ID, 80_000_000))
        .join()
        .unwrap();
    assert!(worker >= 80_000_000);
    assert!(nanos(CLOCK_THREAD_CPUTIME_ID) - before < 40_000_000);
    assert!(nanos(CLOCK_PROCESS_CPUTIME_ID) - group >= worker);
}
pub fn check() {
    const COUNT: usize = 1024;
    const SIZE: usize = COUNT * PAGE;
    let region = Region::new(0, SIZE, PRIVATE);
    region.fill(0x5a);
    let before = process::stat_fields()[24];
    // SAFETY: All subranges belong to the region, including a hole
    // deliberately created before the last advisory operation.
    unsafe {
        assert_eq!(madvise(region.base.cast(), SIZE, MADV_DONTNEED), 0);
        let discarded = process::stat_fields()[24];
        assert!(before >= discarded + COUNT as u64 - 8);
        for n in (0..SIZE).step_by(PAGE) {
            assert_eq!((region.read(n), region.read(n + PAGE - 1)), (0, 0));
        }
        assert!(process::stat_fields()[24] >= discarded + COUNT as u64 - 8);
        assert_eq!(madvise(region.base.cast(), SIZE, MADV_DONTNEED), 0);
        assert_eq!(
            syscall(
                SYS_futex,
                region.base,
                FUTEX_WAKE | FUTEX_PRIVATE_FLAG,
                1,
                0usize,
                0,
                0
            ),
            0
        );
        assert_eq!(getrandom(region.at(PAGE).cast(), 32, 0), 32);
        assert_eq!(region.read(PAGE + 32), 0);
        for (pos, protection) in [(2 * PAGE, PROT_READ), (3 * PAGE, PROT_NONE)] {
            region.protect(pos, PAGE, protection);
            assert_eq!(madvise(region.at(pos).cast(), PAGE, MADV_DONTNEED), 0);
            rejected!(getrandom(region.at(pos).cast(), 1, 0), EFAULT);
            if protection == PROT_NONE {
                region.protect(pos, PAGE, RW);
            }
            assert_eq!(region.read(pos), 0);
        }
        assert_eq!(madvise(region.base.cast(), 0, MADV_DONTNEED), 0);
        rejected!(madvise(region.at(1).cast(), PAGE, MADV_DONTNEED), EINVAL);
        rejected!(
            madvise(
                std::ptr::without_provenance_mut(INVALID),
                PAGE,
                MADV_DONTNEED
            ),
            ENOMEM
        );
        region.write(0, 0x7f);
        assert_eq!(munmap(region.at(PAGE).cast(), PAGE), 0);
        rejected!(madvise(region.base.cast(), 3 * PAGE, MADV_DONTNEED), ENOMEM);
        assert_eq!(region.read(0), 0x7f);
    }
    drop(region);
    clocks();
    report(
        "ART_PAGING_OK discard=1 rss=1 zero_fault=1 usercopy=1 protections=1 atomic_failure=1 cpu_time=1",
    );
}
