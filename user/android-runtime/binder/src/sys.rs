//! ABI subset used from the verified Android 16 libbinder_ndk.
//! All pointer ownership and exception handling stays in this crate.
use std::ffi::{c_char, c_void};
#[repr(C)]
pub struct Binder {
    _private: [u8; 0],
}
#[repr(C)]
pub struct Class {
    _private: [u8; 0],
}
#[repr(C)]
pub struct Parcel {
    _private: [u8; 0],
}
#[repr(C)]
pub struct Status {
    _private: [u8; 0],
}
#[repr(C)]
pub struct Recipient {
    _private: [u8; 0],
}
pub type Allocator = unsafe extern "C" fn(*mut c_void, i32, *mut *mut c_char) -> bool;
pub type Bytes = unsafe extern "C" fn(*mut c_void, i32, *mut *mut i8) -> bool;
pub type Callback = unsafe extern "C" fn(*mut Binder, u32, *const Parcel, *mut Parcel) -> i32;
#[cfg_attr(target_os = "android", link(name = "binder_ndk"))]
unsafe extern "C" {
    pub fn AIBinder_Class_define(
        desc: *const c_char,
        create: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        destroy: unsafe extern "C" fn(*mut c_void),
        callback: Callback,
    ) -> *mut Class;
    pub fn AIBinder_Class_disableInterfaceTokenHeader(class: *mut Class);
    pub fn AIBinder_getCallingPid() -> i32;
    pub fn AIBinder_getCallingUid() -> u32;
    pub fn AIBinder_getUserData(b: *mut Binder) -> *mut c_void;
    pub fn AIBinder_new(class: *const Class, data: *mut c_void) -> *mut Binder;
    pub fn AIBinder_isRemote(b: *const Binder) -> bool;
    pub fn AIBinder_isAlive(b: *const Binder) -> bool;
    pub fn AIBinder_lt(a: *const Binder, b: *const Binder) -> bool;
    pub fn AIBinder_ping(b: *mut Binder) -> i32;
    pub fn AIBinder_incStrong(b: *mut Binder);
    pub fn AIBinder_decStrong(b: *mut Binder);
    pub fn AIBinder_associateClass(b: *mut Binder, c: *const Class) -> bool;
    pub fn AIBinder_prepareTransaction(b: *mut Binder, p: *mut *mut Parcel) -> i32;
    pub fn AIBinder_transact(
        b: *mut Binder,
        code: u32,
        input: *mut *mut Parcel,
        out: *mut *mut Parcel,
        flags: u32,
    ) -> i32;
    pub fn AIBinder_DeathRecipient_new(
        callback: unsafe extern "C" fn(*mut c_void),
    ) -> *mut Recipient;
    pub fn AIBinder_DeathRecipient_setOnUnlinked(
        recipient: *mut Recipient,
        cb: unsafe extern "C" fn(*mut c_void),
    );
    pub fn AIBinder_DeathRecipient_delete(recipient: *mut Recipient);
    pub fn AIBinder_linkToDeath(b: *mut Binder, r: *mut Recipient, data: *mut c_void) -> i32;
    pub fn AParcel_create() -> *mut Parcel;
    pub fn AParcel_delete(p: *mut Parcel);
    pub fn AParcel_appendFrom(src: *const Parcel, dst: *mut Parcel, at: i32, len: i32) -> i32;
    pub fn AParcel_marshal(p: *const Parcel, dst: *mut u8, at: usize, len: usize) -> i32;
    pub fn AParcel_unmarshal(p: *mut Parcel, src: *const u8, len: usize) -> i32;
    pub fn AParcel_getDataPosition(p: *const Parcel) -> i32;
    pub fn AParcel_getDataSize(p: *const Parcel) -> i32;
    pub fn AParcel_setDataPosition(p: *const Parcel, pos: i32) -> i32;
    pub fn AParcel_readInt32(p: *const Parcel, out: *mut i32) -> i32;
    pub fn AParcel_readInt64(p: *const Parcel, out: *mut i64) -> i32;
    pub fn AParcel_readBool(p: *const Parcel, out: *mut bool) -> i32;
    pub fn AParcel_readString(p: *const Parcel, cookie: *mut c_void, alloc: Allocator) -> i32;
    pub fn AParcel_readByteArray(p: *const Parcel, cookie: *mut c_void, alloc: Bytes) -> i32;
    pub fn AParcel_readStrongBinder(p: *const Parcel, b: *mut *mut Binder) -> i32;
    pub fn AParcel_readParcelFileDescriptor(p: *const Parcel, fd: *mut i32) -> i32;
    pub fn AParcel_writeInt32(p: *mut Parcel, x: i32) -> i32;
    pub fn AParcel_writeInt64(p: *mut Parcel, x: i64) -> i32;
    pub fn AParcel_writeBool(p: *mut Parcel, x: bool) -> i32;
    pub fn AParcel_writeFloat(p: *mut Parcel, x: f32) -> i32;
    pub fn AParcel_writeByte(p: *mut Parcel, x: i8) -> i32;
    pub fn AParcel_writeString(p: *mut Parcel, x: *const c_char, len: i32) -> i32;
    pub fn AParcel_writeStrongBinder(p: *mut Parcel, b: *mut Binder) -> i32;
    pub fn AParcel_writeParcelFileDescriptor(p: *mut Parcel, fd: i32) -> i32;
    pub fn AParcel_readStatusHeader(p: *const Parcel, status: *mut *mut Status) -> i32;
    pub fn AParcel_writeStatusHeader(p: *mut Parcel, status: *const Status) -> i32;
    pub fn AStatus_fromExceptionCode(code: i32) -> *mut Status;
    pub fn AStatus_fromServiceSpecificError(code: i32) -> *mut Status;
    pub fn AStatus_getExceptionCode(s: *const Status) -> i32;
    pub fn AStatus_delete(s: *mut Status);
}
