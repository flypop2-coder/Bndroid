//! Verify the loaded APK library against both program headers and the
//! live /proc mapping permissions, including the relocated VM pointer.
use super::{JNI_OnLoad, MACHINE, RELOCATED, location};
use core::{ffi::CStr, ptr::null_mut, sync::atomic::Ordering::Acquire};
use jni_sys::JavaVM;
use libc::*;

unsafe extern "C" fn contains_relro(info: *mut dl_phdr_info, _: usize, data: *mut c_void) -> i32 {
    if info.is_null() || data.is_null() {
        return 0;
    }
    // SAFETY: the loader supplies a stable image and its declared header
    // table during the callback. data points to the caller's base address.
    unsafe {
        let base = *data.cast::<u64>();
        if (*info).dlpi_addr != base || (*info).dlpi_phdr.is_null() {
            return 0;
        }
        let addr = &raw const RELOCATED as u64;
        for i in 0..(*info).dlpi_phnum {
            let entry = &*(*info).dlpi_phdr.add(usize::from(i));
            if entry.p_type != PT_GNU_RELRO {
                continue;
            }
            let Some(start) = base.checked_add(entry.p_vaddr) else {
                return 0;
            };
            let Some(end) = start.checked_add(entry.p_memsz) else {
                return 0;
            };
            if addr >= start
                && addr + size_of::<&core::sync::atomic::AtomicPtr<JavaVM>>() as u64 <= end
            {
                return 1;
            }
        }
    }
    0
}

fn maps_ok(file: *mut FILE) -> bool {
    let (mut code, mut data, mut relro) = (false, false, false);
    let mut line = [0 as c_char; 512];
    let mut rights = [0 as c_char; 5];
    // SAFETY: file remains open for this loop. sscanf writes only the
    // two u64 words and at most four permission bytes plus NUL.
    unsafe {
        while !fgets(line.as_mut_ptr(), line.len() as i32, file).is_null() {
            let (mut start, mut end) = (0u64, 0u64);
            if sscanf(
                line.as_ptr(),
                c"%lx-%lx %4s".as_ptr(),
                &raw mut start,
                &raw mut end,
                rights.as_mut_ptr(),
            ) != 3
                || (rights[1] == b'w' as c_char && rights[2] == b'x' as c_char)
            {
                return false;
            }
            let contains = |addr: usize| (start..end).contains(&(addr as u64));
            let perms = CStr::from_ptr(rights.as_ptr());
            if contains(JNI_OnLoad as *const () as usize) {
                code = perms == c"r-xp";
            }
            if contains(&raw const RELOCATED as usize) {
                relro = perms == c"r--p";
            }
            if contains(&raw const MACHINE as usize) {
                data = perms == c"rw-p";
            }
        }
        ferror(file) == 0 && code && data && relro
    }
}

pub fn verify(vm: *mut JavaVM, uid: i32) -> i64 {
    // SAFETY: only compare VM pointer identity. ELF callbacks run before
    // the synchronous call returns, and no bytes from a refused map are read.
    unsafe {
        let relocated = (&raw const RELOCATED).read_volatile();
        if vm.is_null() || getuid() != uid as u32 || relocated.load(Acquire) != vm {
            return -1;
        }
        let Some(info) = location() else {
            return -2;
        };
        let mut base = info.dli_fbase as u64;
        if dl_iterate_phdr(Some(contains_relro), (&raw mut base).cast()) != 1 {
            return -3;
        }
        let file = fopen(c"/proc/self/maps".as_ptr(), c"re".as_ptr());
        if file.is_null() {
            return -4;
        }
        let ok = maps_ok(file);
        if fclose(file) != 0 || !ok {
            return -5;
        }
        let page = mmap(
            null_mut(),
            4096,
            PROT_READ | PROT_WRITE | PROT_EXEC,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        );
        if page != MAP_FAILED {
            munmap(page, 4096);
            return -6;
        }
        if *__errno() == EACCES {
            base as i64
        } else {
            -7
        }
    }
}
