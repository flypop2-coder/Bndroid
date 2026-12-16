use crate::{BAD_VALUE, Exception, Handle, NO_MEMORY, Result, check, sys::*};
use std::{
    ffi::{c_char, c_void},
    ops::{Deref, DerefMut},
    os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd},
    ptr::{self, NonNull},
};

#[repr(transparent)]
pub struct Parcel(pub(crate) *mut crate::sys::Parcel);
pub struct Frame(Parcel);

impl Frame {
    pub fn new() -> Result<Self> {
        unsafe { Self::take(AParcel_create()) }
    }
    pub(crate) unsafe fn take(raw: *mut crate::sys::Parcel) -> Result<Self> {
        NonNull::new(raw)
            .map(|p| Self(Parcel(p.as_ptr())))
            .ok_or(NO_MEMORY)
    }
    pub(crate) fn into_raw(self) -> *mut crate::sys::Parcel {
        std::mem::ManuallyDrop::new(self).0.0
    }
    pub fn from_flat(bytes: &[u8]) -> Result<Self> {
        let mut frame = Self::new()?;
        check(unsafe { AParcel_unmarshal(frame.ptr_mut(), bytes.as_ptr(), bytes.len()) })?;
        Ok(frame)
    }
}
impl Deref for Frame {
    type Target = Parcel;
    fn deref(&self) -> &Parcel {
        &self.0
    }
}
impl DerefMut for Frame {
    fn deref_mut(&mut self) -> &mut Parcel {
        &mut self.0
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        unsafe { AParcel_delete(self.ptr_mut()) }
    }
}

struct Buffer {
    max: usize,
    data: Option<Vec<u8>>,
    called: bool,
}

impl Buffer {
    fn new(max: usize) -> Self {
        Self {
            max,
            data: None,
            called: false,
        }
    }
    fn cookie(&mut self) -> *mut c_void {
        ptr::from_mut(self).cast()
    }
    fn allocate(&mut self, len: i32, out: *mut *mut u8) -> bool {
        if std::mem::replace(&mut self.called, true) {
            return false;
        }
        if len == -1 {
            return true;
        }
        if len < 0 || len as usize > self.max || out.is_null() {
            return false;
        }
        let mut bytes = Vec::new();
        if bytes.try_reserve_exact(len as usize).is_err() {
            return false;
        }
        bytes.resize(len as usize, 0);
        unsafe { out.write(bytes.as_mut_ptr()) };
        self.data = Some(bytes);
        true
    }
}
// NDK calls these synchronously and includes the trailing NUL only for strings.
unsafe extern "C" fn string_alloc(ctx: *mut c_void, len: i32, out: *mut *mut c_char) -> bool {
    len != 0 && unsafe { &mut *ctx.cast::<Buffer>() }.allocate(len, out.cast())
}
unsafe extern "C" fn bytes_alloc(ctx: *mut c_void, len: i32, out: *mut *mut i8) -> bool {
    unsafe { &mut *ctx.cast::<Buffer>() }.allocate(len, out.cast())
}

impl Parcel {
    pub(crate) fn ptr(&self) -> *const crate::sys::Parcel {
        self.0.cast_const()
    }
    pub(crate) fn ptr_mut(&mut self) -> *mut crate::sys::Parcel {
        self.0
    }
    pub fn pos(&self) -> i32 {
        unsafe { AParcel_getDataPosition(self.ptr()) }
    }
    pub fn size(&self) -> i32 {
        unsafe { AParcel_getDataSize(self.ptr()) }
    }
    pub fn remaining(&self) -> i32 {
        self.size() - self.pos()
    }
    pub fn end(&self) -> bool {
        self.pos() == self.size()
    }
    pub fn finish(&self) -> Result {
        if self.end() { Ok(()) } else { Err(BAD_VALUE) }
    }
    pub fn seek(&self, pos: i32) -> Result {
        if !(0..=self.size()).contains(&pos) {
            return Err(BAD_VALUE);
        }
        check(unsafe { AParcel_setDataPosition(self.ptr(), pos) })
    }
    pub fn int(&self) -> Result<i32> {
        let mut x = 0;
        check(unsafe { AParcel_readInt32(self.ptr(), &mut x) })?;
        Ok(x)
    }
    pub fn long(&self) -> Result<i64> {
        let mut x = 0;
        check(unsafe { AParcel_readInt64(self.ptr(), &mut x) })?;
        Ok(x)
    }
    pub fn boolean(&self) -> Result<bool> {
        let mut x = false;
        check(unsafe { AParcel_readBool(self.ptr(), &mut x) })?;
        Ok(x)
    }
    pub fn expect(&self, n: i32) -> Result {
        if self.int()? == n {
            Ok(())
        } else {
            Err(BAD_VALUE)
        }
    }
    pub fn read_string(&self, max: usize) -> Result<Option<String>> {
        let mut input = Buffer::new(max.checked_add(1).ok_or(BAD_VALUE)?);
        check(unsafe { AParcel_readString(self.ptr(), input.cookie(), string_alloc) })?;
        input
            .data
            .map(|mut bytes| {
                if bytes.pop() != Some(0) || bytes.contains(&0) {
                    return Err(BAD_VALUE);
                }
                String::from_utf8(bytes).map_err(|_| BAD_VALUE)
            })
            .transpose()
    }
    pub fn optional(&self) -> Result<Option<String>> {
        self.read_string(511)
    }
    pub fn name(&self) -> Result<String> {
        self.optional()?.filter(|s| !s.is_empty()).ok_or(BAD_VALUE)
    }
    pub fn bytes(&self, max: usize) -> Result<Option<Vec<u8>>> {
        let mut input = Buffer::new(max);
        check(unsafe { AParcel_readByteArray(self.ptr(), input.cookie(), bytes_alloc) })?;
        Ok(input.data)
    }
    pub fn binder(&self) -> Result<Option<Handle>> {
        let mut obj = ptr::null_mut();
        let status = unsafe { AParcel_readStrongBinder(self.ptr(), &mut obj) };
        let handle = unsafe { Handle::take(obj) };
        check(status)?;
        Ok(handle)
    }
    pub fn object(&self) -> Result<Handle> {
        self.binder()?.ok_or(BAD_VALUE)
    }
    pub fn fd(&self) -> Result<OwnedFd> {
        let mut fd = -1;
        check(unsafe { AParcel_readParcelFileDescriptor(self.ptr(), &mut fd) })?;
        if fd < 0 {
            Err(BAD_VALUE)
        } else {
            Ok(unsafe { OwnedFd::from_raw_fd(fd) })
        }
    }
    pub fn exception(&self, expected: Exception) -> Result {
        let mut raw = ptr::null_mut();
        let code = unsafe { AParcel_readStatusHeader(self.ptr(), &mut raw) };
        if raw.is_null() {
            return Err(BAD_VALUE);
        }
        let exception = unsafe { AStatus_getExceptionCode(raw) };
        unsafe { AStatus_delete(raw) };
        check(code)?;
        if exception == expected as i32 {
            Ok(())
        } else {
            Err(BAD_VALUE)
        }
    }
    pub fn status(&mut self, kind: Exception) -> Result {
        self.status_header(|| unsafe { AStatus_fromExceptionCode(kind as i32) })
    }
    pub fn service_error(&mut self, code: i32) -> Result {
        self.status_header(|| unsafe { AStatus_fromServiceSpecificError(code) })
    }
    fn status_header(&mut self, make: impl FnOnce() -> *mut Status) -> Result {
        if self.0.is_null() {
            return Err(BAD_VALUE);
        }
        let status = make();
        if status.is_null() {
            return Err(NO_MEMORY);
        }
        let code = unsafe { AParcel_writeStatusHeader(self.ptr_mut(), status) };
        unsafe { AStatus_delete(status) };
        check(code)
    }
    pub fn success(&mut self) -> Result {
        self.status(Exception::Success)
    }
    pub fn put_int(&mut self, n: i32) -> Result {
        check(unsafe { AParcel_writeInt32(self.ptr_mut(), n) })
    }
    pub fn put_long(&mut self, n: i64) -> Result {
        check(unsafe { AParcel_writeInt64(self.ptr_mut(), n) })
    }
    pub fn put_bool(&mut self, b: bool) -> Result {
        check(unsafe { AParcel_writeBool(self.ptr_mut(), b) })
    }
    pub fn put_float(&mut self, x: f32) -> Result {
        check(unsafe { AParcel_writeFloat(self.ptr_mut(), x) })
    }
    pub fn put_byte(&mut self, b: i8) -> Result {
        check(unsafe { AParcel_writeByte(self.ptr_mut(), b) })
    }
    pub fn put_string(&mut self, value: Option<&str>) -> Result {
        let (s, len) = match value {
            Some(v) if !v.as_bytes().contains(&0) => (
                v.as_ptr().cast(),
                i32::try_from(v.len()).map_err(|_| BAD_VALUE)?,
            ),
            Some(_) => return Err(BAD_VALUE),
            None => (ptr::null(), -1),
        };
        check(unsafe { AParcel_writeString(self.ptr_mut(), s, len) })
    }
    pub fn put_name(&mut self, name: &str) -> Result {
        self.put_string(Some(name))
    }
    pub fn put_binder(&mut self, handle: Option<&Handle>) -> Result {
        check(unsafe {
            AParcel_writeStrongBinder(self.ptr_mut(), handle.map_or(ptr::null_mut(), Handle::raw))
        })
    }
    pub fn put_fd(&mut self, fd: &impl AsFd) -> Result {
        check(unsafe { AParcel_writeParcelFileDescriptor(self.ptr_mut(), fd.as_fd().as_raw_fd()) })
    }
    /// Native BitTube writes binder_fd_object directly, unlike Java's
    /// ParcelFileDescriptor. Append the complete object so libbinder
    /// duplicates the descriptor and owns its lifetime and object offset.
    pub fn put_native_fd(&mut self, fd: &impl AsFd) -> Result {
        let mut value = Frame::new()?;
        value.put_fd(fd)?;
        if value.size() != 32 {
            return Err(BAD_VALUE);
        }
        value.seek(0)?;
        value.expect(1)?; // non-null Parcelable
        value.expect(0)?; // no secondary communication fd
        self.append(&value, 8, 24)
    }
    pub fn append(&mut self, src: &Parcel, start: i32, len: i32) -> Result {
        if start < 0 || len < 0 || start > src.size() - len {
            return Err(BAD_VALUE);
        }
        check(unsafe { AParcel_appendFrom(src.ptr(), self.ptr_mut(), start, len) })
    }
    pub fn copy(&mut self, src: &Parcel) -> Result {
        self.append(src, 0, src.size())
    }
    pub fn slice(&self, at: i32, len: i32) -> Result<Frame> {
        let mut frame = Frame::new()?;
        frame.append(self, at, len)?;
        Ok(frame)
    }
    pub fn take_slice(&self, len: i32) -> Result<Frame> {
        let at = self.pos();
        let frame = self.slice(at, len)?;
        self.seek(at + len)?;
        Ok(frame)
    }
    /// Reject embedded binders and FDs. The object table outside this range
    /// can contain legitimate handles, so flatten only the requested slice.
    pub fn flat(&self, at: i32, len: i32) -> Result<Vec<u8>> {
        if len <= 0 {
            return Err(BAD_VALUE);
        }
        let frame = self.slice(at, len)?;
        let mut bytes = vec![0; len as usize];
        check(unsafe { AParcel_marshal(frame.ptr(), bytes.as_mut_ptr(), 0, bytes.len()) })?;
        Ok(bytes)
    }
}
