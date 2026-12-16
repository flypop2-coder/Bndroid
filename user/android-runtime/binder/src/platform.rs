//! Only this module resolves platform-only entry points. All processes use
//! the Binder driver through a single polling thread, never a worker pool.
use crate::{Class, DEAD, FAILED, Handle, NO_MEMORY, PERMISSION_DENIED, Result, check, sys};
use std::{
    ffi::{CStr, c_char, c_void},
    ptr::{self, NonNull},
    time::Duration,
};
type BinderPtr = *mut sys::Binder;
type Str = *const c_char;
type Access = unsafe extern "C" fn(Str, Str, Str, Str, *mut c_void) -> i32;

// The shared objects are pinned until process exit. Symbol values never
// outlive them. Reject a missing symbol before making the first transaction.
struct Library(NonNull<c_void>);
impl Library {
    fn open(name: &CStr) -> Result<Self> {
        NonNull::new(unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW) })
            .map(Self)
            .ok_or(FAILED)
    }
    fn symbol(&self, name: &CStr) -> Result<NonNull<c_void>> {
        NonNull::new(unsafe { libc::dlsym(self.0.as_ptr(), name.as_ptr()) }).ok_or(FAILED)
    }
}
macro_rules! load {
    ($library:ident,$name:expr,$ty:ty) => {{
        let ptr = $library.symbol($name)?;
        unsafe { std::mem::transmute::<*mut c_void, $ty>(ptr.as_ptr()) }
    }};
}
#[derive(Clone, Copy)]
pub struct Platform {
    add: unsafe extern "C" fn(BinderPtr, Str) -> i32,
    add_flags: unsafe extern "C" fn(BinderPtr, Str, u32) -> i32,
    check: unsafe extern "C" fn(Str) -> BinderPtr,
    setup: unsafe extern "C" fn(*mut i32) -> i32,
    commands: unsafe extern "C" fn() -> i32,
    pool: unsafe extern "C" fn(u32) -> bool,
    request: unsafe extern "C" fn(BinderPtr, bool),
    stable: unsafe extern "C" fn(BinderPtr),
    sid: unsafe extern "C" fn() -> Str,
    access: Access,
    _local: std::marker::PhantomData<*mut ()>,
}
impl Platform {
    pub fn open() -> Result<Self> {
        let binder = Library::open(c"libbinder_ndk.so")?;
        let policy = Library::open(c"libselinux.so")?;
        let callback = policy.symbol(c"selinux_log_callback")?;
        let set = load!(
            policy,
            c"selinux_set_callback",
            unsafe extern "C" fn(i32, *mut c_void)
        );
        // libselinux ships the correct variadic log callback for its own ABI.
        unsafe { set(0, callback.as_ptr()) };
        Ok(Self {
            add: load!(
                binder,
                c"AServiceManager_addService",
                unsafe extern "C" fn(BinderPtr, Str) -> i32
            ),
            add_flags: load!(
                binder,
                c"AServiceManager_addServiceWithFlags",
                unsafe extern "C" fn(BinderPtr, Str, u32) -> i32
            ),
            check: load!(
                binder,
                c"AServiceManager_checkService",
                unsafe extern "C" fn(Str) -> BinderPtr
            ),
            setup: load!(
                binder,
                c"ABinderProcess_setupPolling",
                unsafe extern "C" fn(*mut i32) -> i32
            ),
            commands: load!(
                binder,
                c"ABinderProcess_handlePolledCommands",
                unsafe extern "C" fn() -> i32
            ),
            pool: load!(
                binder,
                c"ABinderProcess_setThreadPoolMaxThreadCount",
                unsafe extern "C" fn(u32) -> bool
            ),
            request: load!(
                binder,
                c"AIBinder_setRequestingSid",
                unsafe extern "C" fn(BinderPtr, bool)
            ),
            stable: load!(
                binder,
                c"AIBinder_markVintfStability",
                unsafe extern "C" fn(BinderPtr)
            ),
            sid: load!(
                binder,
                c"AIBinder_getCallingSid",
                unsafe extern "C" fn() -> Str
            ),
            access: load!(policy, c"selinux_check_access", Access),
            _local: std::marker::PhantomData,
        })
    }
    pub fn single_thread(self) -> Result {
        if unsafe { (self.pool)(0) } {
            Ok(())
        } else {
            Err(FAILED)
        }
    }
    /// Mark an owned, unregistered endpoint implementing a frozen AIDL HAL.
    pub fn declare_hal(self, b: &Handle) -> Result {
        if b.remote() {
            return Err(PERMISSION_DENIED);
        }
        unsafe { (self.stable)(b.raw()) };
        Ok(())
    }
    pub fn require_sid(self, b: &Handle) {
        unsafe { (self.request)(b.raw(), true) }
    }
    pub fn profile(self) -> Option<u32> {
        let sid = unsafe { (self.sid)() };
        if sid.is_null() {
            return None;
        }
        profile_from_sid(unsafe { CStr::from_ptr(sid) }.to_bytes())
    }
    pub fn allowed(self, context: &CStr, class: &CStr, action: &CStr) -> bool {
        let sid = unsafe { (self.sid)() };
        !sid.is_null()
            && unsafe {
                (self.access)(
                    sid,
                    context.as_ptr(),
                    class.as_ptr(),
                    action.as_ptr(),
                    ptr::null_mut(),
                )
            } == 0
    }
    pub fn register(self, b: &Handle, name: &CStr) -> Result {
        check(unsafe { (self.add)(b.raw(), name.as_ptr()) })
    }
    /// Registry access remains subject to the requesting profile's FIND
    /// grant and each transaction is checked again by the target endpoint.
    pub fn register_isolated(self, b: &Handle, name: &CStr) -> Result {
        const ALLOW_ISOLATED: u32 = 1;
        const DEFAULT_PRIORITY: u32 = 16;
        check(unsafe {
            (self.add_flags)(b.raw(), name.as_ptr(), ALLOW_ISOLATED | DEFAULT_PRIORITY)
        })
    }
    pub fn find(self, name: &CStr) -> Option<Handle> {
        unsafe { Handle::take((self.check)(name.as_ptr())) }
    }
    pub fn discover(self, name: &CStr, class: Class, probe: bool) -> Result<Handle> {
        for _ in 0..1000 {
            if let Some(b) = self.find(name) {
                match if probe { b.ping() } else { Ok(()) } {
                    Ok(()) => {
                        b.associate(class)?;
                        return Ok(b);
                    }
                    Err(DEAD) => (), // independent death reports can briefly leave a stale registration
                    Err(e) => return Err(e),
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(-libc::ETIMEDOUT)
    }
    pub fn start_poll(self) -> Result<i32> {
        let mut fd = -1;
        check(unsafe { (self.setup)(&mut fd) })?;
        if fd < 0 { Err(NO_MEMORY) } else { Ok(fd) }
    }
    pub fn dispatch(self, fd: i32, timeout_ms: i32) -> Result {
        let mut p = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let n = unsafe { libc::poll(&mut p, 1, timeout_ms) };
        if n == 0
            || (n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted)
        {
            return Ok(());
        }
        if n != 1 || p.revents & libc::POLLIN == 0 {
            return Err(FAILED);
        }
        check(unsafe { (self.commands)() })
    }
    pub fn caller(self) -> Result<(u32, u32, u32)> {
        Ok((
            u32::try_from(crate::calling_pid()).map_err(|_| PERMISSION_DENIED)?,
            crate::calling_uid(),
            self.profile().ok_or(PERMISSION_DENIED)?,
        ))
    }
}
fn profile_from_sid(sid: &[u8]) -> Option<u32> {
    let [n @ b'0'..=b'9'] = sid
        .strip_prefix(b"u:r:bndroid_profile_")?
        .strip_suffix(b":s0")?
    else {
        return None;
    };
    Some((n - b'0') as u32)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_profile_labels() {
        assert_eq!(profile_from_sid(b"u:r:bndroid_profile_2:s0"), Some(2));
        assert_eq!(profile_from_sid(b"u:r:bndroid_profile_9:s0"), Some(9));
        for bad in [
            b"u:r:bndroid_profile_10:s0".as_slice(),
            b"u:r:bndroid_profile_02:s0",
            b"u:r:bndroid_profile_2:s0x",
            b"",
        ] {
            assert_eq!(profile_from_sid(bad), None);
        }
    }
}
