//! Read through two shared aliases after close, then exercise private
//! copy-on-write and discard using only a read-only file descriptor.
use core::{
    ffi::CStr,
    ptr::null_mut,
    sync::atomic::{AtomicU32, Ordering::SeqCst},
};
use libc::*;

const SIZE: usize = size_of::<u32>();
const RW: i32 = PROT_READ | PROT_WRITE;
const RX: i32 = PROT_READ | PROT_EXEC;

fn view(fd: i32, prot: i32, flags: i32) -> *mut c_void {
    // SAFETY: a page-aligned address is chosen by the kernel.
    unsafe { mmap(null_mut(), SIZE, prot, flags, fd, 0) }
}
fn release(ptr: *mut c_void) -> bool {
    // SAFETY: internal callers pass a fresh four-byte mapping exactly once.
    ptr == MAP_FAILED || unsafe { munmap(ptr, SIZE) == 0 }
}
fn denied(fd: i32, prot: i32, flags: i32) -> bool {
    let address = view(fd, prot, flags);
    if address != MAP_FAILED {
        release(address);
        return false;
    }
    // SAFETY: read this thread's errno immediately after failure.
    unsafe { *__errno() == EACCES }
}

pub fn shared(path: &CStr) -> bool {
    // SAFETY: open creates a fresh app-private file. Hold both mappings
    // through the atomic accesses and release each even on a failed check.
    unsafe {
        let fd = open(path.as_ptr(), O_CREAT | O_EXCL | O_RDWR | O_CLOEXEC, 0o600);
        if fd < 0 {
            return false;
        }
        if ftruncate(fd, SIZE as i64) != 0 {
            close(fd);
            return false;
        }
        let a = view(fd, RW, MAP_SHARED | MAP_POPULATE);
        let b = view(fd, RW, MAP_SHARED | MAP_POPULATE);
        let mut ok = close(fd) == 0 && a != MAP_FAILED && b != MAP_FAILED && a != b;
        if ok {
            let first = AtomicU32::from_ptr(a.cast());
            let second = AtomicU32::from_ptr(b.cast());
            ok = first.fetch_add(41, SeqCst) == 0
                && second.fetch_add(1, SeqCst) == 41
                && first.load(SeqCst) == 42;
        }
        ok &= release(a);
        ok &= release(b);
        ok
    }
}

pub fn private(path: &CStr) -> bool {
    // SAFETY: no write occurs before mprotect succeeds. Read only from
    // initialized words. Always close the descriptor and every mapping.
    unsafe {
        let fd = open(path.as_ptr(), O_RDONLY | O_CLOEXEC);
        if fd < 0 {
            return false;
        }
        let mapping = view(fd, PROT_READ, MAP_PRIVATE);
        let word = mapping.cast::<u32>();
        let mut ok = mapping != MAP_FAILED
            && word.read_volatile() == 42
            && denied(fd, RW, MAP_SHARED)
            && denied(fd, RX, MAP_PRIVATE)
            && mprotect(mapping, SIZE, RW) == 0;
        if ok {
            word.write_volatile(77);
            let mut original = 0u32;
            ok = word.read_volatile() == 77
                && pread(fd, (&raw mut original).cast(), SIZE, 0) == SIZE as isize
                && original == 42
                && mprotect(mapping, SIZE, RX) == -1
                && *__errno() == EACCES;
        }
        ok &= close(fd) == 0;
        ok = ok && madvise(mapping, SIZE, MADV_DONTNEED) == 0 && word.read_volatile() == 42;
        ok &= release(mapping);
        ok
    }
}
