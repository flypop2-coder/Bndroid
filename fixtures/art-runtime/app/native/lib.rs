//! Counter's JNI library is an ordinary APK client of Android's public
//! APIs. No guest service, framework implementation or app state is linked.
#![no_std]
use core::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr::null_mut,
    sync::atomic::{AtomicPtr, Ordering::Release},
};
use jni_sys::{
    JNI_ERR, JNI_OK, JNI_VERSION_1_6, JNIEnv, JavaVM, jboolean, jclass, jint, jlong, jobject,
    jstring,
};

mod assets;
mod image;
mod mappings;

static MACHINE: AtomicPtr<JavaVM> = AtomicPtr::new(null_mut());
// Force a real linker relocation to a writable word. Its enclosing page
// should become read-only immediately after Android's relocation phase.
#[used]
static RELOCATED: &AtomicPtr<JavaVM> = &MACHINE;

#[unsafe(no_mangle)]
unsafe extern "system" fn JNI_OnLoad(vm: *mut JavaVM, _: *mut c_void) -> jint {
    let mut env = null_mut();
    // SAFETY: ART supplied this VM and GetEnv checks the negotiated version.
    if vm.is_null()
        || unsafe { ((**vm).v1_2.GetEnv)(vm, &mut env, JNI_VERSION_1_6) } != JNI_OK
        || env.is_null()
    {
        return JNI_ERR;
    }
    MACHINE.store(vm, Release);
    JNI_VERSION_1_6
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_bndroid_counter_CounterMath_next(
    _: *mut JNIEnv,
    _: jclass,
    value: jint,
) -> jint {
    if cfg!(feature = "crash-probe") {
        const MESSAGE: &[u8] = b"COUNTER_NATIVE_STOP_ARMED\n";
        // SAFETY: intentional process-death gate. Only this guest process
        // can be signalled here. An incomplete marker fails the gate.
        unsafe {
            if libc::write(1, MESSAGE.as_ptr().cast(), MESSAGE.len()) == MESSAGE.len() as isize {
                libc::kill(libc::getpid(), libc::SIGKILL);
            }
        }
        return -1;
    }
    value.wrapping_add(1)
}
fn location() -> Option<libc::Dl_info> {
    let mut info = MaybeUninit::uninit();
    // SAFETY: the current library stays loaded while its JNI entry runs.
    unsafe {
        if libc::dladdr(JNI_OnLoad as *const c_void, info.as_mut_ptr()) == 0 {
            None
        } else {
            Some(info.assume_init())
        }
    }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_org_bndroid_counter_CounterMath_location(
    env: *mut JNIEnv,
    _: jclass,
) -> jstring {
    let Some(info) = location() else {
        return null_mut();
    };
    if info.dli_fname.is_null() {
        return null_mut();
    }
    // SAFETY: path storage belongs to the Android linker. NewStringUTF
    // copies it into a fresh local reference in this thread's JNIEnv.
    unsafe { ((**env).v1_6.NewStringUTF)(env, info.dli_fname) }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_org_bndroid_counter_CounterMath_verify(
    env: *mut JNIEnv,
    _: jclass,
    uid: jint,
) -> jlong {
    let mut vm = null_mut();
    // SAFETY: valid JNI out-parameter on the current ART thread.
    if unsafe { ((**env).v1_6.GetJavaVM)(env, &mut vm) } != JNI_OK {
        return -1;
    }
    image::verify(vm, uid)
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_org_bndroid_counter_CounterMath_readAsset(
    env: *mut JNIEnv,
    _: jclass,
    assets: jobject,
) -> jboolean {
    // SAFETY: Java supplies a live AssetManager for the duration of the call.
    unsafe { assets::check(env, assets) }
}

unsafe fn with_path(env: *mut JNIEnv, path: jstring, test: fn(&core::ffi::CStr) -> bool) -> bool {
    if path.is_null() {
        return false;
    }
    // SAFETY: ART supplied a local jstring, and its bytes are released
    // exactly once in the originating JNI environment after the test.
    unsafe {
        let ptr = ((**env).v1_6.GetStringUTFChars)(env, path, null_mut());
        if ptr.is_null() {
            return false;
        }
        let result = test(core::ffi::CStr::from_ptr(ptr));
        ((**env).v1_6.ReleaseStringUTFChars)(env, path, ptr);
        result
    }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_org_bndroid_counter_CounterMath_sharedCounter(
    env: *mut JNIEnv,
    _: jclass,
    path: jstring,
) -> jboolean {
    // SAFETY: this is the calling thread's local path.
    unsafe { with_path(env, path, mappings::shared) }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_org_bndroid_counter_CounterMath_privateCounter(
    env: *mut JNIEnv,
    _: jclass,
    path: jstring,
) -> jboolean {
    // SAFETY: this is the calling thread's local path.
    unsafe { with_path(env, path, mappings::private) }
}
