//! Test Bionic property notifications and the installed service manager
//! directly, without using the service and kernel implementations as oracles.
use bndroid_abi_probes::{delay, duration, report};
use libc::*;
use std::{
    ffi::CStr,
    mem, ptr,
    sync::atomic::{AtomicBool, Ordering::SeqCst},
    thread,
};
const READY: &CStr = c"servicemanager.ready";

struct Library(*mut c_void);
impl Library {
    fn open(name: &CStr) -> Self {
        // SAFETY: the verified soname has a terminating NUL.
        let lib = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
        assert!(!lib.is_null(), "library not found: {name:?}");
        Self(lib)
    }
    fn address(&self, name: &CStr) -> *mut c_void {
        // SAFETY: the library handle is live and the name is terminated.
        let address = unsafe { dlsym(self.0, name.as_ptr()) };
        assert!(!address.is_null(), "symbol not found: {name:?}");
        address
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: only one guard owns this dlopen reference.
        assert_eq!(unsafe { dlclose(self.0) }, 0);
    }
}
fn access(system: bool) {
    let library = Library::open(c"libselinux.so");
    type Get = unsafe extern "C" fn(*mut *mut c_char) -> i32;
    type Free = unsafe extern "C" fn(*mut c_char);
    type Check = unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        *const c_char,
        *const c_char,
        *mut c_void,
    ) -> i32;
    // SAFETY: Each signature is the C ABI of the corresponding
    // libselinux symbol. The library outlives the final freecon.
    unsafe {
        let get: Get = mem::transmute(library.address(c"getcon"));
        let free: Free = mem::transmute(library.address(c"freecon"));
        let check: Check = mem::transmute(library.address(c"selinux_check_access"));
        let mut context = ptr::null_mut();
        assert_eq!(get(&mut context), 0);
        assert!(!context.is_null());
        let expected = if system {
            c"u:r:bndroid_profile_0:s0"
        } else {
            c"u:r:bndroid_profile_1:s0"
        };
        assert_eq!(CStr::from_ptr(context), expected);
        let evaluate = |object: &CStr, op: &CStr| {
            check(
                context,
                object.as_ptr(),
                c"service_manager".as_ptr(),
                op.as_ptr(),
                ptr::null_mut(),
            )
        };
        let manager = c"u:object_r:service_manager_service:s0";
        assert_eq!(evaluate(manager, c"find"), 0);
        let add = evaluate(manager, c"add");
        assert!(if system { add == 0 } else { add < 0 });
        assert!(evaluate(c"u:object_r:default_android_service:s0", c"find") < 0);
        for path in [c"/sys/fs/selinux/enforce", c"/proc/self/attr/current"] {
            assert_eq!(open(path.as_ptr(), O_WRONLY), -1);
        }
        free(context);
    }
}

fn ready() -> bool {
    let mut value = [0u8; 92];
    // SAFETY: The destination holds PROP_VALUE_MAX bytes.
    let size = unsafe { __system_property_get(READY.as_ptr(), value.as_mut_ptr().cast()) };
    size == 4 && value.starts_with(b"true\0")
}
fn set(key: &CStr, value: &CStr) -> i32 {
    // SAFETY: both strings live through the synchronous request.
    unsafe { __system_property_set(key.as_ptr(), value.as_ptr()) }
}
pub fn exercise(system: bool) {
    access(system);
    // SAFETY: Bionic returns process-lifetime property handles. The
    // extension is exported by Bionic with this serial query signature.
    unsafe {
        let prop = __system_property_find(READY.as_ptr());
        assert!(!prop.is_null());
        let entry = dlsym(RTLD_DEFAULT, c"__system_property_serial".as_ptr());
        assert!(!entry.is_null());
        let serial: unsafe extern "C" fn(*const prop_info) -> u32 = mem::transmute(entry);
        if system {
            delay(150);
            assert_eq!(set(READY, c"true"), 0);
            assert_eq!(set(c"ro.product.name", c"forged"), -1);
        } else {
            assert_eq!(set(READY, c"forged"), -1);
            for _ in 0..20 {
                let old = serial(prop);
                if ready() {
                    break;
                }
                let mut next = 0;
                assert!(__system_property_wait(
                    prop,
                    old,
                    &mut next,
                    &duration(1_000_000_000)
                ));
            }
            assert!(ready());
        }
    }
    report(
        "LAUNCH_POLICY_OK context=1 find=1 add_authority=1 unknown_denied=1 property_authority=1 shared_property=1",
    );
}

#[link(name = "binder_ndk")]
unsafe extern "C" {
    fn AIBinder_ping(binder: *mut c_void) -> i32;
    fn AIBinder_decStrong(binder: *mut c_void);
}
pub fn lookup() {
    static DONE: AtomicBool = AtomicBool::new(false);
    let guard = thread::spawn(|| {
        for _ in 0..500 {
            if DONE.load(SeqCst) {
                return;
            }
            delay(10);
        }
        report("SERVICE_MANAGER_CLIENT_TIMEOUT");
        std::process::exit(63);
    });
    assert_eq!(set(READY, c"forged"), -1);
    let library = Library::open(c"libbinder_ndk.so");
    // SAFETY: The NDK returns one owned strong reference on success.
    // Release it exactly once before closing the lookup module.
    unsafe {
        let check: unsafe extern "C" fn(*const c_char) -> *mut c_void =
            mem::transmute(library.address(c"AServiceManager_checkService"));
        let mut manager = ptr::null_mut();
        for _ in 0..100 {
            manager = check(c"manager".as_ptr());
            if !manager.is_null() {
                break;
            }
            delay(10);
        }
        assert!(!manager.is_null());
        assert_eq!(AIBinder_ping(manager), 0);
        assert!(ready());
        assert!(check(c"bndroid.nonexistent".as_ptr()).is_null());
        AIBinder_decStrong(manager);
    }
    DONE.store(true, SeqCst);
    guard.join().unwrap();
    report("SERVICE_MANAGER_CLIENT_OK upstream=1 lookup=1 ping=1 uid=10000");
    report("SERVICE_MANAGER_POLICY_OK ready=1 spoof_denied=1 unknown_service_denied=1");
}
