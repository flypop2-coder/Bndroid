//! An immutable-size shared memory object created and sealed by the manager.
//! Atomic loads keep guest-owned writes out of ordinary borrowed slices.
use bndr_binder::{NO_MEMORY, Result};
use std::{
    os::fd::{AsRawFd, OwnedFd},
    ptr::NonNull,
    sync::atomic::{AtomicI16, AtomicU8, AtomicU32, Ordering},
};

pub struct Mapping {
    ptr: NonNull<u8>,
    len: usize,
    fd: OwnedFd,
}
impl Mapping {
    pub fn new(len: usize) -> Result<Self> {
        let fd = super::image_file(len)?;
        // SAFETY: the memfd is sealed against growth or shrinkage.
        let raw = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if raw == libc::MAP_FAILED {
            return Err(NO_MEMORY);
        }
        Ok(Self {
            ptr: NonNull::new(raw.cast()).ok_or(NO_MEMORY)?,
            len,
            fd,
        })
    }
    pub fn fd(&self) -> &OwnedFd {
        &self.fd
    }
    pub fn len(&self) -> usize {
        self.len
    }
    fn at<T>(&self, offset: usize) -> *mut T {
        assert!(
            offset.is_multiple_of(align_of::<T>())
                && offset <= self.len
                && size_of::<T>() <= self.len - offset
        );
        // SAFETY: each supported element has alignment <= page alignment.
        unsafe { self.ptr.as_ptr().add(offset).cast() }
    }
    pub fn word(&self, offset: usize) -> &AtomicU32 {
        // SAFETY: at() validates alignment and bounds, the returned
        // reference cannot outlive the mapping.
        unsafe { &*self.at::<AtomicU32>(offset) }
    }
    pub fn u8(&self, offset: usize) -> u8 {
        unsafe { &*self.at::<AtomicU8>(offset) }.load(Ordering::Relaxed)
    }
    pub fn i16(&self, offset: usize) -> i16 {
        unsafe { &*self.at::<AtomicI16>(offset) }.load(Ordering::Relaxed)
    }
    pub fn wake(&self, offset: usize) {
        let addr = self.word(offset).as_ptr();
        // SAFETY: shared aligned word, not a private futex. No borrowed
        // pointer is retained after the call.
        unsafe {
            libc::syscall(libc::SYS_futex, addr, libc::FUTEX_WAKE, 1, 0, 0, 0);
        }
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.ptr.as_ptr().cast(), self.len);
        }
    }
}
