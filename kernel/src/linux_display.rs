//! Optional exclusive software scanout and raw input for the Linux display
//! broker. Device authority belongs to a native launch grant, never the
//! application that happens to hold a copy of the shared frame descriptor.
use crate::{display, input, linux_runtime, process, userboot};
use bndroid_kernel::{
    framebuffer::BYTE_COUNT,
    linux_fd::{FileRef, Target},
    linux_launch::{KEYBOARD, POINTER, SCANOUT},
    linux_memfd::{SEAL_GROW, SEAL_SHRINK},
    virtio_input::InputDeviceKind,
};

pub fn ioctl(file: &FileRef, code: u64, arg: u64) -> Result<u64, i64> {
    let grants = process::linux_security_profile(None)
        .and_then(userboot::linux_launch)
        .ok_or(13)?
        .device_grants;
    let needed = match code {
        0xb740 => SCANOUT,
        0xb741 => POINTER,
        0xb742 => KEYBOARD,
        _ => return Err(25),
    };
    if grants & needed == 0 {
        return Err(13);
    }
    if !matches!(file.target(), Target::Memory { length, .. } if length == BYTE_COUNT as u64) {
        return Err(22);
    }
    let memory = file.memory().ok_or(22)?;
    if memory.seals() & (SEAL_GROW | SEAL_SHRINK) != SEAL_GROW | SEAL_SHRINK {
        return Err(1);
    }
    if needed == SCANOUT {
        if arg != 0 {
            return Err(22);
        }
        return display::present_rgba(memory);
    }
    if !process::current_user_range_is_writable(linux_runtime::user_address(arg), 8) {
        return Err(14);
    }
    let kind = if needed == POINTER {
        InputDeviceKind::AbsolutePointer
    } else {
        InputDeviceKind::Keyboard
    };
    let Some(event) = input::take_event(kind).map_err(|_| 5)? else {
        return Err(11);
    };
    let mut bytes = [0; 8];
    bytes[..2].copy_from_slice(&event.event_type.to_le_bytes());
    bytes[2..4].copy_from_slice(&event.code.to_le_bytes());
    bytes[4..].copy_from_slice(&event.value.to_le_bytes());
    if linux_runtime::copy_out(arg, &bytes) != 0 {
        return Err(14);
    }
    Ok(0)
}
