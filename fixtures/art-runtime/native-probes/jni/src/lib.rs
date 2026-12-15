//! JNI exercised from the signed ManagedMain APK. No dependency on the
//! AndroidBox service layer. ART and its library namespace own this module.
#![deny(unsafe_op_in_unsafe_fn)]
use jni::{
    JNIEnv, JavaVM,
    objects::{JClass, JIntArray, JValue, ReleaseMode},
    sys::{self, JNI_ERR, JNI_VERSION_1_6, jint, jstring},
};
use std::{
    ffi::{CStr, c_void},
    mem::MaybeUninit,
    ptr, thread,
};

/// # Safety
/// Called only by the Android runtime with its live VM handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn JNI_OnLoad(vm: *mut sys::JavaVM, _: *mut c_void) -> jint {
    // SAFETY: ART owns the VM for the lifetime of the library.
    let Ok(vm) = (unsafe { JavaVM::from_raw(vm) }) else {
        return JNI_ERR;
    };
    if vm.get_env().is_ok() {
        JNI_VERSION_1_6
    } else {
        JNI_ERR
    }
}

/// # Safety
/// ManagedMain hands the native method a local array until this call
/// returns. No other thread has a reference to that array.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_ManagedMain_mutate(
    mut env: JNIEnv,
    _: JClass,
    array: JIntArray,
) -> jint {
    // SAFETY: The caller owns the array exclusively and the guard drops
    // before this function returns, including when ART supplied a copy.
    let Ok(mut values) = (unsafe { env.get_array_elements(&array, ReleaseMode::CopyBack) }) else {
        return -1;
    };
    let mut sum = 0_i32;
    for value in values.iter_mut() {
        sum = sum.wrapping_add(*value);
        *value = value.wrapping_add(10);
    }
    sum
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ManagedMain_attachedCallback(env: JNIEnv, class: JClass) -> jint {
    let Ok(vm) = env.get_java_vm() else { return -1 };
    let Ok(owner) = env.new_global_ref(class) else {
        return -1;
    };
    // A local JNIEnv or class reference must not travel to the worker.
    // Scope the attach guard inside the worker, retaining the global on
    // the VM thread until the worker has detached and joined.
    thread::scope(|scope| {
        let Ok(worker) = thread::Builder::new().spawn_scoped(scope, || {
            let Ok(mut worker) = vm.attach_current_thread() else {
                return -1;
            };
            let result = worker
                .call_static_method(&owner, "callback", "(I)I", &[JValue::Int(41)])
                .and_then(|r| r.i());
            if worker.exception_check().unwrap_or(true) {
                let _ = worker.exception_describe();
                let _ = worker.exception_clear();
                return -1;
            }
            result.unwrap_or(-1)
        }) else {
            return -1;
        };
        worker.join().unwrap_or(-1)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ManagedMain_reject(mut env: JNIEnv, _: JClass) {
    let _ = env.throw_new("java/lang/IllegalArgumentException", "native rejection");
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ManagedMain_nativePath(env: JNIEnv, _: JClass) -> jstring {
    let mut info = MaybeUninit::<libc::Dl_info>::uninit();
    // SAFETY: dladdr fills the record on success. The path remains valid
    // while the library that contains this function is pinned by ART.
    let path = unsafe {
        if libc::dladdr(
            Java_ManagedMain_nativePath as *const c_void,
            info.as_mut_ptr(),
        ) == 0
        {
            return ptr::null_mut();
        }
        let name = info.assume_init().dli_fname;
        if name.is_null() {
            return ptr::null_mut();
        }
        CStr::from_ptr(name)
    };
    path.to_str()
        .ok()
        .and_then(|p| env.new_string(p).ok())
        .map_or(ptr::null_mut(), |v| v.into_raw())
}
