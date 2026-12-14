//! Independent consumer of the immutable boot image. Every property
//! lookup goes through the unmodified Android Bionic library.
#![deny(unsafe_op_in_unsafe_fn)]
use libc::{c_char, c_void, prop_info, timespec};
use std::{
    ffi::CStr,
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    process::ExitCode,
    ptr,
};

const KEY: &CStr = c"ro.product.cpu.abilist64";
const ABI: &CStr = c"arm64-v8a";

unsafe extern "C" {
    fn __system_property_read_callback(
        property: *const prop_info,
        read: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, u32),
        cookie: *mut c_void,
    );
    fn __system_property_wait(
        property: *const prop_info,
        serial: u32,
        next: *mut u32,
        timeout: *const timespec,
    ) -> bool;
}

/// Callback cookies are owned by the calling thread, live through the call
/// and never stored. Bionic supplies two NUL-terminated strings.
unsafe extern "C" fn inspect(
    raw: *mut c_void,
    name: *const c_char,
    value: *const c_char,
    serial: u32,
) {
    // SAFETY: The synchronous callback has exclusive access to the cookie.
    unsafe {
        if !name.is_null()
            && !value.is_null()
            && CStr::from_ptr(name) == KEY
            && CStr::from_ptr(value) == ABI
            && (serial >> 24) as usize == ABI.count_bytes()
        {
            raw.cast::<Option<u32>>().write(Some(serial));
        }
    }
}
unsafe extern "C" fn count(info: *const prop_info, raw: *mut c_void) {
    if !info.is_null() {
        // SAFETY: foreach calls us synchronously, with a live counter.
        unsafe {
            *raw.cast::<usize>() += 1;
        }
    }
}
fn value(name: &CStr, expected: &CStr) -> bool {
    let mut buffer = [0xffu8; 92];
    // SAFETY: The ABI writes at most PROP_VALUE_MAX bytes, including NUL.
    let length = unsafe { libc::__system_property_get(name.as_ptr(), buffer.as_mut_ptr().cast()) };
    length == expected.count_bytes() as i32 && buffer.starts_with(expected.to_bytes_with_nul())
}
fn clock(id: libc::clockid_t) -> io::Result<i128> {
    let mut t = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: The output is one initialized timespec.
    if unsafe { libc::clock_gettime(id, &mut t) } != 0 {
        return Err(io::Error::last_os_error());
    }
    assert!((0..1_000_000_000).contains(&t.tv_nsec));
    Ok(i128::from(t.tv_sec) * 1_000_000_000 + i128::from(t.tv_nsec))
}
fn tick() -> u64 {
    let value: u64;
    // SAFETY: Read the virtual counter after an instruction barrier.
    unsafe {
        core::arch::asm!("isb","mrs {v}, cntvct_el0",v=out(reg)value,options(nostack,preserves_flags));
    }
    value
}
fn unchanged(info: *const prop_info, serial: u32) -> io::Result<()> {
    let freq: u64;
    // SAFETY: The guest permits EL0 frequency reads.
    unsafe {
        core::arch::asm!("mrs {v}, cntfrq_el0",v=out(reg)freq,options(nostack,preserves_flags));
    }
    let start = tick();
    assert_ne!(freq, 0);
    let raw = clock(libc::CLOCK_MONOTONIC_RAW)?;
    let before = clock(libc::CLOCK_BOOTTIME)?;
    assert!(raw <= before);
    let mut next = 0;
    let delay = timespec {
        tv_sec: 0,
        tv_nsec: 10_000_000,
    };
    // SAFETY: Bionic owns the immutable property until process exit.
    // Both output and timeout are stack locals kept live across the call.
    assert!(!unsafe { __system_property_wait(info, serial, &mut next, &delay) });
    let after = clock(libc::CLOCK_BOOTTIME)?;
    let mono = clock(libc::CLOCK_MONOTONIC)?;
    assert!(after - before >= 10_000_000);
    assert!((0..1_000_000_000).contains(&(mono - after)));
    let elapsed = tick().checked_sub(start).unwrap();
    assert!(elapsed > 0 && elapsed >= freq / 100);
    Ok(())
}

fn denied(error: i32) {
    assert_eq!(io::Error::last_os_error().raw_os_error(), Some(error));
}
fn immutable() -> io::Result<()> {
    const SPAN: usize = 128 * 1024;
    let path = c"/dev/__properties__";
    // SAFETY: The file name is terminated and no creation mode is needed.
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Ownership of this successful open is transferred exactly once.
    let file = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: The mapping is a raw address for kernel ABI checks. No
    // reference is formed or dereferenced. The probe unmaps it once.
    unsafe {
        let map = |prot| {
            libc::mmap(
                ptr::null_mut(),
                SPAN,
                prot,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        let p = map(libc::PROT_READ);
        assert_ne!(p, libc::MAP_FAILED);
        assert_eq!(libc::getrandom(p, 1, 0), -1);
        denied(libc::EFAULT);
        let rw = libc::PROT_READ | libc::PROT_WRITE;
        assert_eq!(libc::mprotect(p, SPAN, rw), -1);
        denied(libc::EACCES);
        assert_eq!(map(rw), libc::MAP_FAILED);
        denied(libc::EACCES);
        assert_eq!(libc::open(path.as_ptr(), libc::O_RDWR), -1);
        denied(libc::EROFS);
        assert_eq!(libc::munmap(p, SPAN), 0);
    }
    Ok(())
}

fn main() -> io::Result<ExitCode> {
    for (name, expected) in [
        (KEY, ABI),
        (c"ro.product.name", c"bndroid"),
        (c"ro.dalvik.vm.native.bridge", c"0"),
        (c"ro.product.cpu.abilist32", c""),
        (c"ro.bndroid.absent", c""),
        (c"ro.build.version.sdk", c"36"),
        (c"ro.build.version.sdk_full", c"36.1"),
        (c"ro.build.version.all_codenames", c"REL"),
    ] {
        assert!(value(name, expected), "wrong guest property {name:?}");
    }
    let mut serial = None::<u32>;
    let mut total = 0usize;
    // SAFETY: All keys are C strings. The two callbacks may only write
    // through their own live, unique, correctly typed stack locals.
    let info = unsafe {
        let info = libc::__system_property_find(KEY.as_ptr());
        assert!(!info.is_null());
        assert!(libc::__system_property_find(c"ro.bndroid.absent".as_ptr()).is_null());
        __system_property_read_callback(info, inspect, ptr::from_mut(&mut serial).cast());
        assert_eq!(
            libc::__system_property_foreach(count, ptr::from_mut(&mut total).cast()),
            0
        );
        info
    };
    assert_eq!(total, 13);
    unchanged(info, serial.expect("Bionic property callback"))?;
    immutable()?;
    assert!(value(KEY, ABI));
    println!("ART_PROPERTIES_OK bionic_reader=1 callback=1 enumerate=1 wait=1 immutable=1");
    Ok(ExitCode::SUCCESS)
}
