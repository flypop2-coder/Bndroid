#![no_std]
// The same allocation-free owner is exercised by bndr-sm's host tests.
#[path = "../../crates/bndr-sm/src/android_broadcast.rs"]
mod android_broadcast;
#[path = "../../crates/bndr-sm/src/android_channels.rs"]
mod android_channels;
#[path = "../../crates/bndr-sm/src/android_clip.rs"]
mod android_clip;
#[path = "../../crates/bndr-sm/src/android_content.rs"]
mod android_content;
#[path = "../../crates/bndr-sm/src/android_extras.rs"]
mod android_extras;
#[path = "../../crates/bndr-sm/src/android_parcel.rs"]
mod android_parcel;
#[path = "../../crates/bndr-sm/src/android_service.rs"]
mod android_service;
#[path = "../../crates/bndr-sm/src/application_lifecycle.rs"]
mod lifecycle;
use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, Ordering},
};
use lifecycle::{Application, Error, FinishEvent, LaunchPermit, Peer, Phase, TaskEvent};

// The polling manager owns each record and makes calls sequentially.
// The C side initializes storage to zero and never mutates its fields.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_service_start(service: *mut android_service::Service) -> i32 {
    unsafe { &mut *service }.start().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_service_stop(
    service: *mut android_service::Service,
    id: i32,
) -> i32 {
    unsafe { &mut *service }.stop(id) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_service_bind(
    service: *mut android_service::Service,
    auto_create: bool,
) -> i32 {
    unsafe { &mut *service }.bind(auto_create) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_service_unbind(service: *mut android_service::Service) -> i32 {
    unsafe { &mut *service }.unbind() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_service_publish(service: *mut android_service::Service) -> i32 {
    unsafe { &mut *service }.publish() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_service_unbound(service: *mut android_service::Service) -> i32 {
    unsafe { &mut *service }.unbound(true) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_service_finish(service: *mut android_service::Service) -> i32 {
    unsafe { &mut *service }.finish() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_service_done(
    service: *mut android_service::Service,
    kind: i32,
    id: i32,
    result: i32,
) -> i32 {
    unsafe { &mut *service }.done(kind, id, result) as i32
}

struct Store {
    locked: AtomicBool,
    application: UnsafeCell<Application>,
}
// Every access is serialized; the guard is dropped before any Binder/FFI call.
unsafe impl Sync for Store {}
static STORE: Store = Store {
    locked: AtomicBool::new(false),
    application: UnsafeCell::new(Application::new()),
};
struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        STORE.locked.store(false, Ordering::Release);
    }
}
fn with<T>(action: impl FnOnce(&mut Application) -> T) -> T {
    while STORE
        .locked
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    let _guard = Guard;
    action(unsafe { &mut *STORE.application.get() })
}
fn status(result: Result<(), Error>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(Error::PermissionDenied) => 1,
        Err(Error::InvalidArgument) => 2,
        Err(Error::InvalidState) => 3,
        Err(Error::Stale) => 4,
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_authorize(uid: u32, profile: u32, sequence: u64) -> i32 {
    status(with(|app| {
        app.authorize_launch(LaunchPermit {
            uid,
            profile,
            sequence,
        })
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_attach(
    pid: u32,
    uid: u32,
    profile: u32,
    sequence: u64,
    endpoint: u64,
    callback: u64,
) -> i32 {
    status(with(|app| {
        app.attach(Peer { pid, uid, profile }, sequence, endpoint, callback)
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_ack(
    pid: u32,
    uid: u32,
    profile: u32,
    sequence: u64,
    callback: u64,
) -> i32 {
    status(with(|app| {
        app.acknowledge(Peer { pid, uid, profile }, sequence, callback)
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_begin_bind(sequence: u64, endpoint: u64) -> i32 {
    status(with(|app| app.begin_bind(sequence, endpoint)))
}
#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_finish_bind(
    pid: u32,
    uid: u32,
    profile: u32,
    sequence: u64,
    on_create_ns: i64,
) -> i32 {
    status(with(|app| {
        app.finish_bind(Peer { pid, uid, profile }, sequence, on_create_ns)
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_launch(
    sequence: u64,
    endpoint: u64,
    token: u64,
    callback: u64,
) -> i32 {
    status(with(|app| app.launch(sequence, endpoint, token, callback)))
}
#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_redirect(
    pid: u32,
    uid: u32,
    profile: u32,
    sequence: u64,
    previous: u64,
    token: u64,
    callback: u64,
) -> i32 {
    status(with(|app| {
        app.redirect(
            Peer { pid, uid, profile },
            sequence,
            previous,
            token,
            callback,
        )
    }))
}

#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_started(
    pid: u32,
    uid: u32,
    profile: u32,
    sequence: u64,
    token: u64,
    callback: u64,
) -> i32 {
    status(with(|app| {
        app.started(Peer { pid, uid, profile }, sequence, token, callback)
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_task_event(
    pid: u32,
    uid: u32,
    profile: u32,
    sequence: u64,
    caller: u64,
    child: u64,
    event: u32,
) -> i32 {
    let event = match event {
        1 => TaskEvent::Open,
        2 => TaskEvent::ParentPaused,
        3 => TaskEvent::ParentStopped,
        4 => TaskEvent::ChildResumed,
        5 => TaskEvent::Close,
        6 => TaskEvent::ChildPaused,
        7 => TaskEvent::ChildStopped,
        8 => TaskEvent::ChildDestroyed,
        9 => TaskEvent::ParentResumed,
        10 => TaskEvent::NewIntent,
        11 => TaskEvent::IntentPaused,
        12 => TaskEvent::IntentResumed,
        13 => TaskEvent::ReplaceParent,
        14 => TaskEvent::ReplacingPaused,
        15 => TaskEvent::ReplacingStopped,
        16 => TaskEvent::ReplacingDestroyed,
        17 => TaskEvent::ReplacementResumed,
        _ => return status(Err(Error::InvalidArgument)),
    };
    status(with(|app| {
        app.task_event(Peer { pid, uid, profile }, sequence, caller, child, event)
    }))
}

#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_finish_activity(
    pid: u32,
    uid: u32,
    profile: u32,
    sequence: u64,
    token: u64,
    event: u32,
) -> i32 {
    let event = match event {
        1 => FinishEvent::Request,
        2 => FinishEvent::Paused,
        3 => FinishEvent::Stopped,
        4 => FinishEvent::Destroyed,
        _ => return status(Err(Error::InvalidArgument)),
    };
    status(with(|app| {
        app.finish_activity(Peer { pid, uid, profile }, sequence, token, event)
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_finishing_reader(
    pid: u32,
    uid: u32,
    profile: u32,
    sequence: u64,
) -> bool {
    with(|app| app.finishing_reader(Peer { pid, uid, profile }, sequence))
}
#[unsafe(no_mangle)]
pub extern "C" fn bndroid_app_death(sequence: u64, endpoint: u64) -> i32 {
    status(with(|app| app.died(sequence, endpoint)))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_app_snapshot(output: *mut u64) -> i32 {
    if output.is_null() {
        return 2;
    }
    let values = with(|app| {
        let (phase, permit, peer) = app.snapshot();
        [
            match phase {
                Phase::Vacant => 0,
                Phase::AwaitingAttach => 1,
                Phase::Attached => 2,
                Phase::Responsive => 3,
                Phase::Dead => 4,
                Phase::BindingApplication => 5,
                Phase::Bound => 6,
                Phase::StartingActivity => 7,
                Phase::Started => 8,
                Phase::Pausing => 9,
                Phase::Stopping => 10,
                Phase::Destroying => 11,
                Phase::Finished => 12,
            },
            peer.map_or(0, |p| p.pid as u64),
            permit.map_or(0, |p| p.uid as u64),
            permit.map_or(0, |p| p.profile as u64),
            permit.map_or(0, |p| p.sequence),
        ]
    });
    // Internal C adapter supplies writable storage for exactly five u64s.
    unsafe {
        core::ptr::copy_nonoverlapping(values.as_ptr(), output, values.len());
    }
    0
}
// All strings here are validated, NUL-terminated manager-owned buffers.
// Action sets have no pointers or alignment requirements. Registrations
// are staged in a private copy and only published after the full request.
const _: () = assert!(core::mem::size_of::<android_broadcast::Actions>() == 4096);
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_receiver_register(
    actions: *mut android_broadcast::Actions,
    package: *const core::ffi::c_char,
    name: *const core::ffi::c_char,
) -> i32 {
    unsafe {
        (&mut *actions)
            .register(
                core::ffi::CStr::from_ptr(package).to_bytes(),
                core::ffi::CStr::from_ptr(name).to_bytes(),
            )
            .map_or(-1, |n| n as i32)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_receiver_matches(
    actions: *const android_broadcast::Actions,
    name: *const core::ffi::c_char,
) -> bool {
    unsafe { (&*actions).contains(core::ffi::CStr::from_ptr(name).to_bytes()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_absent_broadcast(
    package: *const core::ffi::c_char,
    data: *const u8,
    size: usize,
    template: *const u8,
    length: usize,
) -> bool {
    if data.is_null() || template.is_null() || length > 256 || size > 768 {
        return false;
    }
    unsafe {
        android_broadcast::absent_peer(
            core::ffi::CStr::from_ptr(package).to_bytes(),
            core::slice::from_raw_parts(data, size),
            core::slice::from_raw_parts(template, length),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_broadcast_action(
    package: *const core::ffi::c_char,
    data: *const u8,
    size: usize,
) -> bool {
    unsafe {
        android_broadcast::decode_action(
            core::ffi::CStr::from_ptr(package).to_bytes(),
            core::slice::from_raw_parts(data, size),
        )
        .is_some()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_app_extras(data: *const u8, size: usize) -> bool {
    if data.is_null() || size > android_extras::MAX_BYTES {
        return false;
    }
    // The adapter holds the isolated flat bytes for this call only.
    android_extras::valid(unsafe { core::slice::from_raw_parts(data, size) })
}

/// Return the unique nested key as ASCII for the Android String8
/// creator-token directory. The C adapter owns all three extents.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_startup_extra(
    data: *const u8,
    size: usize,
    sample: *const u8,
    length: usize,
    offset: usize,
    tail: usize,
    key: *mut u8,
) -> usize {
    if data.is_null()
        || sample.is_null()
        || key.is_null()
        || size > android_extras::MAX_BYTES
        || length > android_extras::MAX_BYTES
        || offset <= 4
        || offset >= tail
        || tail >= length
    {
        return 0;
    }
    let input = unsafe { core::slice::from_raw_parts(data, size) };
    let template = unsafe { core::slice::from_raw_parts(sample, length) };
    let Some(name) = android_extras::startup(input, &template[4..offset], &template[tail..]) else {
        return 0;
    };
    if name.len() > 256 {
        return 0;
    }
    for (i, unit) in android_parcel::units(name).enumerate() {
        if !(0x20..=0x7e).contains(&unit) {
            return 0;
        }
        unsafe {
            key.add(i).write(unit as u8);
        }
    }
    name.len() / 2
}

// The adapter passes one isolated, object-free request and writable
// storage for the two bounded parcel extents and text presence flag.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_app_clip(
    data: *const u8,
    size: usize,
    output: *mut android_clip::Layout,
) -> bool {
    if data.is_null() || output.is_null() || size > android_clip::MAX_BYTES {
        return false;
    }
    if let Some(layout) = android_clip::decode(unsafe { core::slice::from_raw_parts(data, size) }) {
        unsafe { output.write(layout) };
        return true;
    }
    false
}

// The native owner passes disjoint flat bytes and storage for every
// channel descriptor. No output is consumed on a failed decode.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_channels(
    data: *const u8,
    size: usize,
    records: *mut android_channels::Record,
    capacity: usize,
) -> i32 {
    if data.is_null()
        || records.is_null()
        || size > android_channels::MAX_BYTES
        || capacity != android_channels::MAX_CHANNELS
    {
        return -1;
    }
    let data = unsafe { core::slice::from_raw_parts(data, size) };
    let records = unsafe { core::slice::from_raw_parts_mut(records, capacity) };
    android_channels::decode(data, records).map_or(-1, |count| count as i32)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_app_text(data: *const u8, size: usize) -> bool {
    if data.is_null() || size > 4096 {
        return false;
    }
    android_clip::plain_text(unsafe { core::slice::from_raw_parts(data, size) })
}

// The adapter isolates a complete Intent prefix without Binder objects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_activity_data(
    data: *const u8,
    size: usize,
    output: *mut android_content::Key,
) -> bool {
    if data.is_null() || output.is_null() || size > android_content::MAX_URI + 96 {
        return false;
    }
    let bytes = unsafe { core::slice::from_raw_parts(data, size) };
    if let Some(key) = android_content::activity_data(bytes) {
        unsafe { output.write(key) };
        return true;
    }
    false
}

// The adapter supplies a complete, flat Uri and fixed-size key storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_content_key(
    data: *const u8,
    size: usize,
    output: *mut android_content::Key,
) -> bool {
    if data.is_null() || output.is_null() || size > android_content::MAX_URI + 16 {
        return false;
    }
    if let Some(key) = android_content::decode(unsafe { core::slice::from_raw_parts(data, size) }) {
        unsafe { output.write(key) };
        return true;
    }
    false
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bndroid_content_matches(
    registered: *const android_content::Key,
    event: *const android_content::Key,
    descendants: bool,
    skip: bool,
) -> bool {
    match unsafe { (registered.as_ref(), event.as_ref()) } {
        (Some(key), Some(uri)) => key.receives(uri, descendants, skip),
        _ => false,
    }
}

unsafe extern "C" {
    fn abort() -> !;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { abort() }
}
