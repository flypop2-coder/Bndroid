//! Standalone Android ABI memory, proc, clock and mapping checks.
#![deny(unsafe_op_in_unsafe_fn)]
mod pages;
mod process;
mod remap;
use bndroid_abi_probes::{
    errno,
    memory::{PAGE, RW},
    rejected, report,
};
use libc::*;
use std::{mem, ptr, thread};
const PRIVATE: i32 = MAP_PRIVATE | MAP_ANONYMOUS;
const INVALID: usize = 0x4008_0000;
const HUGE: usize = 257 * 1024 * 1024;
const EXPEDITED: i32 = 1 << 3;
const REGISTER: i32 = 1 << 4;
const REGISTRATIONS: i32 = 1 << 9;
fn barrier(op: i32, flags: i32) -> i32 {
    // SAFETY: scalar membarrier requests have no guest buffers.
    unsafe { syscall(SYS_membarrier, op, flags, 0) as i32 }
}

struct Region {
    base: *mut u8,
    len: usize,
}
impl Region {
    fn new(at: usize, len: usize, flags: i32) -> Self {
        // SAFETY: An unused anonymous region or MAP_FIXED_NOREPLACE.
        // Only callers holding a region replace a subrange explicitly.
        assert_eq!(flags & MAP_FIXED, 0);
        let base = unsafe { mmap(ptr::without_provenance_mut(at), len, RW, flags, -1, 0) };
        assert_ne!(base, MAP_FAILED, "mapping errno {}", errno());
        Self {
            base: base.cast(),
            len,
        }
    }
    fn at(&self, index: usize) -> *mut u8 {
        assert!(index < self.len);
        self.base.wrapping_add(index)
    }
    fn write(&self, index: usize, value: u8) {
        // SAFETY: caller only writes pages retained with write permission.
        unsafe {
            self.at(index).write_volatile(value);
        }
    }
    fn read(&self, index: usize) -> u8 {
        // SAFETY: caller only reads a live subrange of this region.
        unsafe { self.at(index).read_volatile() }
    }
    fn protect(&self, index: usize, len: usize, permission: i32) {
        assert!(index.checked_add(len).unwrap() <= self.len);
        // SAFETY: no borrowed slices into the mapping.
        assert_eq!(
            unsafe { mprotect(self.at(index).cast(), len, permission) },
            0
        );
    }
    fn fill(&self, value: u8) {
        // SAFETY: called before any split protection or move.
        unsafe {
            ptr::write_bytes(self.base, value, self.len);
        }
    }
}
impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: all operations leave this guard as sole owner, including
        // intentionally unmapped holes. No new mappings reuse those holes.
        assert_eq!(unsafe { munmap(self.base.cast(), self.len) }, 0);
    }
}
fn affinity() {
    let mut cpus = [0u64, 42];
    // SAFETY: storage has space for both words, including the canary.
    unsafe {
        assert_eq!(syscall(SYS_sched_getaffinity, 0, 16, cpus.as_mut_ptr()), 8);
        assert_eq!(cpus, [1, 42]);
        rejected!(
            syscall(SYS_sched_getaffinity, 0, 7, cpus.as_mut_ptr()),
            EINVAL
        );
        assert_eq!(syscall(SYS_sched_setaffinity, 0, 8, cpus.as_ptr()), 0);
        cpus[0] = 2;
        rejected!(syscall(SYS_sched_setaffinity, 0, 8, cpus.as_ptr()), EINVAL);
    }
    assert_ne!(barrier(0, 0) & REGISTER, 0);
    rejected!(barrier(EXPEDITED, 0), EPERM);
    assert_eq!(barrier(REGISTER, 0), 0);
    assert_eq!(barrier(REGISTRATIONS, 0), REGISTER);
    rejected!(barrier(EXPEDITED, 1), EINVAL);
}
fn low_memory() {
    const SIZE: usize = 64 * 1024 * 1024;
    let low = Region::new(0x0200_0000, SIZE, PRIVATE);
    let address = low.base as usize;
    assert!(address >= 0x8000_0000 && address + SIZE <= 0x1_0000_0000);
    for at in (0..SIZE).step_by(PAGE) {
        assert_eq!(low.read(at), 0);
        low.write(at, (at / PAGE) as u8);
    }
    for at in (0..SIZE).step_by(PAGE) {
        assert_eq!(low.read(at), (at / PAGE) as u8);
    }
    // SAFETY: fixed replacement targets the guard's hole. Rejected
    // requests use known guest-reserved ranges with no Rust references.
    unsafe {
        assert_eq!(msync(low.base.cast(), SIZE, MS_SYNC), 0);
        low.protect(0, PAGE, PROT_READ);
        rejected!(getrandom(low.base.cast(), 16, 0), EFAULT);
        low.protect(0, PAGE, RW);
        let hole = low.at(PAGE).cast();
        assert_eq!(munmap(hole, PAGE), 0);
        rejected!(msync(low.base.cast(), 3 * PAGE, 0), ENOMEM);
        assert_eq!(mmap(hole, PAGE, RW, PRIVATE | MAP_FIXED, -1, 0), hole);
        assert_eq!((low.read(PAGE), low.read(2 * PAGE)), (0, 2));
        rejected!(msync(low.at(1).cast(), PAGE, 0), EINVAL);
        rejected!(msync(low.base.cast(), PAGE, MS_ASYNC | MS_SYNC), EINVAL);
        for (at, len, mode) in [
            (INVALID, PAGE, PRIVATE | MAP_FIXED),
            (0xffff_f000, 2 * PAGE, PRIVATE | MAP_FIXED),
            (0, HUGE, PRIVATE),
        ] {
            assert_eq!(
                mmap(ptr::without_provenance_mut(at), len, RW, mode, -1, 0),
                MAP_FAILED
            );
            assert_eq!(errno(), ENOMEM);
        }
        rejected!(msync(ptr::without_provenance_mut(INVALID), PAGE, 0), ENOMEM);
    }
    // Leave the complete 64 MiB owner for process reaping.
    mem::forget(low);
}
fn worker(address: usize) -> usize {
    assert_eq!(barrier(EXPEDITED, 0), 0);
    // SAFETY: the joined worker is the sole writer to a page-aligned
    // shared word. The parent keeps the mapping until after join.
    unsafe {
        assert_eq!(getpriority(PRIO_PROCESS, 0), 7);
        assert_eq!(setpriority(PRIO_PROCESS, 0, 0), 0);
        ptr::with_exposed_provenance_mut::<u32>(address).write_volatile(0x1234_abcd);
    }
    address
}
fn priorities() {
    let shared = Region::new(0x0400_0000, PAGE, MAP_SHARED | MAP_ANONYMOUS);
    let address = shared.base.expose_provenance();
    assert!(address < 0x1_0000_0000);
    // SAFETY: no concurrent Rust references to the shared word, only
    // the joined worker may write it.
    unsafe {
        assert_eq!(shared.base.cast::<u32>().read_volatile(), 0);
        rejected!(madvise(shared.base.cast(), PAGE, MADV_WIPEONFORK), EINVAL);
        rejected!(setpriority(PRIO_PROCESS, 0, -8), EACCES);
        assert_eq!(setpriority(PRIO_PROCESS, 0, -2), 0);
        assert_eq!(getpriority(PRIO_PROCESS, 0), -2);
        rejected!(setpriority(PRIO_PROCESS, 0, -3), EACCES);
        assert_eq!(getpriority(PRIO_PROCESS, 0), -2);
        assert_eq!(setpriority(PRIO_PROCESS, getpid() as u32, 7), 0);
        assert_eq!(getpriority(PRIO_PROCESS, 0), 7);
        rejected!(setpriority(PRIO_PROCESS, 0x7fff_ffff, 7), ESRCH);
        let result = thread::spawn(move || worker(address)).join().unwrap();
        assert_eq!(result, address);
        assert_eq!(shared.base.cast::<u32>().read_volatile(), 0x1234_abcd);
        assert_eq!(getpriority(PRIO_PROCESS, 0), 7);
        assert_eq!(setpriority(PRIO_PROCESS, 0, 0), 0);
        assert_eq!(msync(shared.base.cast(), PAGE, MS_SYNC), 0);
    }
}
fn main() {
    affinity();
    process::check();
    pages::check();
    remap::fixed();
    low_memory();
    priorities();
    report("ART_MEMORY_OK low_64m=1 protections=1 holes=1 shared_threads=1 kernel_isolation=1");
}
