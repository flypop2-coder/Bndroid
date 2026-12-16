//! The controller exclusively owns the scanout descriptor. No APK gets
//! the device grants. The descriptor sent to the app has a sealed size.
use super::input::{Event, HEIGHT, WIDTH};
pub use bndr_abi::android::display::{KEY as KEYBOARD, TOUCH as POINTER};
use bndr_abi::android::display::{PRESENT, TASK};
use bndr_binder::{FAILED, Result};
use std::fs::File;
use std::os::{
    fd::{AsRawFd, FromRawFd},
    unix::fs::FileExt,
};
fn error() -> i32 {
    -std::io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or(libc::EIO)
}
pub struct Device(pub File);
impl Device {
    pub fn new() -> Result<Self> {
        let raw = unsafe {
            libc::syscall(
                libc::SYS_memfd_create,
                c"bndroid-preview".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if raw < 3 {
            return Err(FAILED);
        }
        let fd = unsafe { File::from_raw_fd(raw as i32) };
        let seals = libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL;
        if unsafe { libc::ftruncate(fd.as_raw_fd(), (WIDTH * HEIGHT * 4).into()) } != 0
            || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_ADD_SEALS, seals) } != 0
        {
            return Err(error());
        }
        Ok(Self(fd))
    }
    // Read only the caller's one sealed surface. A positional read copies
    // the pixels without ever aliasing a concurrently writable APK mapping.
    pub fn copy_pixels(&self, target: &mut [[u8; 4]]) -> bool {
        self.0.read_exact_at(target.as_flattened_mut(), 0).is_ok()
    }

    pub fn task(&self, op: i32) -> Result<i32> {
        let n = unsafe { libc::ioctl(self.0.as_raw_fd(), TASK as _, op as libc::c_ulong) };
        if n < 0 { Err(error()) } else { Ok(n) }
    }
    pub fn acknowledge(&self, op: i32) -> Result {
        if self.task(op)? == 1 {
            Ok(())
        } else {
            Err(FAILED)
        }
    }
    pub fn present(&self, placement: i32) -> Result {
        if unsafe { libc::ioctl(self.0.as_raw_fd(), PRESENT as _, placement as libc::c_ulong) } == 0
        {
            Ok(())
        } else {
            Err(error())
        }
    }
    pub fn next(&self, queue: u64) -> Result<Option<Event>> {
        let mut event = Event::default();
        if unsafe { libc::ioctl(self.0.as_raw_fd(), queue as _, &mut event) } < 0 {
            let e = error();
            if e == -libc::EAGAIN {
                return Ok(None);
            }
            return Err(e);
        }
        Ok(Some(event))
    }
}
