//! Android LP64 mapping primitives for independent native tests.
//! File aliases never become Rust slices. Volatile accesses are observable
//! across MAP_SHARED peers, protection changes, discards and file resize.
use crate::{Fd, errno};
use libc::*;
use std::{ffi::CStr, mem, ptr};
pub const PAGE: usize = 4096;
pub const RW: i32 = PROT_READ | PROT_WRITE;
pub const RX: i32 = PROT_READ | PROT_EXEC;
pub const WX: i32 = RW | PROT_EXEC;
pub fn file(name: &CStr, flags: u32) -> Fd {
    // SAFETY: name is terminated, the kernel copies it synchronously.
    Fd::take(unsafe { syscall(SYS_memfd_create, name.as_ptr(), flags) } as i32)
}
pub fn resize(fd: &Fd, bytes: usize) {
    // SAFETY: Only scalar arguments.
    assert_eq!(unsafe { ftruncate(fd.raw(), bytes.try_into().unwrap()) }, 0);
}
pub fn write_at(fd: &Fd, bytes: &[u8], offset: i64) {
    // SAFETY: bytes remain initialized and live during pwrite.
    assert_eq!(
        unsafe { pwrite(fd.raw(), bytes.as_ptr().cast(), bytes.len(), offset) },
        bytes.len() as isize
    );
}
pub fn read_at<const N: usize>(fd: &Fd, offset: i64) -> [u8; N] {
    let mut data = [0u8; N];
    // SAFETY: data has room for the entire read.
    assert_eq!(
        unsafe { pread(fd.raw(), data.as_mut_ptr().cast(), N, offset) },
        N as isize
    );
    data
}
pub fn status(fd: &Fd) -> stat {
    let mut metadata = mem::MaybeUninit::uninit();
    // SAFETY: fstat initializes the complete metadata on success.
    unsafe {
        assert_eq!(fstat(fd.raw(), metadata.as_mut_ptr()), 0);
        metadata.assume_init()
    }
}
pub fn rejected_map(fd: i32, protection: i32, flags: i32, expected: i32) {
    // SAFETY: No fixed address is passed. A valid mapping would be a test failure.
    let value = unsafe { mmap(ptr::null_mut(), PAGE, protection, flags, fd, 0) };
    let error = errno();
    assert_eq!(value, MAP_FAILED);
    assert_eq!(error, expected);
}
pub struct Mapping {
    base: *mut u8,
    len: usize,
}
impl Mapping {
    pub fn new(fd: &Fd, bytes: usize, protection: i32, flags: i32, offset: i64) -> Self {
        Self::hint(fd, bytes, protection, flags, offset, 0)
    }
    pub fn hint(
        fd: &Fd,
        bytes: usize,
        protection: i32,
        flags: i32,
        offset: i64,
        hint: usize,
    ) -> Self {
        assert_eq!(flags & MAP_FIXED, 0);
        // SAFETY: a fresh mapping, the optional address is a hint only.
        let base = unsafe {
            mmap(
                ptr::without_provenance_mut(hint),
                bytes,
                protection,
                flags,
                fd.raw(),
                offset,
            )
        };
        assert_ne!(base, MAP_FAILED, "map failed: {}", errno());
        Self {
            base: base.cast(),
            len: bytes,
        }
    }
    pub fn at(&self, offset: usize) -> *mut u8 {
        assert!(offset < self.len);
        self.base.wrapping_add(offset)
    }
    pub fn byte(&self, offset: usize) -> u8 {
        let at = self.at(offset);
        // SAFETY: Callers access backed readable bytes only. Use an
        // actual guest load, even if another process changed this page.
        let value: u32;
        unsafe {
            core::arch::asm!("ldrb {value:w}, [{at}]",at=in(reg)at,value=out(reg)value,options(nostack,preserves_flags));
        }
        value as u8
    }
    pub fn put(&self, offset: usize, value: u8) {
        let at = self.at(offset);
        // SAFETY: the mapped byte is in bounds and writable by the test.
        unsafe {
            core::arch::asm!("strb {value:w}, [{at}]",at=in(reg)at,value=in(reg)u32::from(value),options(nostack,preserves_flags));
        }
    }
    pub fn check(&self, offset: usize, data: &[u8]) {
        assert!(offset.checked_add(data.len()).unwrap() <= self.len);
        for (i, &byte) in data.iter().enumerate() {
            assert_eq!(self.byte(offset + i), byte);
        }
    }
    pub fn discard(&self, offset: usize, len: usize) {
        assert!(offset.checked_add(len).unwrap() <= self.len);
        // SAFETY: The advised range is part of the guard's allocation.
        assert_eq!(
            unsafe { madvise(self.at(offset).cast(), len, MADV_DONTNEED) },
            0
        );
    }
    pub fn protect(&self, offset: usize, len: usize, protection: i32) {
        assert!(offset.checked_add(len).unwrap() <= self.len);
        // SAFETY: page aligned subrange of the guard.
        assert_eq!(
            unsafe { mprotect(self.at(offset).cast(), len, protection) },
            0
        );
    }
    pub fn split(mut self, offset: usize) -> (Self, Self) {
        assert!(offset > 0 && offset < self.len && offset.is_multiple_of(PAGE));
        let second = Self {
            base: self.at(offset),
            len: self.len - offset,
        };
        self.len = offset;
        (self, second)
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: split guards cover disjoint complete page ranges.
        assert_eq!(unsafe { munmap(self.base.cast(), self.len) }, 0);
    }
}

/// Android arm64 sys/ucontext.h reserves 128 bytes for the signal mask
/// even though Bionic's sigset_t is shorter. Do not use the host layout.
#[repr(C, align(16))]
pub struct UContext {
    pub flags: u64,
    pub link: usize,
    pub stack: stack_t,
    pub mask: sigset_t,
    _reserved: [u8; 128 - size_of::<sigset_t>()],
    pub machine: mcontext_t,
}
const _: () = assert!(mem::offset_of!(UContext, machine) == 176);

pub fn install(signals: &[i32], handler: extern "C" fn(i32, *mut siginfo_t, *mut c_void)) {
    // SAFETY: Bionic copies the action and invokes the extended C ABI.
    unsafe {
        let mut action: sigaction = mem::zeroed();
        action.sa_sigaction = handler as *const () as usize;
        action.sa_flags = SA_SIGINFO;
        assert_eq!(sigemptyset(&mut action.sa_mask), 0);
        for &sig in signals {
            assert_eq!(sigaction(sig, &action, ptr::null_mut()), 0);
        }
    }
}
