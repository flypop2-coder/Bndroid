//! Synchronous GLES 2 software rendering for Android window and pbuffer surfaces.
#![allow(non_snake_case)]
mod depth;
mod execution;
mod objects;
mod program;
mod raster;
mod shader;
mod texture;
mod vertex;
use super::{MAX_DIM, Surface, lock};
use depth::*;
use objects::*;
use program::*;
use raster::*;
use std::{ffi::c_void, ptr, thread};
use texture::*;
use vertex::*;

const INVALID_ENUM: u32 = 0x500;
const INVALID_VALUE: u32 = 0x501;
const INVALID_OPERATION: u32 = 0x502;
const RGBA: u32 = 0x1908;
const UNSIGNED_BYTE: u32 = 0x1401;
const SCISSOR_TEST: u32 = 0x0c11;
const DITHER: u32 = 0x0bd0;
const COLOR_BUFFER_BIT: u32 = 0x4000;
const GL_FRAMEBUFFER: u32 = 0x8d40;

pub struct State {
    error: u32,
    pool: Shared,
    bind: Bindings,
    clear: [f32; 4],
    opaque: bool,
    depth: Depth,
    mask: [bool; 4],
    scissor: [i32; 4],
    viewport: [i32; 4],
    dither: bool,
    scissor_enabled: bool,
    initialized: bool,
    pack: usize,
    unpack: usize,
}
impl Default for State {
    fn default() -> Self {
        Self {
            error: 0,
            pool: Shared::default(),
            bind: Bindings::default(),
            clear: [0.; 4],
            opaque: false,
            depth: Depth::default(),
            mask: [true; 4],
            scissor: [0; 4],
            viewport: [0; 4],
            dither: true,
            scissor_enabled: false,
            initialized: false,
            pack: 4,
            unpack: 4,
        }
    }
}
impl Drop for State {
    fn drop(&mut self) {
        if self.bind.program != 0 {
            self.pool
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .release_program(self.bind.program);
        }
    }
}
impl State {
    pub fn new(opaque: bool) -> Self {
        let mut gl = Self::default();
        gl.opaque = opaque;
        gl
    }
    pub fn share(&mut self, other: &Self) {
        self.pool = other.pool.clone();
    }
    pub fn initialize(&mut self, w: i32, h: i32) {
        if !self.initialized {
            self.scissor = [0, 0, w, h];
            self.viewport = self.scissor;
            self.initialized = true;
        }
    }
    fn error(&mut self, code: u32) {
        if self.error == 0 {
            self.error = code;
        }
    }
    fn enable(&mut self, cap: u32, value: bool) {
        match cap {
            SCISSOR_TEST => self.scissor_enabled = value,
            DITHER => self.dither = value,
            0xbe2 => self.bind.blend = value,
            0xb44 => self.bind.cull = value,
            0xb71 => self.bind.depth = value,
            0xb90 => self.bind.stencil = value,
            _ => self.error(INVALID_ENUM),
        }
    }
    fn enabled(&mut self, cap: u32) -> bool {
        match cap {
            SCISSOR_TEST => self.scissor_enabled,
            DITHER => self.dither,
            0xbe2 => self.bind.blend,
            0xb44 => self.bind.cull,
            0xb71 => self.bind.depth,
            0xb90 => self.bind.stencil,
            _ => {
                self.error(INVALID_ENUM);
                false
            }
        }
    }
    fn box_state(&mut self, viewport: bool, x: i32, y: i32, w: i32, h: i32) {
        if w < 0 || h < 0 {
            return self.error(INVALID_VALUE);
        }
        if viewport {
            self.viewport = [x, y, w.min(MAX_DIM), h.min(MAX_DIM)];
        } else {
            self.scissor = [x, y, w, h];
        }
    }
    fn clear(&mut self, surface: &mut Surface, flags: u32) {
        if flags & !(COLOR_BUFFER_BIT | 0x100 | 0x400) != 0 {
            return self.error(INVALID_VALUE);
        }
        if surface.width == 0 {
            return;
        }
        let [x, y, w, h] = if self.scissor_enabled {
            self.scissor
        } else {
            [0, 0, surface.width, surface.height]
        };
        let left = x.clamp(0, surface.width) as usize;
        let right = x.saturating_add(w).clamp(0, surface.width) as usize;
        let top = y.saturating_add(h).clamp(0, surface.height) as usize;
        let bottom = y.clamp(0, surface.height) as usize;
        let pitch = surface.width as usize;
        if flags & 0x100 != 0 && self.depth.mask {
            let z = Depth::fixed(self.depth.clear);
            for row in surface.depth[bottom * pitch..top * pitch].chunks_exact_mut(pitch) {
                row[left..right].fill(z);
            }
        }
        if flags & COLOR_BUFFER_BIT == 0 {
            return;
        }
        let mut rgba = self.clear.map(|f| (f * 255.).round() as u8);
        if self.opaque {
            rgba[3] = 255;
        }
        for row in surface.pixels[bottom * pitch..top * pitch].chunks_exact_mut(pitch) {
            let selected = &mut row[left..right];
            if self.mask == [true; 4] {
                selected.fill(rgba);
            } else {
                for pixel in selected {
                    for i in 0..4 {
                        if self.mask[i] {
                            pixel[i] = rgba[i];
                        }
                    }
                }
            }
        }
    }
    fn normalized(&self, name: u32) -> Option<([f32; 4], usize)> {
        Some(match name {
            0x0c22 => (self.clear, 4),
            0x0b70 => ([self.depth.range[0], self.depth.range[1], 0., 0.], 2),
            0x0b73 => ([self.depth.clear, 0., 0., 0.], 1),
            _ => return None,
        })
    }
    fn integer(&mut self, name: u32) -> Option<([i32; 4], usize)> {
        if let Some((v, n)) = self.normalized(name) {
            return Some((v.map(|x| (x * i32::MAX as f32).round() as i32), n));
        }
        let value = match name {
            0x0ba2 => return Some((self.viewport, 4)),
            0x0c10 => return Some((self.scissor, 4)),
            0x0c23 => return Some((self.mask.map(i32::from), 4)),
            0x0d3a => return Some(([MAX_DIM, MAX_DIM, 0, 0], 2)),
            SCISSOR_TEST | DITHER | 0xbe2 | 0xb44 | 0xb71 | 0xb90 => self.enabled(name).into(),
            0x8b8d => self.bind.program as i32,
            0x8894 => self.bind.buffers[0] as i32,
            0x8895 => self.bind.buffers[1] as i32,
            0x8069 => self.bind.textures[self.bind.active] as i32,
            0x84e0 => TEXTURE0 as i32 + self.bind.active as i32,
            0x0cf2 => self.bind.unpack_row as i32,
            0x0cf3 => self.bind.skip_rows as i32,
            0x0cf4 => self.bind.skip_pixels as i32,
            0x8869 => MAX_ATTRS as i32,
            0x8b4d | 0x8872 => UNITS as i32,
            0x0d33 | 0x84e8 => MAX_DIM,
            0x8dfc => shader::MAX_VARYINGS as i32,
            0x8dfb | 0x8dfd => shader::MAX_UNIFORMS as i32,
            0x8dfa => 1,
            0x80c8 => self.bind.blend_factors[1] as i32,
            0x80c9 => self.bind.blend_factors[0] as i32,
            0x80ca => self.bind.blend_factors[3] as i32,
            0x80cb => self.bind.blend_factors[2] as i32,
            0x8b4c => 0,
            0x0d05 => self.pack as i32,
            0x0cf5 => self.unpack as i32,
            0x0b72 => self.depth.mask.into(),
            0x0b74 => self.depth.func as i32,
            0x0d55 if self.opaque => 0,
            0x0d52..=0x0d55 => 8,
            0x0d56 => 16,
            0x0d57 | 0x80a8 | 0x80a9 | 0x8ca6 | 0x8ca7 | 0x8df9 | 0x86a2 => 0,
            0x8b9a => UNSIGNED_BYTE as i32,
            0x8b9b => RGBA as i32,
            _ => {
                self.error(INVALID_ENUM);
                return None;
            }
        };
        Some(([value, 0, 0, 0], 1))
    }
}

fn current<R: Default>(read: bool, f: impl FnOnce(&mut State, &mut Surface) -> R) -> R {
    let mut d = lock();
    let Some((id, b)) = d.bound(thread::current().id()) else {
        return R::default();
    };
    let surface = if read { b.read } else { b.draw };
    if d.surfaces[&surface].presenting {
        return R::default();
    }
    let d = &mut *d;
    f(
        &mut d.contexts.get_mut(&id).unwrap().gl,
        d.surfaces.get_mut(&surface).unwrap(),
    )
}
fn state<R: Default>(f: impl FnOnce(&mut State) -> R) -> R {
    current(false, |s, _| f(s))
}

#[unsafe(no_mangle)]
extern "C" fn glGetError() -> u32 {
    state(|s| std::mem::take(&mut s.error))
}
#[unsafe(no_mangle)]
extern "C" fn glGetString(name: u32) -> *const u8 {
    state(|s| match name {
        0x1f00 => c"Bndroid".as_ptr().cast(),
        0x1f01 => c"Bndroid CPU framebuffer".as_ptr().cast(),
        0x1f02 => c"OpenGL ES 2.0 Bndroid software subset".as_ptr().cast(),
        0x1f03 => c"GL_EXT_unpack_subimage GL_OES_element_index_uint"
            .as_ptr()
            .cast(),
        0x8b8c => c"OpenGL ES GLSL ES 1.00 Bndroid subset".as_ptr().cast(),
        _ => {
            s.error(INVALID_ENUM);
            ptr::null()
        }
    })
}
#[unsafe(no_mangle)]
extern "C" fn glClearColor(r: f32, g: f32, b: f32, a: f32) {
    state(|s| s.clear = [r, g, b, a].map(|f| f.clamp(0., 1.)));
}
#[unsafe(no_mangle)]
extern "C" fn glColorMask(r: u8, g: u8, b: u8, a: u8) {
    state(|s| s.mask = [r, g, b, a].map(|n| n != 0));
}
#[unsafe(no_mangle)]
extern "C" fn glViewport(x: i32, y: i32, w: i32, h: i32) {
    let mut display = lock();
    let Some((id, binding)) = display.bound(thread::current().id()) else {
        return;
    };
    let resized = display.sync_window(binding.draw);
    let state = &mut display.contexts.get_mut(&id).unwrap().gl;
    match resized {
        Ok(()) => state.box_state(true, x, y, w, h),
        Err(super::BAD_ALLOC) => state.error(OUT_OF_MEMORY),
        Err(_) => state.error(INVALID_OPERATION),
    }
}
#[unsafe(no_mangle)]
extern "C" fn glScissor(x: i32, y: i32, w: i32, h: i32) {
    state(|s| s.box_state(false, x, y, w, h));
}
#[unsafe(no_mangle)]
extern "C" fn glEnable(cap: u32) {
    state(|s| s.enable(cap, true));
}
#[unsafe(no_mangle)]
extern "C" fn glDisable(cap: u32) {
    state(|s| s.enable(cap, false));
}
#[unsafe(no_mangle)]
extern "C" fn glIsEnabled(cap: u32) -> u8 {
    state(|s| s.enabled(cap) as u8)
}
#[unsafe(no_mangle)]
extern "C" fn glClear(flags: u32) {
    current(false, |s, surface| s.clear(surface, flags));
}
#[unsafe(no_mangle)]
extern "C" fn glPixelStorei(key: u32, value: i32) {
    state(|s| {
        if matches!(key, 0xcf2..=0xcf4) {
            if !(0..=1 << 20).contains(&value) {
                return s.error(INVALID_VALUE);
            }
            match key {
                0xcf2 => s.bind.unpack_row = value as usize,
                0xcf3 => s.bind.skip_rows = value as usize,
                _ => s.bind.skip_pixels = value as usize,
            }
            return;
        }
        if !matches!(value, 1 | 2 | 4 | 8) {
            return s.error(INVALID_VALUE);
        }
        match key {
            0x0d05 => s.pack = value as usize,
            0x0cf5 => s.unpack = value as usize,
            _ => s.error(INVALID_ENUM),
        }
    });
}
#[unsafe(no_mangle)]
unsafe extern "C" fn glGetIntegerv(key: u32, out: *mut i32) {
    state(|s| {
        if out.is_null() {
            return s.error(INVALID_VALUE);
        }
        if let Some((data, n)) = s.integer(key) {
            unsafe {
                ptr::copy_nonoverlapping(data.as_ptr(), out, n);
            }
        }
    });
}
#[unsafe(no_mangle)]
unsafe extern "C" fn glGetFloatv(key: u32, out: *mut f32) {
    state(|s| {
        if out.is_null() {
            return s.error(INVALID_VALUE);
        }
        let (values, n) = if let Some(pair) = s.normalized(key) {
            pair
        } else if let Some((v, n)) = s.integer(key) {
            (v.map(|i| i as f32), n)
        } else {
            return;
        };
        unsafe {
            ptr::copy_nonoverlapping(values.as_ptr(), out, n);
        }
    });
}
#[unsafe(no_mangle)]
unsafe extern "C" fn glGetBooleanv(key: u32, out: *mut u8) {
    state(|s| {
        if out.is_null() {
            return s.error(INVALID_VALUE);
        }
        if let Some((data, n)) = s.integer(key) {
            let values = data.map(|v| u8::from(v != 0));
            unsafe {
                ptr::copy_nonoverlapping(values.as_ptr(), out, n);
            }
        }
    });
}
#[unsafe(no_mangle)]
unsafe extern "C" fn glReadPixels(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    format: u32,
    kind: u32,
    out: *mut u8,
) {
    current(true, |s, surface| {
        if format != RGBA || kind != UNSIGNED_BYTE {
            return s.error(INVALID_ENUM);
        }
        if width < 0 || height < 0 || width > MAX_DIM || height > MAX_DIM {
            return s.error(INVALID_VALUE);
        }
        if width == 0 || height == 0 {
            return;
        }
        if out.is_null() {
            return s.error(INVALID_VALUE);
        }
        let stride = (width as usize * 4).next_multiple_of(s.pack);
        let left = x.clamp(0, surface.width);
        let right = x.saturating_add(width).clamp(0, surface.width);
        if right == left {
            return;
        }
        let bottom = y.clamp(0, surface.height);
        let top = y.saturating_add(height).clamp(0, surface.height);
        for row in bottom..top {
            let start = (row * surface.width + left) as usize;
            let dst = (row - y) as usize * stride + (left - x) as usize * 4;
            // SAFETY: GLES requires an output region of at least
            // (height-1)*stride+width*4 bytes. Only copy intersecting pixels.
            unsafe {
                ptr::copy_nonoverlapping(
                    surface.pixels[start..].as_ptr().cast(),
                    out.add(dst),
                    (right - left) as usize * 4,
                );
            }
        }
    });
}
#[unsafe(no_mangle)]
extern "C" fn glCheckFramebufferStatus(target: u32) -> u32 {
    state(|s| {
        if target == GL_FRAMEBUFFER {
            0x8cd5
        } else {
            s.error(INVALID_ENUM);
            0
        }
    })
}
#[unsafe(no_mangle)]
extern "C" fn glBindFramebuffer(target: u32, name: u32) {
    state(|s| {
        if target != GL_FRAMEBUFFER {
            s.error(INVALID_ENUM)
        } else if name != 0 {
            s.error(INVALID_OPERATION)
        }
    });
}
#[unsafe(no_mangle)]
extern "C" fn glFlush() {}
#[unsafe(no_mangle)]
extern "C" fn glFinish() {}

pub fn address(name: &[u8]) -> Option<*const c_void> {
    macro_rules! entries{
        ($($function:ident),+)=>{ $(if name==stringify!($function).as_bytes(){return Some($function as *const c_void);})+ };
    }
    entries!(
        glGetError,
        glGetString,
        glClearColor,
        glClearDepthf,
        glDepthFunc,
        glDepthMask,
        glDepthRangef,
        glColorMask,
        glViewport,
        glScissor,
        glEnable,
        glDisable,
        glIsEnabled,
        glClear,
        glPixelStorei,
        glGetIntegerv,
        glGetFloatv,
        glGetBooleanv,
        glReadPixels,
        glCheckFramebufferStatus,
        glBindFramebuffer,
        glActiveTexture,
        glAttachShader,
        glBindAttribLocation,
        glBindBuffer,
        glBindTexture,
        glBlendColor,
        glBlendFunc,
        glBlendFuncSeparate,
        glBufferData,
        glBufferSubData,
        glCompileShader,
        glCreateProgram,
        glCreateShader,
        glCullFace,
        glDeleteBuffers,
        glDeleteProgram,
        glDeleteShader,
        glDeleteTextures,
        glDetachShader,
        glDisableVertexAttribArray,
        glDrawArrays,
        glDrawElements,
        glEnableVertexAttribArray,
        glFrontFace,
        glGenBuffers,
        glGenTextures,
        glGetActiveAttrib,
        glGetActiveUniform,
        glGetAttribLocation,
        glGetBufferParameteriv,
        glGetProgramInfoLog,
        glGetProgramiv,
        glGetShaderInfoLog,
        glGetShaderPrecisionFormat,
        glGetShaderSource,
        glGetShaderiv,
        glGetTexParameterfv,
        glGetTexParameteriv,
        glGetUniformLocation,
        glIsBuffer,
        glIsProgram,
        glIsShader,
        glIsTexture,
        glLinkProgram,
        glShaderSource,
        glTexImage2D,
        glTexParameterf,
        glTexParameteri,
        glTexSubImage2D,
        glUniform1f,
        glUniform1fv,
        glUniform1i,
        glUniform1iv,
        glUniform2f,
        glUniform2fv,
        glUniform3f,
        glUniform3fv,
        glUniform4f,
        glUniform4fv,
        glUniformMatrix2fv,
        glUniformMatrix3fv,
        glUniformMatrix4fv,
        glUseProgram,
        glVertexAttrib1f,
        glVertexAttrib2f,
        glVertexAttrib3f,
        glVertexAttrib4f,
        glVertexAttribPointer,
        glFlush,
        glFinish
    );
    None
}
