//! Use libandroid.so directly. The manager is a borrowed Java resource,
//! each successful AAssetManager_open returns one owned asset.
use core::{
    ffi::{c_char, c_void},
    ptr::NonNull,
};
use jni_sys::{JNIEnv, jobject};

enum Manager {}
enum RawAsset {}
unsafe extern "C" {
    fn AAssetManager_fromJava(env: *mut JNIEnv, object: jobject) -> *mut Manager;
    fn AAssetManager_open(manager: *mut Manager, path: *const c_char, mode: i32) -> *mut RawAsset;
    fn AAsset_getLength64(asset: *mut RawAsset) -> i64;
    fn AAsset_read(asset: *mut RawAsset, buf: *mut c_void, count: usize) -> i32;
    fn AAsset_close(asset: *mut RawAsset);
}
struct Asset(NonNull<RawAsset>);
impl Drop for Asset {
    fn drop(&mut self) {
        // SAFETY: a unique, open asset belongs to this wrapper.
        unsafe {
            AAsset_close(self.0.as_ptr());
        }
    }
}
pub(super) unsafe fn check(env: *mut JNIEnv, assets: jobject) -> bool {
    const EXPECTED: &[u8] = b"Bndroid Counter\n";
    const STREAMING: i32 = 2;
    if assets.is_null() {
        return false;
    }
    // SAFETY: a live local reference keeps the borrowed manager valid.
    // Each buffer lives through its entire synchronous read.
    unsafe {
        let manager = AAssetManager_fromJava(env, assets);
        if manager.is_null() {
            return false;
        }
        let Some(asset) = NonNull::new(AAssetManager_open(
            manager,
            c"counter.txt".as_ptr(),
            STREAMING,
        ))
        .map(Asset) else {
            return false;
        };
        let raw = asset.0.as_ptr();
        let mut buf = [0u8; EXPECTED.len() + 1];
        let valid = AAsset_getLength64(raw) == EXPECTED.len() as i64
            && AAsset_read(raw, buf.as_mut_ptr().cast(), buf.len()) == EXPECTED.len() as i32
            && &buf[..EXPECTED.len()] == EXPECTED
            && AAsset_read(raw, buf.as_mut_ptr().cast(), 1) == 0;
        drop(asset);
        let missing =
            NonNull::new(AAssetManager_open(manager, c"missing.txt".as_ptr(), 0)).map(Asset);
        valid && missing.is_none()
    }
}
