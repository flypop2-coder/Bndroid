//! Keep the stable-c Android mapper function order isolated from the
//! implementation. AIMapper.version is max_align_t-aligned on Android arm64.
use super::*;
use metadata::{Begin, Description, Dump, Key};

#[repr(C, align(16))]
struct Mapper {
    version: u32,
    import: unsafe extern "C" fn(Buffer, *mut Buffer) -> Status,
    free: unsafe extern "C" fn(Buffer) -> Status,
    transport: unsafe extern "C" fn(Buffer, *mut u32, *mut u32) -> Status,
    lock: unsafe extern "C" fn(Buffer, u64, Rect, i32, *mut *mut c_void) -> Status,
    unlock: unsafe extern "C" fn(Buffer, *mut i32) -> Status,
    flush: unsafe extern "C" fn(Buffer) -> Status,
    reread: unsafe extern "C" fn(Buffer) -> Status,
    get: unsafe extern "C" fn(Buffer, Key, *mut c_void, usize) -> i32,
    get_standard: unsafe extern "C" fn(Buffer, i64, *mut c_void, usize) -> i32,
    set: unsafe extern "C" fn(Buffer, Key, *const c_void, usize) -> Status,
    set_standard: unsafe extern "C" fn(Buffer, i64, *const c_void, usize) -> Status,
    list: unsafe extern "C" fn(*mut *const Description, *mut usize) -> Status,
    dump: unsafe extern "C" fn(Buffer, Dump, *mut c_void) -> Status,
    dump_all: unsafe extern "C" fn(Begin, Dump, *mut c_void) -> Status,
    reserved: unsafe extern "C" fn(Buffer, *mut *mut c_void, *mut u64) -> Status,
}

static MAPPER: Mapper = Mapper {
    version: 5,
    import,
    free,
    transport,
    lock,
    unlock,
    flush: sync,
    reread: sync,
    get: metadata::get,
    get_standard: metadata::get_standard,
    set: metadata::set,
    set_standard: metadata::set_standard,
    list: metadata::list,
    dump: metadata::dump_buffer,
    dump_all: metadata::dump_all,
    reserved,
};

#[unsafe(no_mangle)]
unsafe extern "C" fn AIMapper_loadIMapper(result: *mut *const Mapper) -> Status {
    if result.is_null() {
        return BAD_VALUE;
    }
    unsafe { result.write(&MAPPER) };
    OK
}
