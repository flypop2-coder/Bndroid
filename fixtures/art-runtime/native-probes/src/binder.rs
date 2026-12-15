//! LP64 android/binder.h transport for independent guest tests.
//! All command data is copied. No reference into the driver pool escapes.
use crate::{Fd, errno};
use libc::{MAP_FAILED, MAP_PRIVATE, PROT_READ, c_void, ioctl, mmap, munmap};
use std::{os::fd::RawFd, ptr};
const fn operation(group: u8, n: u8, size: u32, direction: u32) -> u32 {
    (direction << 30) | (size << 16) | ((group as u32) << 8) | n as u32
}
pub const fn driver(n: u8, len: u32, rw: bool) -> i32 {
    operation(b'b', n, len, if rw { 3 } else { 1 }) as i32
}
const fn command_id(n: u8, size: u32) -> u32 {
    operation(b'c', n, size, if size == 0 { 0 } else { 1 })
}
const fn reply_id(n: u8, size: u32) -> u32 {
    operation(b'r', n, size, if size == 0 { 0 } else { 2 })
}
pub const WRITE_READ: i32 = driver(1, 48, true);
pub const SET_CONTEXT: i32 = driver(7, 4, false);
pub const SET_CONTEXT_EXT: i32 = driver(13, 24, false);
pub const THREAD_EXIT: i32 = driver(8, 4, false);
pub const TRANSACTION: u32 = command_id(0, 64);
pub const REPLY: u32 = command_id(1, 64);
pub const FREE_BUFFER: u32 = command_id(3, 8);
pub const INCREFS: u32 = command_id(4, 4);
pub const ACQUIRE: u32 = command_id(5, 4);
pub const RELEASE: u32 = command_id(6, 4);
pub const DECREFS: u32 = command_id(7, 4);
pub const INCREFS_DONE: u32 = command_id(8, 16);
pub const ACQUIRE_DONE: u32 = command_id(9, 16);
pub const ENTER: u32 = command_id(12, 0);
pub const REQUEST_DEATH: u32 = command_id(14, 12);
pub const CLEAR_DEATH: u32 = command_id(15, 12);
pub const DEAD_DONE: u32 = command_id(16, 8);
pub const BR_TRANSACTION: u32 = reply_id(2, 64);
pub const BR_SECURED: u32 = reply_id(2, 72);
pub const BR_REPLY: u32 = reply_id(3, 64);
pub const BR_DEAD_REPLY: u32 = reply_id(5, 0);
pub const BR_COMPLETE: u32 = reply_id(6, 0);
pub const BR_INCREFS: u32 = reply_id(7, 16);
pub const BR_ACQUIRE: u32 = reply_id(8, 16);
pub const BR_RELEASE: u32 = reply_id(9, 16);
pub const BR_DECREFS: u32 = reply_id(10, 16);
pub const BR_NOOP: u32 = reply_id(12, 0);
pub const BR_DEAD_BINDER: u32 = reply_id(15, 8);
pub const BR_CLEAR_DONE: u32 = reply_id(16, 8);
pub const BR_FAILED_REPLY: u32 = reply_id(17, 0);
pub const TYPE_BINDER: u32 = u32::from_be_bytes(*b"sb*\x85");
pub const TYPE_WEAK_BINDER: u32 = u32::from_be_bytes(*b"wb*\x85");
pub const TYPE_HANDLE: u32 = u32::from_be_bytes(*b"sh*\x85");
pub const TYPE_WEAK_HANDLE: u32 = u32::from_be_bytes(*b"wh*\x85");
pub const TYPE_FD: u32 = u32::from_be_bytes(*b"fd*\x85");
pub const ACCEPTS_FDS: u32 = 0x100;
pub const SECURITY_CONTEXT: u32 = 0x1000;
pub const ONE_WAY: u32 = 1;
pub const ACCEPT_FDS: u32 = 0x10;
#[repr(C)]
#[derive(Default)]
pub struct WriteRead {
    pub write_size: usize,
    pub written: usize,
    pub outgoing: usize,
    pub read_size: usize,
    pub read: usize,
    pub incoming: usize,
}
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Tx {
    pub target: u64,
    pub cookie: u64,
    pub code: u32,
    pub flags: u32,
    pub pid: i32,
    pub uid: u32,
    pub size: usize,
    pub offset_bytes: usize,
    pub buffer: usize,
    pub offsets: usize,
}
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Object {
    pub kind: u32,
    pub flags: u32,
    pub value: u64,
    pub cookie: u64,
}
const _: () =
    assert!(size_of::<WriteRead>() == 48 && size_of::<Tx>() == 64 && size_of::<Object>() == 24);

pub struct Pool {
    base: *mut c_void,
    len: usize,
}
impl Pool {
    pub fn new(fd: &Fd, len: usize, flags: i32) -> Self {
        // SAFETY: a fresh read-only mapping. No Rust allocator owns these pages.
        let base = unsafe {
            mmap(
                ptr::null_mut(),
                len,
                PROT_READ,
                MAP_PRIVATE | flags,
                fd.raw(),
                0,
            )
        };
        assert_ne!(base, MAP_FAILED);
        Self { base, len }
    }
    pub fn address(&self) -> usize {
        self.base as usize
    }
    pub fn copy(&self, address: usize, length: usize) -> Vec<u8> {
        let offset = address.checked_sub(self.address()).unwrap();
        assert!(offset.checked_add(length).unwrap() <= self.len);
        let mut out = vec![0; length];
        // SAFETY: checked against our own live read-only mapping. The
        // peer cannot release our buffer. No reference is kept after copying.
        unsafe {
            ptr::copy_nonoverlapping(self.base.cast::<u8>().add(offset), out.as_mut_ptr(), length);
        }
        out
    }
    pub fn data(&self, tx: Tx) -> Vec<u8> {
        self.copy(tx.buffer, tx.size)
    }
    pub fn object(&self, tx: Tx, index: usize, count: usize) -> Object {
        assert!(index < count && count <= 4);
        assert_eq!((tx.size, tx.offset_bytes), (24 * count, 8 * count));
        assert_eq!(tx.offsets, tx.buffer.checked_add(tx.size).unwrap());
        let offsets = self.copy(tx.offsets, tx.offset_bytes);
        let start = index * 8;
        let offset = u64::from_ne_bytes(offsets[start..start + 8].try_into().unwrap()) as usize;
        assert_eq!(offset, index * 24);
        let bytes = self.data(tx);
        // SAFETY: Object consists entirely of integers and the bounds are checked above.
        unsafe { bytes[offset..].as_ptr().cast::<Object>().read_unaligned() }
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: The complete original range is still owned by the guard.
        assert_eq!(unsafe { munmap(self.base, self.len) }, 0);
    }
}
pub fn send(fd: RawFd, code: u32, payload: &[u8]) {
    assert_eq!(payload.len(), ((code >> 16) & 0x3fff) as usize);
    let mut data = [0u8; 68];
    let n = payload.len() + 4;
    data[..4].copy_from_slice(&code.to_ne_bytes());
    data[4..n].copy_from_slice(payload);
    let mut stream = WriteRead {
        write_size: n,
        outgoing: data.as_ptr() as usize,
        ..Default::default()
    };
    // SAFETY: The write record and command bytes live until ioctl returns.
    assert_eq!(unsafe { ioctl(fd, WRITE_READ, &mut stream) }, 0);
    assert_eq!(stream.written, n);
}
pub fn transaction(fd: RawFd, op: u32, tx: Tx) {
    assert!(matches!(op, TRANSACTION | REPLY));
    // SAFETY: Every byte of the C record belongs to an initialized integer.
    let bytes = unsafe { std::slice::from_raw_parts((&raw const tx).cast(), 64) };
    send(fd, op, bytes);
}
pub fn release(fd: RawFd, tx: Tx) {
    send(fd, FREE_BUFFER, &tx.buffer.to_ne_bytes());
}
pub fn transmit(fd: RawFd, op: u32, code: u32, flags: u32, bytes: &[u8]) {
    transaction(
        fd,
        op,
        Tx {
            code,
            flags,
            pid: 0x7788,
            size: bytes.len(),
            buffer: bytes.as_ptr() as usize,
            ..Default::default()
        },
    );
}
pub fn receive(fd: RawFd, buf: &mut [u8; 256]) -> Result<&[u8], i32> {
    let mut stream = WriteRead {
        read_size: buf.len(),
        incoming: buf.as_mut_ptr() as usize,
        ..Default::default()
    };
    // SAFETY: The mutable buffer is exactly read_size bytes long.
    let status = unsafe { ioctl(fd, WRITE_READ, &mut stream) };
    if status < 0 {
        let code = errno();
        assert_eq!((stream.read, stream.written), (0, 0));
        return Err(code);
    }
    assert_eq!(status, 0);
    assert!((4..=buf.len()).contains(&stream.read));
    Ok(&buf[..stream.read])
}
pub struct Messages<'a>(pub &'a [u8]);
impl<'a> Iterator for Messages<'a> {
    type Item = (u32, &'a [u8]);
    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let (head, tail) = self.0.split_at(4);
        let code = u32::from_ne_bytes(head.try_into().unwrap());
        let (body, tail) = tail.split_at(((code >> 16) & 0x3fff) as usize);
        self.0 = tail;
        Some((code, body))
    }
}
pub fn decode(body: &[u8]) -> Tx {
    assert!(matches!(body.len(), 64 | 72));
    // SAFETY: Tx contains only integers. The reply stream can be unaligned.
    unsafe { body.as_ptr().cast::<Tx>().read_unaligned() }
}
