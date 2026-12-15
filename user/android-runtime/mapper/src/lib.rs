//! Stable Android IMapper v5 for sealed, CPU-backed RGB images.
//! Native handles are transport records. Only registered imports can lock,
//! return metadata, or delete a mapping.
mod metadata;
mod table;

use bndr_abi::android::buffer::{Image, META_BYTES, WORDS};
use core::ffi::c_void;
use std::{
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    ptr,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicI32, Ordering},
    },
};

type Status = i32;
const OK: Status = 0;
const BAD_BUFFER: Status = 2;
const BAD_VALUE: Status = 3;
const NO_RESOURCES: Status = 5;
const UNSUPPORTED: Status = 7;
const MAX_HANDLES: usize = 64;
const MAX_TOTAL: usize = 96 << 20;

#[repr(C)]
#[derive(Clone, Copy)]
struct Header {
    version: i32,
    fds: i32,
    ints: i32,
}

#[repr(C)]
struct Handle {
    header: Header,
    fd: i32,
    words: [u32; WORDS],
}

type Buffer = *const Handle;
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

struct Mapping {
    handle: Box<Handle>,
    _file: OwnedFd,
    image: Image,
    id: u64,
    base: *mut c_void,
    locks: u32,
}

// The map table serializes access to its bookkeeping. Clients own the raw
// pixel storage under the Android buffer lock contract. Metadata in the last
// page is accessed atomically, including when the same fd is imported twice.
unsafe impl Send for Mapping {}

impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.base, self.image.bytes()) };
    }
}

impl Mapping {
    fn ptr(&self) -> Buffer {
        &*self.handle
    }

    fn attribute(&self, index: usize) -> &AtomicI32 {
        debug_assert!(index < 2);
        let offset = self.image.bytes() - META_BYTES;
        unsafe { &*self.base.byte_add(offset).cast::<AtomicI32>().add(index) }
    }
}

static IMPORTS: Mutex<Vec<Mapping>> = Mutex::new(Vec::new());

fn imports() -> MutexGuard<'static, Vec<Mapping>> {
    IMPORTS.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn index(entries: &[Mapping], buffer: Buffer) -> Option<usize> {
    entries.iter().position(|m| m.ptr() == buffer)
}

fn validate(file: &OwnedFd, image: Image) -> Option<u64> {
    let fd = file.as_raw_fd();
    let seals = unsafe { libc::fcntl(fd, libc::F_GET_SEALS) };
    if seals != libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL {
        return None;
    }
    let mut st = core::mem::MaybeUninit::uninit();
    if unsafe { libc::fstat(fd, st.as_mut_ptr()) } != 0 {
        return None;
    }
    let st = unsafe { st.assume_init() };
    (st.st_mode & libc::S_IFMT == libc::S_IFREG && st.st_size == image.bytes() as i64)
        .then_some(st.st_ino)
}

unsafe extern "C" fn import(source: Buffer, out: *mut Buffer) -> Status {
    if source.is_null() || out.is_null() {
        return BAD_BUFFER;
    }
    // A native_handle_t header precedes its variable-length payload.
    // Check counts before accessing any element of that payload.
    let header = unsafe { source.cast::<Header>().read() };
    if header.version != size_of::<Header>() as i32
        || header.fds != 1
        || header.ints != WORDS as i32
    {
        return BAD_BUFFER;
    }
    let (fd, words) = unsafe { ((*source).fd, (*source).words) };
    let Some(image) = Image::decode(words) else {
        return BAD_BUFFER;
    };
    let mut entries = imports();
    if entries.len() >= MAX_HANDLES
        || entries.iter().map(|m| m.image.bytes()).sum::<usize>() + image.bytes() > MAX_TOTAL
        || entries.try_reserve(1).is_err()
    {
        return NO_RESOURCES;
    }
    let fd = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
    if fd < 0 {
        return BAD_BUFFER;
    }
    let file = unsafe { OwnedFd::from_raw_fd(fd) };
    let Some(id) = validate(&file, image) else {
        return BAD_BUFFER;
    };
    if entries.iter().any(|m| m.id == id && m.image != image) {
        return BAD_BUFFER;
    }
    let base = unsafe {
        libc::mmap(
            ptr::null_mut(),
            image.bytes(),
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd,
            0,
        )
    };
    if base == libc::MAP_FAILED {
        return NO_RESOURCES;
    }
    let mapping = Mapping {
        handle: Box::new(Handle { header, fd, words }),
        _file: file,
        id,
        image,
        base,
        locks: 0,
    };
    let result = mapping.ptr();
    entries.push(mapping);
    unsafe { out.write(result) };
    OK
}

unsafe extern "C" fn free(buffer: Buffer) -> Status {
    let mut entries = imports();
    let Some(i) = index(&entries, buffer) else {
        return BAD_BUFFER;
    };
    if entries[i].locks != 0 {
        return BAD_VALUE;
    }
    let removed = entries.swap_remove(i);
    drop(entries);
    drop(removed);
    OK
}

unsafe extern "C" fn transport(buffer: Buffer, fds: *mut u32, ints: *mut u32) -> Status {
    if fds.is_null() || ints.is_null() {
        return BAD_VALUE;
    }
    if index(&imports(), buffer).is_none() {
        return BAD_BUFFER;
    }
    unsafe {
        fds.write(1);
        ints.write(WORDS as u32);
    }
    OK
}

fn await_fence(fd: i32) -> bool {
    if fd < 0 {
        return fd == -1;
    }
    let _fence = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut f = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let result = unsafe { libc::poll(&mut f, 1, 1000) };
    result == 1 && f.revents == libc::POLLIN
}

unsafe extern "C" fn lock(
    buffer: Buffer,
    usage: u64,
    rect: Rect,
    fence: i32,
    out: *mut *mut c_void,
) -> Status {
    if !await_fence(fence) || out.is_null() {
        return BAD_VALUE;
    }
    let mut entries = imports();
    let Some(i) = index(&entries, buffer) else {
        return BAD_BUFFER;
    };
    let m = &mut entries[i];
    if !m.image.can_lock(usage)
        || rect.left < 0
        || rect.top < 0
        || rect.right < rect.left
        || rect.bottom < rect.top
        || rect.right as u32 > m.image.width
        || rect.bottom as u32 > m.image.height
        || m.locks >= 256
    {
        return BAD_VALUE;
    }
    m.locks += 1;
    unsafe { out.write(m.base) };
    OK
}

unsafe extern "C" fn unlock(buffer: Buffer, fence: *mut i32) -> Status {
    if fence.is_null() {
        return BAD_VALUE;
    }
    let mut entries = imports();
    let Some(i) = index(&entries, buffer) else {
        return BAD_BUFFER;
    };
    let m = &mut entries[i];
    if m.locks == 0 {
        return BAD_VALUE;
    }
    m.locks -= 1;
    unsafe { fence.write(-1) };
    OK
}

unsafe extern "C" fn sync(buffer: Buffer) -> Status {
    let entries = imports();
    let Some(i) = index(&entries, buffer) else {
        return BAD_BUFFER;
    };
    if entries[i].locks == 0 {
        return BAD_VALUE;
    }
    std::sync::atomic::fence(Ordering::SeqCst);
    OK
}

unsafe extern "C" fn reserved(buffer: Buffer, _data: *mut *mut c_void, _size: *mut u64) -> Status {
    if index(&imports(), buffer).is_some() {
        UNSUPPORTED
    } else {
        BAD_BUFFER
    }
}
