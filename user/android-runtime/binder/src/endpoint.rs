use crate::{BAD_VALUE, DEAD, Frame, NO_MEMORY, Parcel, Result, UNKNOWN, check, sys};
use std::{
    cell::Cell,
    ffi::{CStr, c_void},
    ptr::{self, NonNull},
    rc::Rc,
};

/// A single strong NDK reference. Local and remote identities compare by
/// the Binder node, even if the NDK returns distinct process-local wrappers.
#[derive(Debug)]
pub struct Handle(NonNull<sys::Binder>);
impl Handle {
    pub(crate) unsafe fn take(raw: *mut sys::Binder) -> Option<Self> {
        NonNull::new(raw).map(Self)
    }
    pub(crate) fn raw(&self) -> *mut sys::Binder {
        self.0.as_ptr()
    }
    pub fn id(&self) -> u64 {
        self.raw() as u64
    }
    pub fn remote(&self) -> bool {
        unsafe { sys::AIBinder_isRemote(self.raw()) }
    }
    pub fn alive(&self) -> bool {
        unsafe { sys::AIBinder_isAlive(self.raw()) }
    }
    pub fn ping(&self) -> Result {
        check(unsafe { sys::AIBinder_ping(self.raw()) })
    }
    pub fn associate(&self, class: Class) -> Result {
        if unsafe { sys::AIBinder_associateClass(self.raw(), class.0.as_ptr()) } {
            Ok(())
        } else {
            Err(BAD_VALUE)
        }
    }
    pub fn prepare(&self) -> Result<Frame> {
        let mut raw = ptr::null_mut();
        let code = unsafe { sys::AIBinder_prepareTransaction(self.raw(), &mut raw) };
        let frame = unsafe { Frame::take(raw) };
        check(code)?;
        frame
    }
    fn send(&self, code: u32, request: Frame, flags: u32) -> Result<Option<Frame>> {
        let mut input = request.into_raw();
        let mut output = ptr::null_mut();
        // AIBinder_transact consumes its request and sets the pointer to
        // null. Release any residual frame even on a transport error.
        let result =
            unsafe { sys::AIBinder_transact(self.raw(), code, &mut input, &mut output, flags) };
        drop(unsafe { Frame::take(input) });
        let reply = unsafe { Frame::take(output) }.ok();
        check(result)?;
        Ok(reply)
    }
    pub fn transact(&self, code: u32, request: Frame) -> Result<Frame> {
        self.send(code, request, 0)?.ok_or(BAD_VALUE)
    }
    pub fn oneway(&self, code: u32, encode: impl FnOnce(&mut Parcel) -> Result) -> Result {
        let mut request = self.prepare()?;
        encode(&mut request)?;
        self.send(code, request, 1).map(drop)
    }
}
impl Clone for Handle {
    fn clone(&self) -> Self {
        unsafe { sys::AIBinder_incStrong(self.raw()) };
        Self(self.0)
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { sys::AIBinder_decStrong(self.raw()) }
    }
}
impl PartialEq for Handle {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
            || unsafe {
                !sys::AIBinder_lt(self.raw(), other.raw())
                    && !sys::AIBinder_lt(other.raw(), self.raw())
            }
    }
}
impl Eq for Handle {}

/// A class defined by the process. The NDK retains the descriptor and class
/// definition for the process lifetime. Each instance has its own callback.
#[derive(Clone, Copy)]
pub struct Class(NonNull<sys::Class>);
type Callback = dyn Fn(u64, u32, &Parcel, &mut Parcel) -> Result;
pub struct Endpoint(Box<Callback>);
impl Class {
    pub fn define(desc: &'static CStr) -> Result<Self> {
        let raw = unsafe { sys::AIBinder_Class_define(desc.as_ptr(), create, destroy, invoke) };
        NonNull::new(raw).map(Self).ok_or(NO_MEMORY)
    }
    /// A fresh class for Android's raw ParcelableListBinder protocol.
    /// This receiver is not an AIDL interface. The first word is a count.
    pub fn parcelable_list() -> Result<Self> {
        let class = Self::define(c"android.media.session.ParcelableListBinder")?;
        // No instances or other references exist until we return.
        unsafe { sys::AIBinder_Class_disableInterfaceTokenHeader(class.0.as_ptr()) };
        Ok(class)
    }
    pub fn endpoint(
        &self,
        handler: impl Fn(u64, u32, &Parcel, &mut Parcel) -> Result + 'static,
    ) -> Result<Handle> {
        let state = Box::into_raw(Box::new(Endpoint(Box::new(handler))));
        let raw = unsafe { sys::AIBinder_new(self.0.as_ptr(), state.cast()) };
        unsafe { Handle::take(raw) }.ok_or_else(|| {
            unsafe { drop(Box::from_raw(state)) };
            NO_MEMORY
        })
    }
    pub fn token(&self) -> Result<Handle> {
        self.endpoint(|_, _, _, _| Err(UNKNOWN))
    }
}
unsafe extern "C" fn create(cookie: *mut c_void) -> *mut c_void {
    cookie
}
unsafe extern "C" fn destroy(cookie: *mut c_void) {
    if !cookie.is_null() {
        unsafe { drop(Box::from_raw(cookie.cast::<Endpoint>())) }
    }
}
unsafe extern "C" fn invoke(
    binder: *mut sys::Binder,
    code: u32,
    input: *const sys::Parcel,
    output: *mut sys::Parcel,
) -> i32 {
    let context = unsafe { sys::AIBinder_getUserData(binder) }.cast::<Endpoint>();
    if context.is_null() || input.is_null() {
        return BAD_VALUE;
    }
    let endpoint = unsafe { &*context };
    let input = Parcel(input.cast_mut());
    // Some one-way calls arrive without an output. Provide a disposable
    // scratch parcel so an unexpected synchronous op cannot dereference null.
    let mut scratch;
    let mut borrowed;
    let out = if output.is_null() {
        scratch = match Frame::new() {
            Ok(v) => v,
            Err(e) => return e,
        };
        &mut *scratch
    } else {
        borrowed = Parcel(output);
        &mut borrowed
    };
    (endpoint.0)(binder as u64, code, &input, out)
        .err()
        .unwrap_or(0)
}

/// The receipt is updated after dispatch. No mutable reference to a service
/// record crosses a Binder wait or an onDeath callback.
pub struct DeathWatch {
    recipient: NonNull<sys::Recipient>,
    counter: Rc<Cell<u32>>,
    _owner: Handle,
}
impl DeathWatch {
    pub fn new(owner: &Handle) -> Result<Self> {
        // The kernel delivers callbacks synchronously on our one polling
        // thread. The cookie has an independent lifetime until onUnlinked.
        let counter = Rc::new(Cell::new(0));
        let recipient =
            NonNull::new(unsafe { sys::AIBinder_DeathRecipient_new(died) }).ok_or(NO_MEMORY)?;
        let cookie = Rc::into_raw(counter.clone()).cast_mut().cast();
        unsafe { sys::AIBinder_DeathRecipient_setOnUnlinked(recipient.as_ptr(), unlinked) };
        let watch = Self {
            recipient,
            counter,
            _owner: owner.clone(),
        };
        check(unsafe { sys::AIBinder_linkToDeath(owner.raw(), recipient.as_ptr(), cookie) })?;
        Ok(watch)
    }
    pub fn count(&self) -> u32 {
        self.counter.get()
    }
    pub fn check(&self) -> Result {
        if self.count() != 0 { Err(DEAD) } else { Ok(()) }
    }
}
unsafe extern "C" fn died(ctx: *mut c_void) {
    let counter = unsafe { &*ctx.cast::<Cell<u32>>() };
    counter.set(counter.get().saturating_add(1));
}
unsafe extern "C" fn unlinked(ctx: *mut c_void) {
    unsafe { drop(Rc::from_raw(ctx.cast::<Cell<u32>>())) }
}
impl Drop for DeathWatch {
    fn drop(&mut self) {
        unsafe { sys::AIBinder_DeathRecipient_delete(self.recipient.as_ptr()) }
    }
}
