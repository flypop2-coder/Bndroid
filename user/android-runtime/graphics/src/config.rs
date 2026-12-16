//! Two logical layouts use the same four-byte native buffer. Opaque RGB
//! surfaces always read and present an alpha of one.
use super::*;

pub fn attribute(config: usize, name: i32) -> Option<i32> {
    Some(match name {
        0x3020 if config == RGB => 24,
        0x3020 => 32,
        0x3021 if config == RGB => 0,
        0x3021..=0x3024 => 8,
        0x3025 => 16,
        0x3026
        | 0x3029
        | 0x302d
        | 0x3031
        | 0x3032
        | 0x3035..=0x3037
        | 0x3039..=0x303b
        | 0x303d
        | 0x303e
        | 0x3042 => 0,
        0x3027 => 0x3051, // EGL_NON_CONFORMANT_CONFIG
        0x3028 => id(config),
        0x302e | 0x303c => 1,
        0x302a | 0x302c => MAX_DIM,
        0x302b => MAX_PIXELS as i32,
        0x302f | 0x3034 => NONE,
        0x3033 => 0x5,    // EGL_WINDOW_BIT | EGL_PBUFFER_BIT
        0x303f => 0x308e, // EGL_RGB_BUFFER
        0x3040 => 4,      // EGL_OPENGL_ES2_BIT
        _ => return None,
    })
}

// SAFETY: callers follow EGL's terminated attribute-pair ABI. Stop at
// the first EGL_NONE and never retain application memory past this call.
pub unsafe fn pairs(
    mut attrs: *const i32,
    mut pair: impl FnMut(i32, i32) -> Result<(), i32>,
) -> Result<(), i32> {
    if attrs.is_null() {
        return Ok(());
    }
    for _ in 0..64 {
        let name = unsafe { attrs.read() };
        if name == NONE {
            return Ok(());
        }
        let value = unsafe { attrs.add(1).read() };
        pair(name, value)?;
        attrs = unsafe { attrs.add(2) };
    }
    Err(BAD_ATTRIBUTE)
}

pub fn id(config: usize) -> i32 {
    (config - CONFIG + 1) as i32
}

pub unsafe fn choose(config: usize, attrs: *const i32) -> Result<bool, i32> {
    let mut matched = true;
    let mut by_id = None;
    let mut renderable = 1;
    unsafe {
        pairs(attrs, |key, value| {
            if key == 0x3041 {
                if value != NONE {
                    matched = false;
                }
                return Ok(());
            }
            let actual = attribute(config, key).ok_or(BAD_ATTRIBUTE)?;
            if key == 0x3040 {
                renderable = value;
            }
            if value == -1 {
                return Ok(());
            }
            if key == 0x3028 {
                by_id = Some(value);
            }
            matched &= match key {
                0x3020..=0x3026 | 0x3031 | 0x3032 | 0x303d | 0x303e => actual >= value,
                0x3033 | 0x3040 | 0x3042 => (actual & value) == value,
                _ => actual == value,
            };
            Ok(())
        })?;
    }
    Ok(by_id.map_or(
        matched && (renderable == -1 || renderable & !4 == 0),
        |selected| selected == id(config),
    ))
}
