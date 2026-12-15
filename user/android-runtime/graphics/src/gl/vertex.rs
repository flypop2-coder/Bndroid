//! Decode checked object-relative offsets or GLES client arrays.
//! Validation completes before any pixels of the draw call are changed.
use super::{objects::*, *};

pub(super) fn bytes(kind: u32) -> Result<usize> {
    match kind {
        0x1400 | UNSIGNED_BYTE => Ok(1),
        0x1402 | 0x1403 => Ok(2),
        FLOAT | 0x140c => Ok(4),
        _ => Err(INVALID_ENUM),
    }
}
fn fetch(p: &Pool, buffer: u32, ptr: usize, offset: usize, n: usize) -> Result<*const u8> {
    let start = ptr.checked_add(offset).ok_or(INVALID_OPERATION)?;
    let end = start.checked_add(n).ok_or(INVALID_OPERATION)?;
    if buffer == 0 {
        // GLES 2 client arrays are caller-owned until the draw completes.
        if ptr == 0 {
            return Err(INVALID_OPERATION);
        }
        Ok(start as *const u8)
    } else {
        p.buffers
            .get(&buffer)
            .and_then(|b| b.data.get(start..end))
            .map(|bytes| bytes.as_ptr())
            .ok_or(INVALID_OPERATION)
    }
}

pub(super) fn indices(
    p: &Pool,
    buffer: u32,
    kind: u32,
    data: usize,
    n: usize,
) -> Result<Vec<usize>> {
    let step = match kind {
        UNSIGNED_BYTE => 1,
        0x1403 => 2,
        0x1405 => 4,
        _ => return Err(INVALID_ENUM),
    };
    let first = fetch(p, buffer, data, 0, n * step)?;
    let mut items = Vec::new();
    items.try_reserve_exact(n).map_err(|_| OUT_OF_MEMORY)?;
    for i in 0..n {
        items.push(unsafe {
            let buf = first.add(i * step);
            match step {
                1 => buf.read() as usize,
                2 => buf.cast::<u16>().read_unaligned() as usize,
                _ => buf.cast::<u32>().read_unaligned() as usize,
            }
        });
    }
    Ok(items)
}
impl Attribute {
    pub fn read(&self, p: &Pool, i: usize) -> Result<Color> {
        let step = bytes(self.kind)?;
        let offset = i.checked_mul(self.stride).ok_or(INVALID_OPERATION)?;
        let src = fetch(p, self.buffer, self.pointer, offset, step * self.size)?;
        let mut value = [0., 0., 0., 1.];
        for (k, lane) in value.iter_mut().enumerate().take(self.size) {
            let (num, max) = unsafe {
                let raw = src.add(step * k);
                match self.kind {
                    FLOAT => (raw.cast::<f32>().read_unaligned(), 1.),
                    0x140c => (raw.cast::<i32>().read_unaligned() as f32 / 65536., 1.),
                    0x1400 => (raw.cast::<i8>().read() as f32, 127.),
                    UNSIGNED_BYTE => (raw.read() as f32, 255.),
                    0x1402 => (raw.cast::<i16>().read_unaligned() as f32, 32767.),
                    0x1403 => (raw.cast::<u16>().read_unaligned() as f32, 65535.),
                    _ => return Err(INVALID_ENUM),
                }
            };
            *lane = if self.normalized && max > 1. {
                (num / max).max(-1.)
            } else {
                num
            };
        }
        Ok(value)
    }
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glVertexAttribPointer(
    index: u32,
    n: i32,
    kind: u32,
    norm: u8,
    stride: i32,
    ptr: *const c_void,
) {
    state(|s| {
        if !(1..=4).contains(&n) || stride < 0 || index as usize >= MAX_ATTRS {
            return s.error(INVALID_VALUE);
        }
        let Ok(step) = bytes(kind) else {
            return s.error(INVALID_ENUM);
        };
        let attr = &mut s.bind.attributes[index as usize];
        *attr = Attribute {
            enabled: attr.enabled,
            kind,
            size: n as usize,
            normalized: norm != 0,
            buffer: s.bind.buffers[0],
            pointer: ptr as usize,
            stride: if stride == 0 {
                n as usize * step
            } else {
                stride as usize
            },
        };
    })
}
fn enabled(index: u32, value: bool) {
    state(|s| {
        if let Some(a) = s.bind.attributes.get_mut(index as usize) {
            a.enabled = value;
        } else {
            s.error(INVALID_VALUE);
        }
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glEnableVertexAttribArray(index: u32) {
    enabled(index, true)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glDisableVertexAttribArray(index: u32) {
    enabled(index, false)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glVertexAttrib4f(index: u32, x: f32, y: f32, z: f32, w: f32) {
    state(|s| {
        if let Some(a) = s.bind.constants.get_mut(index as usize) {
            *a = [x, y, z, w];
        } else {
            s.error(INVALID_VALUE);
        }
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glVertexAttrib3f(i: u32, x: f32, y: f32, z: f32) {
    glVertexAttrib4f(i, x, y, z, 1.)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glVertexAttrib2f(i: u32, x: f32, y: f32) {
    glVertexAttrib4f(i, x, y, 0., 1.)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glVertexAttrib1f(i: u32, x: f32) {
    glVertexAttrib4f(i, x, 0., 0., 1.)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glCullFace(face: u32) {
    state(|s| match face {
        0x404 | 0x405 | 0x408 => s.bind.cull_mode = face,
        _ => s.error(INVALID_ENUM),
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glFrontFace(winding: u32) {
    state(|s| match winding {
        0x900 | 0x901 => s.bind.front_ccw = winding == 0x901,
        _ => s.error(INVALID_ENUM),
    })
}
