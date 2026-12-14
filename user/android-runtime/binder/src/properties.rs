//! Android property waits use the observed serial to avoid missing an
//! update between the value comparison and entering the kernel wait.
use crate::{FAILED, Result, check};
use std::{
    ffi::{CStr, c_char, c_void},
    time::{Duration, Instant},
};
const VALUE_MAX: usize = 92;
unsafe extern "C" {
    fn __system_property_get(name: *const c_char, value: *mut c_char) -> i32;
    fn __system_property_set(name: *const c_char, value: *const c_char) -> i32;
    fn __system_property_find(name: *const c_char) -> *const c_void;
    fn __system_property_read_callback(
        prop: *const c_void,
        read: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, u32),
        cookie: *mut c_void,
    );
    fn __system_property_wait(
        prop: *const c_void,
        serial: u32,
        next: *mut u32,
        timeout: *const libc::timespec,
    ) -> bool;
}
pub fn set(name: &CStr, value: &CStr) -> Result {
    check(unsafe { __system_property_set(name.as_ptr(), value.as_ptr()) })
}
pub fn get(name: &CStr) -> Vec<u8> {
    let mut buf = [0u8; VALUE_MAX];
    let len = unsafe { __system_property_get(name.as_ptr(), buf.as_mut_ptr().cast()) };
    buf.get(..len as usize).unwrap_or_default().to_vec()
}
struct Value<'a> {
    expected: &'a CStr,
    matched: bool,
    serial: u32,
}
unsafe extern "C" fn read(
    ctx: *mut c_void,
    _name: *const c_char,
    value: *const c_char,
    serial: u32,
) {
    let state = unsafe { &mut *ctx.cast::<Value>() };
    state.serial = serial;
    state.matched = unsafe { CStr::from_ptr(value) } == state.expected;
}
pub fn wait(name: &CStr, expected: &CStr, ms: u64) -> Result {
    if !(1..=86_400_000).contains(&ms) {
        return Err(FAILED);
    }
    let prop = unsafe { __system_property_find(name.as_ptr()) };
    if prop.is_null() {
        return Err(FAILED);
    }
    let start = Instant::now();
    loop {
        let mut state = Value {
            expected,
            serial: 0,
            matched: false,
        };
        unsafe {
            __system_property_read_callback(prop, read, std::ptr::from_mut(&mut state).cast())
        };
        if state.matched {
            return Ok(());
        }
        let Some(left) = Duration::from_millis(ms).checked_sub(start.elapsed()) else {
            return Err(-libc::ETIMEDOUT);
        };
        let timeout = libc::timespec {
            tv_sec: left.as_secs() as _,
            tv_nsec: left.subsec_nanos() as _,
        };
        let mut next = 0;
        unsafe { __system_property_wait(prop, state.serial, &mut next, &timeout) };
    }
}
