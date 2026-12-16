//! EGL 1.4 entry points used by Android's loader. Handles are opaque
//! integer names. Validate them on every call and never dereference them.
#![allow(non_snake_case)]
use super::*;
use std::{
    ffi::{CStr, c_char, c_void},
    ptr, thread,
};

#[unsafe(no_mangle)]
extern "C" fn eglGetError() -> i32 {
    LAST_ERROR.replace(SUCCESS)
}

#[unsafe(no_mangle)]
extern "C" fn eglGetDisplay(native: usize) -> usize {
    if native == 0 {
        DISPLAY
    } else {
        fail(BAD_PARAMETER)
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn eglGetProcAddress(name: *const c_char) -> *const c_void {
    if name.is_null() {
        return ptr::null();
    }
    // SAFETY: the loader passes a NUL-terminated entry point name.
    let name = unsafe { CStr::from_ptr(name) };
    gl::address(name.to_bytes()).unwrap_or(ptr::null())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn eglInitialize(dpy: usize, major: *mut i32, minor: *mut i32) -> u32 {
    if dpy != DISPLAY {
        return fail(BAD_DISPLAY);
    }
    lock().initialized = true;
    // SAFETY: EGL permits either output slot to be null.
    unsafe {
        if !major.is_null() {
            major.write(1);
        }
        if !minor.is_null() {
            minor.write(4);
        }
    }
    1
}

#[unsafe(no_mangle)]
extern "C" fn eglTerminate(dpy: usize) -> u32 {
    if dpy != DISPLAY {
        return fail(BAD_DISPLAY);
    }
    let mut d = lock();
    d.initialized = false;
    for c in d.contexts.values_mut() {
        c.retired = true;
    }
    for s in d.surfaces.values_mut() {
        s.retired = true;
    }
    d.collect();
    1
}

#[unsafe(no_mangle)]
extern "C" fn eglQueryString(dpy: usize, name: i32) -> *const c_char {
    run(|| {
        if dpy == 0 && name == 0x3055 {
            return Ok(c"".as_ptr());
        }
        drop(display(dpy)?);
        Ok(match name {
            0x3053 => c"Bndroid",
            0x3054 => c"1.4 Bndroid software",
            0x3055 => c"",
            0x308d => c"OpenGL_ES",
            _ => return Err(BAD_PARAMETER),
        }
        .as_ptr())
    })
}

fn configs(
    dpy: usize,
    output: *mut usize,
    size: i32,
    count: *mut i32,
    attrs: Option<*const i32>,
) -> Result<u32, i32> {
    drop(display(dpy)?);
    if count.is_null() || size < 0 {
        return Err(BAD_PARAMETER);
    }
    let mut written = 0;
    for config in CONFIGS {
        if let Some(list) = attrs
            && !unsafe { config::choose(config, list)? }
        {
            continue;
        }
        if !output.is_null() {
            if written >= size {
                break;
            }
            // SAFETY: caller supplies room for size EGLConfig handles.
            unsafe {
                output.add(written as usize).write(config);
            }
        }
        written += 1;
    }
    unsafe {
        count.write(written);
    }
    Ok(1)
}

#[unsafe(no_mangle)]
extern "C" fn eglGetConfigs(dpy: usize, output: *mut usize, size: i32, count: *mut i32) -> u32 {
    run(|| configs(dpy, output, size, count, None))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn eglChooseConfig(
    dpy: usize,
    attrs: *const i32,
    output: *mut usize,
    size: i32,
    count: *mut i32,
) -> u32 {
    run(|| configs(dpy, output, size, count, Some(attrs)))
}

fn write(output: *mut i32, value: i32) -> Result<u32, i32> {
    if output.is_null() {
        return Err(BAD_PARAMETER);
    }
    // SAFETY: all query entry points require one writable EGLint.
    unsafe {
        output.write(value);
    }
    Ok(1)
}

fn configured(dpy: usize, config: usize) -> Result<MutexGuard<'static, Display>, i32> {
    let d = display(dpy)?;
    if !CONFIGS.contains(&config) {
        return Err(BAD_CONFIG);
    }
    Ok(d)
}

#[unsafe(no_mangle)]
extern "C" fn eglGetConfigAttrib(dpy: usize, config: usize, name: i32, out: *mut i32) -> u32 {
    run(|| {
        drop(configured(dpy, config)?);
        write(out, config::attribute(config, name).ok_or(BAD_ATTRIBUTE)?)
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn eglCreateContext(
    dpy: usize,
    config: usize,
    share: usize,
    attrs: *const i32,
) -> usize {
    run(|| {
        let mut d = configured(dpy, config)?;
        let mut version = 1;
        unsafe {
            config::pairs(attrs, |key, value| match key {
                0x3098 => {
                    version = value;
                    Ok(())
                }
                _ => Err(BAD_ATTRIBUTE),
            })?;
        }
        if version != 2 {
            return Err(BAD_MATCH);
        }
        if share != 0 && d.contexts.get(&share).is_none_or(|c| c.retired) {
            return Err(BAD_CONTEXT);
        }
        if d.contexts.len() >= MAX_OBJECTS {
            return Err(BAD_ALLOC);
        }
        let mut gl = gl::State::new(config == RGB);
        if share != 0 {
            gl.share(&d.contexts[&share].gl);
        }
        let id = d.allocate()?;
        d.contexts.insert(
            id,
            Context {
                config,
                version,
                gl,
                binding: None,
                retired: false,
            },
        );
        Ok(id)
    })
}

#[unsafe(no_mangle)]
extern "C" fn eglDestroyContext(dpy: usize, id: usize) -> u32 {
    run(|| {
        let mut d = display(dpy)?;
        d.contexts
            .get_mut(&id)
            .filter(|c| !c.retired)
            .ok_or(BAD_CONTEXT)?
            .retired = true;
        d.collect();
        Ok(1)
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn eglCreatePbufferSurface(
    dpy: usize,
    config: usize,
    attrs: *const i32,
) -> usize {
    run(|| {
        let mut d = configured(dpy, config)?;
        let (mut width, mut height, mut largest) = (0, 0, false);
        unsafe {
            config::pairs(attrs, |key, value| {
                match key {
                    0x3057 => width = value,
                    0x3056 => height = value,
                    0x3058 => largest = value != 0,
                    0x3080 | 0x3081 if value == 0x305c => (),
                    0x3082 if value == 0 => (),
                    _ => return Err(BAD_ATTRIBUTE),
                }
                Ok(())
            })?;
        }
        if largest && width > 0 {
            width = width.min(MAX_DIM);
            height = height.min(MAX_DIM).min(MAX_PIXELS as i32 / width);
        }
        d.create_surface(config, width, height, None)
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn eglCreateWindowSurface(
    dpy: usize,
    config: usize,
    raw: *mut c_void,
    attrs: *const i32,
) -> usize {
    run(|| {
        drop(configured(dpy, config)?);
        unsafe {
            config::pairs(attrs, |key, value| match (key, value) {
                (0x3086, 0x3084) => Ok(()),
                _ => Err(BAD_ATTRIBUTE),
            })?;
        }
        let (window, w, h) = unsafe { Window::open(raw)? };
        display(dpy)?.create_surface(config, w, h, Some(window))
    })
}

#[unsafe(no_mangle)]
extern "C" fn eglCreatePixmapSurface(_: usize, _: usize, _: usize, _: *const i32) -> usize {
    fail(BAD_MATCH)
}

#[unsafe(no_mangle)]
extern "C" fn eglDestroySurface(dpy: usize, id: usize) -> u32 {
    run(|| {
        let mut d = display(dpy)?;
        d.surfaces
            .get_mut(&id)
            .filter(|s| !s.retired)
            .ok_or(BAD_SURFACE)?
            .retired = true;
        d.collect();
        Ok(1)
    })
}
#[unsafe(no_mangle)]
extern "C" fn eglQuerySurface(dpy: usize, id: usize, name: i32, out: *mut i32) -> u32 {
    run(|| {
        let mut d = display(dpy)?;
        if matches!(name, 0x3056 | 0x3057) {
            d.sync_window(id)?;
        }
        let s = d.surfaces.get(&id).ok_or(BAD_SURFACE)?;
        write(
            out,
            match name {
                0x3028 => config::id(s.config),
                0x3056 => s.height,
                0x3057 => s.width,
                0x3058 | 0x3082 | 0x3083 => 0,
                0x3080 | 0x3081 => 0x305c,
                0x3086 => 0x3084,
                0x3090..=0x3092 => -1,
                0x3093 => 0x3095,
                _ => return Err(BAD_ATTRIBUTE),
            },
        )
    })
}

#[unsafe(no_mangle)]
extern "C" fn eglQueryContext(dpy: usize, id: usize, name: i32, out: *mut i32) -> u32 {
    run(|| {
        let d = display(dpy)?;
        let ctx = d.contexts.get(&id).ok_or(BAD_CONTEXT)?;
        write(
            out,
            match name {
                0x3028 => config::id(ctx.config),
                0x3097 => ES_API as i32,
                0x3098 => ctx.version,
                0x3086 => {
                    if ctx.binding.is_some() {
                        0x3084
                    } else {
                        NONE
                    }
                }
                _ => return Err(BAD_ATTRIBUTE),
            },
        )
    })
}
#[unsafe(no_mangle)]
extern "C" fn eglMakeCurrent(dpy: usize, draw: usize, read: usize, id: usize) -> u32 {
    run(|| {
        if dpy != DISPLAY {
            return Err(BAD_DISPLAY);
        }
        let mut d = lock();
        if !d.initialized && (id != 0 || draw != 0 || read != 0) {
            return Err(NOT_INITIALIZED);
        }
        d.make_current(id, draw, read)
    })
}
#[unsafe(no_mangle)]
extern "C" fn eglGetCurrentContext() -> usize {
    lock().bound(thread::current().id()).map_or(0, |b| b.0)
}
#[unsafe(no_mangle)]
extern "C" fn eglGetCurrentDisplay() -> usize {
    if eglGetCurrentContext() != 0 {
        DISPLAY
    } else {
        0
    }
}
#[unsafe(no_mangle)]
extern "C" fn eglGetCurrentSurface(which: i32) -> usize {
    match which {
        0x3059 => lock()
            .bound(thread::current().id())
            .map_or(0, |(_, b)| b.draw),
        0x305a => lock()
            .bound(thread::current().id())
            .map_or(0, |(_, b)| b.read),
        _ => fail(BAD_PARAMETER),
    }
}

#[unsafe(no_mangle)]
extern "C" fn eglSwapBuffers(dpy: usize, id: usize) -> u32 {
    run(|| {
        let mut d = display(dpy)?;
        if d.bound(thread::current().id())
            .is_none_or(|(_, b)| b.draw != id)
        {
            return Err(BAD_SURFACE);
        }
        let s = d.surfaces.get_mut(&id).ok_or(BAD_SURFACE)?;
        if s.presenting {
            return Err(BAD_ACCESS);
        }
        let Some(window) = s.window.take() else {
            return Ok(1);
        };
        s.presenting = true;
        let pixels = std::mem::take(&mut s.pixels);
        let (w, h) = (s.width, s.height);
        let target = s.posted.filter(|_| s.interval > 0);
        drop(d);

        // A producer may block on the consumer or call back into EGL. Keep
        // other contexts independent and do not hold the driver lock here.
        if let Some(last) = target {
            let period = std::time::Duration::from_nanos(16_666_667);
            if let Some(delay) = period.checked_sub(last.elapsed()) {
                thread::sleep(delay);
            }
        }
        let result = window.present(w, h, &pixels);
        let mut d = lock();
        let s = d.surfaces.get_mut(&id).ok_or(BAD_SURFACE)?;
        s.presenting = false;
        s.pixels = pixels;
        s.window = Some(window);
        if result.is_ok() {
            s.posted = Some(std::time::Instant::now());
        }
        d.sync_window(id)?;
        // A resize racing swap invalidates the old frame. The buffer
        // was cancelled without exposing stale rows to the reader.
        let current = &d.surfaces[&id];
        if (w, h) != (current.width, current.height) {
            return Ok(1);
        }
        result.map(|_| 1)
    })
}
#[unsafe(no_mangle)]
extern "C" fn eglSwapInterval(dpy: usize, interval: i32) -> u32 {
    run(|| {
        let mut d = display(dpy)?;
        let (_, binding) = d.bound(thread::current().id()).ok_or(BAD_CONTEXT)?;
        let s = d.surfaces.get_mut(&binding.draw).ok_or(BAD_SURFACE)?;
        s.interval = interval.clamp(0, 1);
        Ok(1)
    })
}
#[unsafe(no_mangle)]
extern "C" fn eglBindAPI(api: u32) -> u32 {
    if api == ES_API {
        1
    } else {
        fail(BAD_PARAMETER)
    }
}
#[unsafe(no_mangle)]
extern "C" fn eglQueryAPI() -> u32 {
    ES_API
}
#[unsafe(no_mangle)]
extern "C" fn eglReleaseThread() -> u32 {
    lock().release(thread::current().id());
    LAST_ERROR.set(SUCCESS);
    1
}
#[unsafe(no_mangle)]
extern "C" fn eglWaitClient() -> u32 {
    1
}
#[unsafe(no_mangle)]
extern "C" fn eglWaitGL() -> u32 {
    eglWaitClient()
}
#[unsafe(no_mangle)]
extern "C" fn eglWaitNative(engine: i32) -> u32 {
    if engine == 0x305b {
        1
    } else {
        fail(BAD_PARAMETER)
    }
}
#[unsafe(no_mangle)]
extern "C" fn eglSurfaceAttrib(dpy: usize, id: usize, name: i32, value: i32) -> u32 {
    run(|| {
        if !display(dpy)?.surfaces.contains_key(&id) {
            return Err(BAD_SURFACE);
        }
        match (name, value) {
            (0x3093, 0x3095) | (0x3083, 0) => Ok(1),
            (0x3093, 0x3094) => Err(BAD_MATCH),
            _ => Err(BAD_ATTRIBUTE),
        }
    })
}
#[unsafe(no_mangle)]
extern "C" fn eglBindTexImage(_: usize, _: usize, _: i32) -> u32 {
    fail(BAD_MATCH)
}
#[unsafe(no_mangle)]
extern "C" fn eglReleaseTexImage(_: usize, _: usize, _: i32) -> u32 {
    fail(BAD_MATCH)
}
#[unsafe(no_mangle)]
extern "C" fn eglCopyBuffers(_: usize, _: usize, _: usize) -> u32 {
    fail(BAD_MATCH)
}
#[unsafe(no_mangle)]
extern "C" fn eglCreatePbufferFromClientBuffer(
    _: usize,
    _: u32,
    _: usize,
    _: usize,
    _: *const i32,
) -> usize {
    fail(BAD_PARAMETER)
}
