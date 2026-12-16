//! NDK window ownership and Android 16 queue operations. EGL's framework
//! wrapper has already connected the window as an EGL producer. Calling
//! ANativeWindow_lock here would attempt a second, incompatible CPU connect.
#[cfg(any(test, target_os = "android"))]
fn rgb565([r, g, b, _]: [u8; 4]) -> u16 {
    (u16::from(r >> 3) << 11) | (u16::from(g >> 2) << 5) | u16::from(b >> 3)
}

#[cfg(test)]
#[test]
fn pack_native_rgb565() {
    assert_eq!(rgb565([255, 0, 0, 255]), 0xf800);
    assert_eq!(rgb565([0, 255, 0, 0]), 0x07e0);
    assert_eq!(rgb565([0, 0, 255, 127]), 0x001f);
    assert_eq!(rgb565([255; 4]), 0xffff);
    assert_eq!(rgb565([0, 0, 0, 255]), 0);
}

#[cfg(target_os = "android")]
mod native {
    use crate::{BAD_SURFACE, BAD_WINDOW};
    use std::{
        ffi::{c_char, c_void},
        ptr,
        sync::OnceLock,
    };

    type Raw = *mut c_void;
    type Dequeue = unsafe extern "C" fn(Raw, *mut Raw, *mut i32) -> i32;
    type Queue = unsafe extern "C" fn(Raw, Raw, i32) -> i32;
    type Hardware = unsafe extern "C" fn(Raw) -> Raw;
    type Usage = unsafe extern "C" fn(Raw, u64) -> i32;
    type Query = unsafe extern "C" fn(Raw, i32, *mut i32) -> i32;
    type Format = unsafe extern "C" fn(Raw, i32) -> i32;
    const WRITE_OFTEN: u64 = 0x30;
    const RGBA: u32 = 1;
    const RGB565: u32 = 4;

    #[repr(C)]
    #[derive(Default)]
    struct Descriptor {
        width: u32,
        height: u32,
        layers: u32,
        format: u32,
        usage: u64,
        stride: u32,
        reserved: u32,
        extra: u64,
    }
    #[link(name = "nativewindow")]
    unsafe extern "C" {
        fn ANativeWindow_acquire(window: Raw);
        fn ANativeWindow_release(window: Raw);
        fn ANativeWindow_getFormat(window: Raw) -> i32;
        fn ANativeWindow_getWidth(window: Raw) -> i32;
        fn ANativeWindow_getHeight(window: Raw) -> i32;
        fn AHardwareBuffer_describe(buffer: Raw, desc: *mut Descriptor);
        fn AHardwareBuffer_lock(
            buffer: Raw,
            usage: u64,
            fence: i32,
            rect: *const c_void,
            address: *mut Raw,
        ) -> i32;
        fn AHardwareBuffer_unlock(buffer: Raw, fence: *mut i32) -> i32;
    }
    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(name: *const c_char, flags: i32) -> Raw;
        fn dlsym(handle: Raw, name: *const c_char) -> Raw;
    }
    // The vendor queue functions are part of the platform ABI, not the
    // NDK stub. Resolve only that fixed set in the linked guest library.
    struct QueueApi {
        dequeue: Dequeue,
        queue: Queue,
        cancel: Queue,
        hardware: Hardware,
        usage: Usage,
        format: Format,
        query: Query,
    }
    impl QueueApi {
        fn load() -> Option<Self> {
            // SAFETY: the process-lifetime reference pins the library. These
            // function types follow the Android 16 vndk/window.h contract.
            let lib = unsafe { dlopen(c"libnativewindow.so".as_ptr(), 2) };
            if lib.is_null() {
                return None;
            }
            macro_rules! symbol {
                ($name:expr,$ty:ty) => {{
                    let raw = unsafe { dlsym(lib, $name.as_ptr()) };
                    if raw.is_null() {
                        return None;
                    }
                    unsafe { std::mem::transmute::<Raw, $ty>(raw) }
                }};
            }
            Some(Self {
                dequeue: symbol!(c"ANativeWindow_dequeueBuffer", Dequeue),
                queue: symbol!(c"ANativeWindow_queueBuffer", Queue),
                cancel: symbol!(c"ANativeWindow_cancelBuffer", Queue),
                hardware: symbol!(c"ANativeWindowBuffer_getHardwareBuffer", Hardware),
                usage: symbol!(c"ANativeWindow_setUsage", Usage),
                format: symbol!(c"ANativeWindow_setBuffersFormat", Format),
                query: symbol!(c"ANativeWindow_query", Query),
            })
        }
    }

    pub struct Window {
        raw: Raw,
        api: &'static QueueApi,
    }
    // The native window is reference counted and all calls are serialized.
    unsafe impl Send for Window {}
    impl Drop for Window {
        fn drop(&mut self) {
            unsafe { ANativeWindow_release(self.raw) }
        }
    }
    impl Window {
        pub unsafe fn open(raw: Raw) -> Result<(Self, i32, i32), i32> {
            static API: OnceLock<Option<QueueApi>> = OnceLock::new();
            let api = API.get_or_init(QueueApi::load).as_ref().ok_or(BAD_WINDOW)?;
            if raw.is_null() {
                return Err(BAD_WINDOW);
            }
            // SAFETY: eglCreateWindowSurface supplies a live ANativeWindow.
            unsafe {
                ANativeWindow_acquire(raw);
                let window = Self { raw, api };
                // EGL sets the producer format to the config's native visual.
                // Clear that override to query the consumer. An ImageReader for
                // an ordinary SurfaceView can still be expecting RGB565.
                if (api.usage)(raw, WRITE_OFTEN) != 0 || (api.format)(raw, 0) != 0 {
                    return Err(BAD_WINDOW);
                }
                if ANativeWindow_getFormat(raw) != RGB565 as i32
                    && (api.format)(raw, RGBA as i32) != 0
                {
                    return Err(BAD_WINDOW);
                }
                let (w, h) = window.dimensions();
                if w <= 0 || h <= 0 {
                    return Err(BAD_WINDOW);
                }
                Ok((window, w, h))
            }
        }

        // ANativeWindow_getWidth returns the queue default. A client
        // override from setBuffersGeometry is exposed by the VNDK queries.
        pub fn dimensions(&self) -> (i32, i32) {
            const DEFAULT_WIDTH: i32 = 6;
            const DEFAULT_HEIGHT: i32 = 7;
            let (mut w, mut h) = (0, 0);
            // SAFETY: self owns a native window reference throughout.
            unsafe {
                if (self.api.query)(self.raw, DEFAULT_WIDTH, &mut w) == 0
                    && (self.api.query)(self.raw, DEFAULT_HEIGHT, &mut h) == 0
                    && w > 0
                    && h > 0
                {
                    (w, h)
                } else {
                    (
                        ANativeWindow_getWidth(self.raw),
                        ANativeWindow_getHeight(self.raw),
                    )
                }
            }
        }

        pub fn present(&self, width: i32, height: i32, pixels: &[[u8; 4]]) -> Result<(), i32> {
            let mut buffer = ptr::null_mut();
            let mut fence = -1;
            // SAFETY: each successful dequeue is paired with queue or cancel.
            // This software allocator has no asynchronous producer fences.
            unsafe {
                if (self.api.dequeue)(self.raw, &mut buffer, &mut fence) != 0 || buffer.is_null() {
                    return Err(BAD_SURFACE);
                }
                if fence >= 0 {
                    (self.api.cancel)(self.raw, buffer, fence);
                    return Err(BAD_SURFACE);
                }
                let hardware = (self.api.hardware)(buffer);
                if hardware.is_null() || !Self::copy(hardware, width, height, pixels) {
                    (self.api.cancel)(self.raw, buffer, -1);
                    return Err(BAD_SURFACE);
                }
                if (self.api.queue)(self.raw, buffer, -1) != 0 {
                    return Err(BAD_SURFACE);
                }
            }
            Ok(())
        }
        unsafe fn copy(buffer: Raw, w: i32, h: i32, pixels: &[[u8; 4]]) -> bool {
            let mut desc = Descriptor::default();
            let mut dst = ptr::null_mut();
            unsafe {
                AHardwareBuffer_describe(buffer, &mut desc);
            }
            if !matches!(desc.format, RGBA | RGB565)
                || desc.layers != 1
                || desc.width != w as u32
                || desc.height != h as u32
                || desc.stride < desc.width
                || desc.stride > 4096
                || w <= 0
                || h <= 0
                || pixels.len() != w as usize * h as usize
            {
                return false;
            }
            // SAFETY: the mapped single-layer buffer contains stride
            // pixels per row. EGL's lower-left origin reverses the row order.
            unsafe {
                if AHardwareBuffer_lock(buffer, WRITE_OFTEN, -1, ptr::null(), &mut dst) != 0 {
                    return false;
                }
                if !dst.is_null() {
                    for (y, row) in pixels.rchunks_exact(w as usize).enumerate() {
                        let offset = y * desc.stride as usize;
                        if desc.format == RGB565 {
                            let line = dst.cast::<u16>().add(offset);
                            for (x, &pixel) in row.iter().enumerate() {
                                line.add(x).write_unaligned(super::rgb565(pixel));
                            }
                        } else {
                            ptr::copy_nonoverlapping(
                                row.as_ptr(),
                                dst.cast::<[u8; 4]>().add(offset),
                                row.len(),
                            );
                        }
                    }
                }
                AHardwareBuffer_unlock(buffer, ptr::null_mut()) == 0 && !dst.is_null()
            }
        }
    }
}

#[cfg(target_os = "android")]
pub use native::Window;
#[cfg(not(target_os = "android"))]
pub struct Window;
#[cfg(not(target_os = "android"))]
impl Window {
    pub unsafe fn open(_raw: *mut std::ffi::c_void) -> Result<(Self, i32, i32), i32> {
        Err(crate::BAD_WINDOW)
    }
    pub fn dimensions(&self) -> (i32, i32) {
        (0, 0)
    }
    pub fn present(&self, _w: i32, _h: i32, _pixels: &[[u8; 4]]) -> Result<(), i32> {
        Err(crate::BAD_SURFACE)
    }
}
