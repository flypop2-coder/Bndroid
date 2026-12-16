//! Private process requests. Keep the variadic Bionic ABI here and expose
//! typed, bounded operations to Android domain services.
pub mod shared;
use bndr_abi::android;
use bndr_binder::{FAILED, Result};
fn call(op: u64, a: u64, b: u64, c: u64, d: u64) -> Result<i32> {
    let n = unsafe { libc::prctl(op as i32, a, b, c, d) };
    if n < 0 {
        Err(-std::io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or(libc::EIO))
    } else {
        Ok(n)
    }
}
pub fn request_worker(slot: usize) -> Result {
    call(android::installer::workers::REQUEST, slot as u64, 0, 0, 0).map(|_| ())
}
pub fn request_renderer() -> Result {
    call(android::installer::webview::REQUEST, 0, 0, 0, 0).map(|_| ())
}
/// A query never submits audio. The caller owns each packet until the
/// kernel copies the entire period into a free DMA slot.
pub fn playback(packet: Option<&[i16; android::audio::FRAMES * 2]>) -> Result<i32> {
    call(
        android::audio::PLAYBACK,
        packet.map_or(0, |s| s.as_ptr() as u64),
        0,
        0,
        0,
    )
}
/// One anonymous image with stable length. Closing the sender or any
/// recipient drops only that reference. No frame or device fd is shared.
pub fn image_file(bytes: usize) -> Result<std::os::fd::OwnedFd> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let raw = unsafe {
        libc::syscall(
            libc::SYS_memfd_create,
            c"bndroid-image".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if raw < 0 {
        return Err(bndr_binder::NO_MEMORY);
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw as i32) };
    let seals = libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL;
    if unsafe { libc::ftruncate(fd.as_raw_fd(), bytes as libc::off_t) } != 0
        || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_ADD_SEALS, seals) } != 0
    {
        return Err(bndr_binder::NO_MEMORY);
    }
    Ok(fd)
}

/// One packet per display event. Both endpoints are nonblocking, so a
/// stalled renderer cannot stall the application manager's Binder loop.
pub fn display_channel() -> Result<[std::os::fd::OwnedFd; 2]> {
    use std::os::fd::{FromRawFd, OwnedFd};
    let mut raw = [-1; 2];
    let flags = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
    // SAFETY: socketpair fills both slots on success and leaves neither
    // descriptor owned by the caller on failure.
    if unsafe { libc::socketpair(libc::AF_UNIX, flags, 0, raw.as_mut_ptr()) } != 0 {
        return Err(-std::io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or(libc::EIO));
    }
    Ok(raw.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) }))
}

pub fn enable_loopback(pid: u32, enabled: bool) -> Result {
    if call(android::SET_APP_LOOPBACK, pid.into(), enabled.into(), 0, 0)? != 0 {
        Err(FAILED)
    } else {
        Ok(())
    }
}
/// Available and total usable RAM from the same allocator snapshot as
/// native app sysinfo(2). No host statistics enter the guest.
pub fn memory() -> Result<(i64, i64)> {
    let mut data = std::mem::MaybeUninit::<libc::sysinfo>::zeroed();
    // SAFETY: sysinfo writes a single native struct and retains no pointer.
    if unsafe { libc::sysinfo(data.as_mut_ptr()) } != 0 {
        return Err(FAILED);
    }
    let data = unsafe { data.assume_init() };
    let bytes = |n: u64| {
        n.checked_mul(data.mem_unit.into())
            .and_then(|n| i64::try_from(n).ok())
            .ok_or(FAILED)
    };
    Ok((bytes(data.freeram)?, bytes(data.totalram)?))
}

pub fn process_memory(pid: i32) -> Result<[i32; 4]> {
    let mut data = [0i32; 4];
    match call(
        android::GET_PROCESS_MEMORY,
        data.as_mut_ptr() as u64,
        pid as u64,
        0,
        0,
    ) {
        Ok(0) => Ok(data),
        Err(e) if e == -libc::ESRCH || e == -libc::EPERM => Ok([0; 4]),
        _ => Err(FAILED),
    }
}
pub fn storage() -> Result<[i64; 2]> {
    snapshot(android::GET_APP_STORAGE)
}
pub fn traffic() -> Result<[i64; 2]> {
    snapshot(android::GET_APP_TRAFFIC)
}
fn snapshot(operation: u64) -> Result<[i64; 2]> {
    let mut counts = [0i64; 2];
    if call(operation, counts.as_mut_ptr() as u64, 0, 0, 0)? != 0 {
        Err(FAILED)
    } else {
        Ok(counts)
    }
}

#[cfg(feature = "paired")]
pub mod clip {
    use super::*;
    use android::clipboard::*;
    pub fn version() -> Result<i32> {
        call(TRANSFER, VERSION, 0, 0, 0)
    }
    pub fn read(version: i32) -> Result<Vec<u8>> {
        let mut bytes = vec![0u8; bndr_sm::android_clip::MAX_BYTES];
        let len = call(
            TRANSFER,
            READ,
            bytes.as_mut_ptr() as u64,
            bytes.len() as u64,
            version as u64,
        )? as usize;
        if len > bytes.len() {
            return Err(FAILED);
        }
        bytes.truncate(len);
        Ok(bytes)
    }
    pub fn write(bytes: &[u8]) -> Result<i32> {
        let address = if bytes.is_empty() {
            0
        } else {
            bytes.as_ptr() as u64
        };
        call(TRANSFER, WRITE, address, bytes.len() as u64, 0)
    }
}
#[cfg(feature = "paired")]
pub mod share {
    use super::*;
    use android::share::*;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    pub fn register(types: i32) -> Result {
        call(TRANSFER, REGISTER, types as u64, 0, 0).map(drop)
    }
    pub fn targets() -> i32 {
        call(TRANSFER, QUERY, 0, 0, 0).unwrap_or(0)
    }
    pub fn cancel() {
        let _ = call(TRANSFER, CANCEL, 0, 0, 0);
    }
    pub fn send_file(fd: &OwnedFd, kind: i32) -> bool {
        call(TRANSFER, SEND_FILE, fd.as_raw_fd() as u64, kind as u64, 0) == Ok(0)
    }
    pub fn send(bytes: &[u8]) -> bool {
        call(TRANSFER, SEND, bytes.as_ptr() as u64, bytes.len() as u64, 0) == Ok(0)
    }
    pub fn kind() -> Result<i32> {
        call(TRANSFER, RECEIVE_FILE, 0, 0, 0)
    }
    pub fn size() -> i32 {
        call(TRANSFER, FILE_SIZE, 0, 0, 0).unwrap_or(-1)
    }
    pub fn open() -> Result<OwnedFd> {
        let fd = call(TRANSFER, OPEN_FILE, 0, 0, 0)?;
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }
    pub fn receive() -> Result<Vec<u8>> {
        let mut bytes = vec![0u8; 16384];
        let n = call(
            TRANSFER,
            RECEIVE,
            bytes.as_mut_ptr() as u64,
            bytes.len() as u64,
            0,
        )? as usize;
        if n > bytes.len() {
            return Err(FAILED);
        }
        bytes.truncate(n);
        Ok(bytes)
    }
}
