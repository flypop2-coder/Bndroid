//! Single-threaded polling adapter for Bndroid's Android service processes.
//! The raw NDK contract lives in sys. A Handle owns exactly one strong
//! reference and a Frame owns one allocation. A borrowed Parcel cannot
//! outlive its transaction. None of these objects are Send or Sync.
mod endpoint;
mod parcel;
mod platform;
pub mod properties;
mod sys;
pub mod time;
pub use endpoint::{Class, DeathWatch, Endpoint, Handle};
pub use parcel::{Frame, Parcel};
pub use platform::Platform;

pub type Result<T = ()> = std::result::Result<T, i32>;
pub const BAD_VALUE: i32 = -libc::EINVAL;
pub const NO_MEMORY: i32 = -libc::ENOMEM;
pub const UNKNOWN: i32 = -libc::EBADMSG;
pub const INVALID_OPERATION: i32 = -libc::ENOSYS;
pub const PERMISSION_DENIED: i32 = -libc::EPERM;
pub const DEAD: i32 = -libc::EPIPE;
pub const FAILED: i32 = i32::MIN + 2;

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
#[repr(i32)]
pub enum Exception {
    Success = 0,
    Security = -1,
    IllegalArgument = -3,
    IllegalState = -5,
    Unsupported = -7,
}
pub use Exception::*;

pub(crate) fn check(status: i32) -> Result {
    if status == 0 { Ok(()) } else { Err(status) }
}

pub const RUNTIME: &std::ffi::CStr = c"bndroid.runtime";
pub const RUNTIME_CONTEXT: &std::ffi::CStr = c"u:object_r:bndroid_runtime_service:s0";
pub const RUNTIME_DESCRIPTOR: &std::ffi::CStr = c"org.bndroid.runtime.IPlatformRuntime";
pub const ACTIVITY_DESCRIPTOR: &std::ffi::CStr = c"android.app.IActivityManager";
pub const THREAD_DESCRIPTOR: &std::ffi::CStr = c"android.app.IApplicationThread";
pub use bndr_abi::android::installer::{
    CONTROL_DESCRIPTOR, CONTROL_SERVICE, STATUS as CONTROL_STATUS,
};
pub const PREVIEW_SERVICE: &std::ffi::CStr = c"bndroid.preview";
pub const PREVIEW_DESCRIPTOR: &std::ffi::CStr = c"org.bndroid.preview.ISurface";
pub const READY: &std::ffi::CStr = c"bndroid.application.ready";

pub fn calling_pid() -> i32 {
    unsafe { sys::AIBinder_getCallingPid() }
}
pub fn calling_uid() -> u32 {
    unsafe { sys::AIBinder_getCallingUid() }
}
pub fn uid() -> u32 {
    unsafe { libc::getuid() }
}
pub fn pid() -> i32 {
    std::process::id() as i32
}
#[cfg(feature = "framework")]
pub mod codes {
    include!(concat!(env!("OUT_DIR"), "/codes.rs"));
}
