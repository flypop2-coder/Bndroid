//! GLES 2D base-level texture storage and sampling. Convert packed input
//! once on upload. The sampler observes GLES row order (t=0 is row zero).
use super::{objects::*, *};

const ALPHA: u32 = 0x1906;
const RGB: u32 = 0x1907;
const LUMINANCE: u32 = 0x1909;
const LUMINANCE_ALPHA: u32 = 0x190a;
const NEAREST: u32 = 0x2600;
const LINEAR: u32 = 0x2601;
const REPEAT: u32 = 0x2901;
const MIRROR: u32 = 0x8370;
const CLAMP: u32 = 0x812f;
const UNSET: [u8; 4] = [0, 0, 0, 255];

pub(super) struct Texture {
    pub width: usize,
    pub height: usize,
    format: u32,
    data: Vec<[u8; 4]>,
    wrap: [u32; 2],
    min: u32,
    mag: u32,
}

impl Default for Texture {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            format: RGBA,
            data: Vec::new(),
            wrap: [REPEAT, REPEAT],
            min: 0x2702,
            mag: LINEAR,
        }
    }
}

fn offset(x: i32, n: usize, mode: u32) -> usize {
    match mode {
        CLAMP => x.clamp(0, n as i32 - 1) as usize,
        MIRROR => {
            let u = x.rem_euclid((2 * n) as i32) as usize;
            if u < n { u } else { 2 * n - u - 1 }
        }
        _ => x.rem_euclid(n as i32) as usize,
    }
}

impl Texture {
    pub fn size(&self) -> usize {
        self.data.len() * 4
    }

    fn pixel(&self, x: i32, y: i32) -> [u8; 4] {
        let i = offset(x, self.width, self.wrap[0]);
        let j = offset(y, self.height, self.wrap[1]);
        self.data[j * self.width + i]
    }

    pub fn sample(&self, s: f32, t: f32, shrinking: bool) -> Color {
        let filter = if shrinking { self.min } else { self.mag };
        if self.data.is_empty() || !matches!(filter, LINEAR | NEAREST) {
            return [0., 0., 0., 1.];
        }
        let u = s * self.width as f32;
        let v = t * self.height as f32;
        if filter == NEAREST {
            return self
                .pixel(u.floor() as i32, v.floor() as i32)
                .map(|x| f32::from(x) / 255.);
        }
        let (u, v) = (u - 0.5, v - 0.5);
        let (x, y) = (u.floor() as i32, v.floor() as i32);
        let (dx, dy) = (u - u.floor(), v - v.floor());
        let x1 = x.saturating_add(1);
        let y1 = y.saturating_add(1);
        let (a, b, c, d) = (
            self.pixel(x, y),
            self.pixel(x1, y),
            self.pixel(x, y1),
            self.pixel(x1, y1),
        );
        std::array::from_fn(|i| {
            let p = f32::from(a[i]) * (1. - dx) + f32::from(b[i]) * dx;
            let q = f32::from(c[i]) * (1. - dx) + f32::from(d[i]) * dx;
            (p * (1. - dy) + q * dy) / 255.
        })
    }

    fn param(&mut self, key: u32) -> Result<&mut u32> {
        match key {
            0x2800 => Ok(&mut self.mag),
            0x2801 => Ok(&mut self.min),
            0x2802 => Ok(&mut self.wrap[0]),
            0x2803 => Ok(&mut self.wrap[1]),
            _ => Err(INVALID_ENUM),
        }
    }
}
fn bpp(format: u32, kind: u32) -> Result<usize> {
    match (format, kind) {
        (RGBA, UNSIGNED_BYTE) => Ok(4),
        (RGB, UNSIGNED_BYTE) => Ok(3),
        (LUMINANCE_ALPHA, UNSIGNED_BYTE) | (RGBA, 0x8033 | 0x8034) | (RGB, 0x8363) => Ok(2),
        (ALPHA | LUMINANCE, UNSIGNED_BYTE) => Ok(1),
        (_, 0x8033 | 0x8034 | 0x8363) => Err(INVALID_OPERATION),
        _ => Err(INVALID_ENUM),
    }
}
fn decode(src: &[u8], format: u32, kind: u32) -> [u8; 4] {
    if kind == UNSIGNED_BYTE {
        return match format {
            RGBA => [src[0], src[1], src[2], src[3]],
            RGB => [src[0], src[1], src[2], 255],
            LUMINANCE => [src[0], src[0], src[0], 255],
            LUMINANCE_ALPHA => [src[0], src[0], src[0], src[1]],
            ALPHA => [0, 0, 0, src[0]],
            _ => UNSET,
        };
    }
    let v = u16::from_ne_bytes([src[0], src[1]]);
    let expand = |shift: u32, mask: u16| (((v >> shift) & mask) * 255 / mask) as u8;
    match kind {
        0x8033 => [expand(12, 15), expand(8, 15), expand(4, 15), expand(0, 15)],
        0x8034 => [expand(11, 31), expand(6, 31), expand(1, 31), expand(0, 1)],
        _ => [expand(11, 31), expand(5, 63), expand(0, 31), 255],
    }
}

fn texture<'a>(s: &State, p: &'a mut Pool, target: u32) -> Result<&'a mut Texture> {
    if target != TEXTURE_2D {
        return Err(INVALID_ENUM);
    }
    let id = s.bind.textures[s.bind.active];
    if id == 0 {
        p.bind_texture(0)?;
    }
    p.textures.get_mut(&id).ok_or(INVALID_OPERATION)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glActiveTexture(unit: u32) {
    state(|s| {
        if !(TEXTURE0..TEXTURE0 + UNITS as u32).contains(&unit) {
            return s.error(INVALID_ENUM);
        }
        s.bind.active = (unit - TEXTURE0) as usize;
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glBindTexture(target: u32, name: u32) {
    with(|s, p| {
        if target != TEXTURE_2D {
            return Err(INVALID_ENUM);
        }
        p.bind_texture(name)?;
        s.bind.textures[s.bind.active] = name;
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glTexParameteri(target: u32, key: u32, value: i32) {
    with(|s, p| {
        let t = texture(s, p, target)?;
        let val = value as u32;
        let valid = match key {
            0x2800 => matches!(val, LINEAR | NEAREST),
            0x2801 => matches!(val, LINEAR | NEAREST | 0x2700..=0x2703),
            _ => matches!(val, CLAMP | REPEAT | MIRROR),
        };
        if !valid {
            return Err(INVALID_ENUM);
        }
        *t.param(key)? = val;
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glTexParameterf(target: u32, key: u32, value: f32) {
    glTexParameteri(target, key, value as i32)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetTexParameteriv(target: u32, key: u32, out: *mut i32) {
    with(|s, p| {
        if out.is_null() {
            return Err(INVALID_VALUE);
        }
        unsafe { out.write_unaligned(*texture(s, p, target)?.param(key)? as i32) };
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetTexParameterfv(target: u32, key: u32, out: *mut f32) {
    with(|s, p| {
        if out.is_null() {
            return Err(INVALID_VALUE);
        }
        unsafe { out.write_unaligned(*texture(s, p, target)?.param(key)? as f32) };
        Ok(())
    })
}

struct Upload {
    target: u32,
    level: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    format: u32,
    kind: u32,
    src: *const u8,
}
impl Upload {
    fn update(self, storage: bool) {
        with(|s, p| {
            let Self {
                target,
                level,
                x,
                y,
                w,
                h,
                format,
                kind,
                src,
            } = self;
            if level != 0
                || x < 0
                || y < 0
                || !(0..=MAX_DIM).contains(&w)
                || !(0..=MAX_DIM).contains(&h)
            {
                return Err(INVALID_VALUE);
            }
            let bpp = bpp(format, kind)?;
            let (x, y, w, h) = (x as usize, y as usize, w as usize, h as usize);
            let row = match s.bind.unpack_row {
                0 => w,
                other => other,
            };
            let pitch = (row * bpp).next_multiple_of(s.unpack);
            let skip = s.bind.skip_rows * pitch + s.bind.skip_pixels * bpp;
            let room = p.available();
            let t = texture(s, p, target)?;
            if storage {
                if w * h * 4 > room + t.size() {
                    return Err(OUT_OF_MEMORY);
                }
                t.data
                    .try_reserve_exact((w * h).saturating_sub(t.data.len()))
                    .map_err(|_| OUT_OF_MEMORY)?;
                t.width = w;
                t.height = h;
                t.format = format;
                t.data.resize(w * h, UNSET);
                if src.is_null() {
                    t.data.fill(UNSET);
                    return Ok(());
                }
            }
            if format != t.format {
                return Err(INVALID_OPERATION);
            }
            if x + w > t.width || y + h > t.height {
                return Err(INVALID_VALUE);
            }
            if w == 0 || h == 0 {
                return Ok(());
            }
            if src.is_null() {
                return Err(INVALID_VALUE);
            }
            for j in 0..h {
                // SAFETY: caller supplies complete GL_UNPACK rows. The
                // final row need not include trailing alignment padding.
                let bytes =
                    unsafe { std::slice::from_raw_parts(src.add(skip + j * pitch), w * bpp) };
                let start = (y + j) * t.width + x;
                let dest = &mut t.data[start..start + w];
                if format == RGBA && kind == UNSIGNED_BYTE {
                    unsafe {
                        ptr::copy_nonoverlapping(bytes.as_ptr(), dest.as_mut_ptr().cast(), w * 4)
                    };
                } else {
                    for (pixel, packed) in dest.iter_mut().zip(bytes.chunks_exact(bpp)) {
                        *pixel = decode(packed, format, kind);
                    }
                }
            }
            Ok(())
        })
    }
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn glTexImage2D(
    target: u32,
    level: i32,
    internal: i32,
    w: i32,
    h: i32,
    border: i32,
    format: u32,
    kind: u32,
    src: *const u8,
) {
    if border != 0 {
        return state(|s| s.error(INVALID_VALUE));
    }
    if internal as u32 != format {
        return state(|s| s.error(INVALID_OPERATION));
    }
    Upload {
        target,
        level,
        x: 0,
        y: 0,
        w,
        h,
        format,
        kind,
        src,
    }
    .update(true)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glTexSubImage2D(
    target: u32,
    level: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    format: u32,
    kind: u32,
    src: *const u8,
) {
    Upload {
        target,
        level,
        x,
        y,
        w,
        h,
        format,
        kind,
        src,
    }
    .update(false)
}
