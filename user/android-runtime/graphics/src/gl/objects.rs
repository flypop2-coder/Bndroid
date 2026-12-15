//! Share-group object storage. Context bindings, pixel store, blending
//! and vertex array state remain local to the owning EGL context.
use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

pub(super) const OUT_OF_MEMORY: u32 = 0x505;
pub(super) const MAX_NAMES: usize = 512;
pub(super) const MAX_BYTES: usize = 32 << 20;
pub(super) const MAX_ATTRS: usize = 8;
pub(super) const UNITS: usize = 8;
pub(super) const TEXTURE0: u32 = 0x84c0;
pub(super) const TEXTURE_2D: u32 = 0x0de1;
pub(super) const ARRAY_BUFFER: u32 = 0x8892;
pub(super) const ELEMENT_BUFFER: u32 = 0x8893;
pub(super) const FLOAT: u32 = 0x1406;
pub(super) type Color = [f32; 4];
pub(super) type Result<T = ()> = std::result::Result<T, u32>;
pub(super) type Shared = Arc<Mutex<Pool>>;

#[derive(Default)]
pub(super) struct Pool {
    next: u32,
    reserved_buffers: BTreeSet<u32>,
    reserved_textures: BTreeSet<u32>,
    pub buffers: BTreeMap<u32, Buffer>,
    pub textures: BTreeMap<u32, texture::Texture>,
    pub shaders: BTreeMap<u32, program::Shader>,
    pub programs: BTreeMap<u32, program::Program>,
}

impl Pool {
    pub fn available(&self) -> usize {
        let used = self.buffers.values().map(|b| b.data.len()).sum::<usize>()
            + self
                .textures
                .values()
                .map(texture::Texture::size)
                .sum::<usize>();
        MAX_BYTES.saturating_sub(used)
    }

    pub fn name(&mut self) -> Result<u32> {
        self.next = self.next.checked_add(1).ok_or(OUT_OF_MEMORY)?;
        Ok(self.next)
    }

    fn generate(&mut self, n: i32, out: *mut u32, texture: bool) -> Result {
        if n < 0 || (n > 0 && out.is_null()) {
            return Err(INVALID_VALUE);
        }
        let used = if texture {
            self.reserved_textures.len()
        } else {
            self.reserved_buffers.len()
        };
        if used + n as usize > MAX_NAMES {
            return Err(OUT_OF_MEMORY);
        }
        for i in 0..n {
            let id = self.name()?;
            if texture {
                self.reserved_textures.insert(id);
            } else {
                self.reserved_buffers.insert(id);
            }
            // SAFETY: GLES requires n writable names. Unaligned JNI views are valid.
            unsafe { out.add(i as usize).write_unaligned(id) };
        }
        Ok(())
    }

    pub fn bind_texture(&mut self, name: u32) -> Result {
        if !self.reserved_textures.contains(&name) && name != 0 {
            if self.reserved_textures.len() >= MAX_NAMES {
                return Err(OUT_OF_MEMORY);
            }
            self.next = self.next.max(name);
            self.reserved_textures.insert(name);
        }
        self.textures.entry(name).or_default();
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Attribute {
    pub enabled: bool,
    pub kind: u32,
    pub size: usize,
    pub stride: usize,
    pub normalized: bool,
    pub buffer: u32,
    pub pointer: usize,
}

pub(super) struct Bindings {
    pub buffers: [u32; 2],
    pub attributes: [Attribute; MAX_ATTRS],
    pub constants: [Color; MAX_ATTRS],
    pub textures: [u32; UNITS],
    pub active: usize,
    pub program: u32,
    pub blend: bool,
    pub blend_factors: [u32; 4],
    pub blend_color: Color,
    pub cull: bool,
    pub front_ccw: bool,
    pub cull_mode: u32,
    pub depth: bool,
    pub stencil: bool,
    pub unpack_row: usize,
    pub skip_rows: usize,
    pub skip_pixels: usize,
}

impl Default for Bindings {
    fn default() -> Self {
        Self {
            buffers: [0; 2],
            attributes: [Attribute::default(); MAX_ATTRS],
            constants: [[0., 0., 0., 1.]; MAX_ATTRS],
            textures: [0; UNITS],
            active: 0,
            program: 0,
            blend: false,
            blend_factors: [1, 0, 1, 0],
            blend_color: [0.; 4],
            cull: false,
            front_ccw: true,
            cull_mode: 0x405,
            depth: false,
            stencil: false,
            unpack_row: 0,
            skip_rows: 0,
            skip_pixels: 0,
        }
    }
}

pub(super) fn with<R: Default>(f: impl FnOnce(&mut State, &mut Pool) -> Result<R>) -> R {
    state(|s| {
        let shared = s.pool.clone();
        let mut pool = shared.lock().unwrap_or_else(|e| e.into_inner());
        f(s, &mut pool).unwrap_or_else(|code| {
            s.error(code);
            R::default()
        })
    })
}

pub(super) struct Buffer {
    pub data: Vec<u8>,
    usage: u32,
}
impl Default for Buffer {
    fn default() -> Self {
        Self {
            data: Vec::new(),
            usage: 0x88e4,
        }
    }
}
fn target(kind: u32) -> Result<usize> {
    match kind {
        ARRAY_BUFFER => Ok(0),
        ELEMENT_BUFFER => Ok(1),
        _ => Err(INVALID_ENUM),
    }
}
fn bound<'a>(s: &State, p: &'a mut Pool, kind: u32) -> Result<&'a mut Buffer> {
    p.buffers
        .get_mut(&s.bind.buffers[target(kind)?])
        .ok_or(INVALID_OPERATION)
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn glGenBuffers(n: i32, out: *mut u32) {
    with(|_, p| p.generate(n, out, false))
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGenTextures(n: i32, out: *mut u32) {
    with(|_, p| p.generate(n, out, true))
}

fn delete(n: i32, names: *const u32, texture: bool) {
    with(|s, p| {
        if n < 0 || (n > 0 && names.is_null()) {
            return Err(INVALID_VALUE);
        }
        for i in 0..n {
            let id = unsafe { names.add(i as usize).read_unaligned() };
            if id == 0 {
                continue;
            }
            if texture {
                p.reserved_textures.remove(&id);
                p.textures.remove(&id);
                for unit in &mut s.bind.textures {
                    if *unit == id {
                        *unit = 0;
                    }
                }
            } else {
                p.reserved_buffers.remove(&id);
                p.buffers.remove(&id);
                for buffer in &mut s.bind.buffers {
                    if *buffer == id {
                        *buffer = 0;
                    }
                }
                for attrib in &mut s.bind.attributes {
                    if attrib.buffer == id {
                        *attrib = Attribute::default();
                    }
                }
            }
        }
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glDeleteBuffers(n: i32, names: *const u32) {
    delete(n, names, false)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glDeleteTextures(n: i32, names: *const u32) {
    delete(n, names, true)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glIsBuffer(id: u32) -> u8 {
    with(|_, p| Ok(u8::from(p.buffers.contains_key(&id))))
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glIsTexture(id: u32) -> u8 {
    with(|_, p| Ok(u8::from(id != 0 && p.textures.contains_key(&id))))
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glBindBuffer(kind: u32, id: u32) {
    with(|s, p| {
        let i = target(kind)?;
        if id != 0 {
            if !p.reserved_buffers.contains(&id) {
                if p.reserved_buffers.len() >= MAX_NAMES {
                    return Err(OUT_OF_MEMORY);
                }
                p.next = p.next.max(id);
                p.reserved_buffers.insert(id);
            }
            p.buffers.entry(id).or_default();
        }
        s.bind.buffers[i] = id;
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glBufferData(kind: u32, n: isize, data: *const u8, usage: u32) {
    with(|s, p| {
        if n < 0 {
            return Err(INVALID_VALUE);
        }
        if !matches!(usage, 0x88e0 | 0x88e4 | 0x88e8) {
            return Err(INVALID_ENUM);
        }
        let room = p.available();
        let b = bound(s, p, kind)?;
        let n = n as usize;
        if n > room + b.data.len() {
            return Err(OUT_OF_MEMORY);
        }
        b.data
            .try_reserve_exact(n.saturating_sub(b.data.len()))
            .map_err(|_| OUT_OF_MEMORY)?;
        b.data.resize(n, 0);
        if n != 0 && !data.is_null() {
            unsafe { ptr::copy_nonoverlapping(data, b.data.as_mut_ptr(), n) };
        } else {
            b.data.fill(0);
        }
        b.usage = usage;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn glBufferSubData(kind: u32, start: isize, n: isize, data: *const u8) {
    with(|s, p| {
        let b = bound(s, p, kind)?;
        if n < 0 || start < 0 || (n > 0 && data.is_null()) {
            return Err(INVALID_VALUE);
        }
        let end = (start as usize)
            .checked_add(n as usize)
            .ok_or(INVALID_VALUE)?;
        if end > b.data.len() {
            return Err(INVALID_VALUE);
        }
        if n != 0 {
            unsafe {
                ptr::copy_nonoverlapping(data, b.data.as_mut_ptr().add(start as usize), n as usize)
            };
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetBufferParameteriv(kind: u32, name: u32, out: *mut i32) {
    with(|s, p| {
        let b = bound(s, p, kind)?;
        if out.is_null() {
            return Err(INVALID_VALUE);
        }
        let value = match name {
            0x8764 => b.data.len() as i32,
            0x8765 => b.usage as i32,
            _ => return Err(INVALID_ENUM),
        };
        unsafe { out.write_unaligned(value) };
        Ok(())
    })
}
