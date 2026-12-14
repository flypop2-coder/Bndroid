//! Wire version and Linux facts shared by the service and its native client.
//! The original Android Framework probe is an independent consumer.
use bndr_binder::{FAILED, Result};
use std::ffi::CStr;
pub const SNAPSHOT: u32 = 1;
pub const STOP: u32 = 2;
pub const VERSION: i32 = 1;
pub fn system() -> Result<[String; 3]> {
    let mut uts = std::mem::MaybeUninit::<libc::utsname>::uninit();
    if unsafe { libc::uname(uts.as_mut_ptr()) } != 0 {
        return Err(FAILED);
    }
    let uts = unsafe { uts.assume_init() };
    let name = |s: &[libc::c_char]| -> Result<String> {
        // uname returns NUL-terminated buffers owned by uts.
        let bytes = unsafe { std::slice::from_raw_parts(s.as_ptr().cast::<u8>(), s.len()) };
        CStr::from_bytes_until_nul(bytes)
            .map_err(|_| FAILED)?
            .to_str()
            .map(String::from)
            .map_err(|_| FAILED)
    };
    Ok([
        name(&uts.nodename)?,
        name(&uts.release)?,
        name(&uts.machine)?,
    ])
}
