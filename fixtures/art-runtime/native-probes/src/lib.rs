//! Helpers for standalone Android ABI consumers. Keep the probes independent
//! of the implementation being checked, including Bndroid's kernel bindings.
#![deny(unsafe_op_in_unsafe_fn)]
pub mod binder;
pub mod memory;
use libc::{epoll_event, timespec};
use std::{ffi::CStr, io, os::fd::RawFd, ptr};
pub fn errno() -> i32 {
    io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or_default()
}

/// Validate the return and the thread-local errno without an intervening
/// operation. The macro preserves the call site's location in failure logs.
#[macro_export]
macro_rules! rejected {
    ($value:expr,$expected:expr) => {{
        let value = $value;
        let err = $crate::errno();
        assert_eq!(value, -1);
        assert_eq!(err, $expected);
    }};
}

/// A descriptor deliberately exposed to simultaneous close, reuse and
/// pending waits in the exercising code. Never construct a Rust File
/// or BorrowedFd when a worker may outlive a particular description.
pub struct Fd(RawFd);
impl Fd {
    #[track_caller]
    pub fn take(fd: RawFd) -> Self {
        assert!(fd >= 0, "descriptor error {}", errno());
        Self(fd)
    }
    pub fn raw(&self) -> RawFd {
        self.0
    }
    pub fn open(path: &CStr, flags: i32) -> Self {
        assert_eq!(flags & libc::O_CREAT, 0);
        // SAFETY: NUL-terminated path, no mode argument required.
        Self::take(unsafe { libc::open(path.as_ptr(), flags) })
    }
    pub fn duplicate(&self) -> Self {
        // SAFETY: No pointer arguments. The new descriptor has its own owner.
        Self::take(unsafe { libc::dup(self.0) })
    }
    pub fn event(initial: u32, flags: i32) -> Self {
        // SAFETY: Bionic returns a fresh descriptor on success.
        Self::take(unsafe { libc::eventfd(initial, flags) })
    }
    pub fn epoll(flags: i32) -> Self {
        // SAFETY: Same ownership contract as eventfd.
        Self::take(unsafe { libc::epoll_create1(flags) })
    }
    pub fn watch(&self, op: i32, fd: &Fd, mask: i32, tag: u64) {
        let mut record = epoll_event {
            events: mask as u32,
            u64: tag,
        };
        let data = if op == libc::EPOLL_CTL_DEL {
            ptr::null_mut()
        } else {
            &mut record
        };
        // SAFETY: The operation copies the record before returning.
        assert_eq!(unsafe { libc::epoll_ctl(self.0, op, fd.0, data) }, 0);
    }
    pub fn wait(&self, ms: i32) -> Option<epoll_event> {
        let mut out = epoll_event { events: 0, u64: 0 };
        // SAFETY: out can hold the one requested event.
        match unsafe { libc::epoll_wait(self.0, &mut out, 1, ms) } {
            0 => None,
            1 => Some(out),
            _ => panic!("wait failed: {}", errno()),
        }
    }
    pub fn read(&self) -> u64 {
        read_word(self.0)
    }
    pub fn write(&self, value: u64) {
        write_word(self.0, value)
    }
    pub fn flags(&self, op: i32) -> i32 {
        assert!(matches!(
            op,
            libc::F_GETFD | libc::F_GETFL | libc::F_GET_SEALS
        ));
        // SAFETY: The selected operations have no third argument.
        unsafe { libc::fcntl(self.0, op) }
    }
}
impl Drop for Fd {
    fn drop(&mut self) {
        // SAFETY: This guard owns the descriptor and closes it once.
        assert_eq!(unsafe { libc::close(self.0) }, 0);
    }
}
pub fn read_word(fd: RawFd) -> u64 {
    let mut word = 0_u64;
    // SAFETY: word is a live eight-byte output for the duration of read.
    assert_eq!(unsafe { libc::read(fd, (&raw mut word).cast(), 8) }, 8);
    word
}
pub fn write_word(fd: RawFd, word: u64) {
    // SAFETY: word is an eight-byte input.
    assert_eq!(unsafe { libc::write(fd, (&raw const word).cast(), 8) }, 8);
}
pub const fn duration(nanos: i64) -> timespec {
    timespec {
        tv_sec: nanos / 1_000_000_000,
        tv_nsec: nanos % 1_000_000_000,
    }
}
pub fn now(clock: libc::clockid_t) -> timespec {
    let mut t = duration(0);
    // SAFETY: t is a valid timespec out parameter.
    assert_eq!(unsafe { libc::clock_gettime(clock, &mut t) }, 0);
    assert!((0..1_000_000_000).contains(&t.tv_nsec));
    t
}
pub fn monotonic() -> i64 {
    let t = now(libc::CLOCK_MONOTONIC);
    t.tv_sec * 1_000_000_000 + t.tv_nsec
}
pub fn delay(ms: u32) {
    // SAFETY: no pointers or retained state.
    unsafe {
        libc::usleep(ms * 1000);
    }
}
pub fn report(line: &str) {
    // Emit both delimiters in the same write. A concurrent Android
    // process may have just emitted a partial line on the same terminal.
    let record = format!("\n{line}\n");
    // SAFETY: record stays alive for the entire, synchronous write.
    assert_eq!(
        unsafe { libc::write(libc::STDOUT_FILENO, record.as_ptr().cast(), record.len()) },
        record.len() as isize
    );
}
