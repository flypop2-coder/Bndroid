//! Change the native buffer size without disconnecting the producer.
use super::Opaque;

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_fromSurface(env: Opaque, surface: Opaque) -> Opaque;
    fn ANativeWindow_setBuffersGeometry(window: Opaque, w: i32, h: i32, format: i32) -> i32;
    fn ANativeWindow_release(window: Opaque);
}

// SAFETY: private static native method. The VM provides a live JNIEnv and
// local Surface reference for this call. Never retain either Java pointer.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_org_bndroid_preview_CpuLayers_resizeWindow(
    env: Opaque,
    _: Opaque,
    surface: Opaque,
    width: i32,
    height: i32,
) -> u8 {
    if surface.is_null()
        || !(1..=4096).contains(&width)
        || !(1..=4096).contains(&height)
        || width * height > 3 * 1024 * 1024
    {
        return 0;
    }
    // SAFETY: fromSurface returns one acquired reference. Format zero
    // selects the consumer format. Release even on a rejected resize.
    unsafe {
        let window = ANativeWindow_fromSurface(env, surface);
        if window.is_null() {
            return 0;
        }
        let result = ANativeWindow_setBuffersGeometry(window, width, height, 0);
        ANativeWindow_release(window);
        u8::from(result == 0)
    }
}
