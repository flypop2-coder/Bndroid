//! The default framebuffer has a 16-bit fixed-point depth plane.
use super::{INVALID_ENUM, state};

pub(super) struct Depth {
    pub func: u32,
    pub mask: bool,
    pub clear: f32,
    pub range: [f32; 2],
}

impl Default for Depth {
    fn default() -> Self {
        Self {
            func: 0x201,
            mask: true,
            clear: 1.,
            range: [0., 1.],
        }
    }
}

impl Depth {
    pub fn fixed(z: f32) -> u16 {
        (z.clamp(0., 1.) * u16::MAX as f32).round() as u16
    }
    pub fn window(&self, z: f32) -> f32 {
        self.range[0] + (z + 1.) * 0.5 * (self.range[1] - self.range[0])
    }
    pub fn test(&self, buffer: &mut u16, z: f32) -> bool {
        let value = Self::fixed(z);
        let pass = match self.func {
            0x201 => value < *buffer,
            0x202 => value == *buffer,
            0x203 => value <= *buffer,
            0x204 => value > *buffer,
            0x205 => value != *buffer,
            0x206 => value >= *buffer,
            0x207 => true,
            _ => false,
        };
        if pass && self.mask {
            *buffer = value;
        }
        pass
    }
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glDepthFunc(func: u32) {
    state(|s| {
        if (0x200..=0x207).contains(&func) {
            s.depth.func = func
        } else {
            s.error(INVALID_ENUM)
        }
    });
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glDepthRangef(near: f32, far: f32) {
    state(|s| s.depth.range = [near, far].map(|v| v.clamp(0., 1.)));
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glClearDepthf(value: f32) {
    state(|s| s.depth.clear = value.clamp(0., 1.));
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glDepthMask(mask: u8) {
    state(|s| s.depth.mask = mask != 0);
}
