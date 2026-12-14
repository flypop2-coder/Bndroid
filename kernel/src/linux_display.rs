//! Optional exclusive software scanout and raw input for the Linux display
//! broker. Device authority belongs to a native launch grant, never the
//! application that happens to hold a copy of the shared frame descriptor.
use crate::{display, input, linux_runtime, process, userboot};
use bndr_abi::android::display as wire;
use bndroid_kernel::{
    framebuffer::BYTE_COUNT,
    linux_fd::{FileRef, Target},
    linux_launch::{KEYBOARD, POINTER, SCANOUT},
    linux_memfd::{SEAL_GROW, SEAL_SHRINK},
    virtio_input::InputDeviceKind,
};

#[cfg(feature = "apk-pair")]
use core::sync::atomic::{AtomicUsize, Ordering};
#[cfg(feature = "apk-pair")]
static STATE: AtomicUsize = AtomicUsize::new(0);
// Bounded display preferences retained across a change of scanout owner.
// The system UI owns the format. No opaque strings or handles are accepted.
#[cfg(feature = "apk-pair")]
static SETTINGS: AtomicUsize = AtomicUsize::new(0);

#[cfg(feature = "apk-pair")]
pub(crate) fn foreground(lane: usize) -> bool {
    STATE.load(Ordering::Relaxed) & 3 == lane
}

#[cfg(feature = "apk-pair")]
pub(crate) fn can_send(lane: usize) -> bool {
    let state = STATE.load(Ordering::Relaxed);
    state & 3 == lane && state & (4 << lane) == 0 && state & (4 << (lane ^ 1)) != 0
}

#[cfg(feature = "apk-pair")]
use bndroid_kernel::linux_recents::{Placement, Snapshot};
#[cfg(feature = "apk-pair")]
struct Cards(core::cell::UnsafeCell<[Snapshot; 2]>);
// Single CPU, IRQ-masked broker operations. No references escape the closure.
#[cfg(feature = "apk-pair")]
unsafe impl Sync for Cards {}
#[cfg(feature = "apk-pair")]
static CARDS: Cards = Cards(core::cell::UnsafeCell::new([
    Snapshot::empty(),
    Snapshot::empty(),
]));
#[cfg(feature = "apk-pair")]
fn card<R>(lane: usize, f: impl FnOnce(&mut Snapshot) -> R) -> R {
    assert!(crate::arch::aarch64::irq_is_masked());
    f(unsafe { &mut (*CARDS.0.get())[lane] })
}

// One input owner. All updates run under the same IRQ mask as device I/O.
// Bits 0/1 are the active/quit flags. Bits 2/3 mark tasks with a stopped
// Activity ready to restore. Only the two native display brokers have grants.
#[cfg(feature = "apk-pair")]
fn pair(
    memory: &bndroid_kernel::linux_memfd::MemoryFile,
    code: u64,
    arg: u64,
) -> Result<Option<u64>, i64> {
    assert!(crate::arch::aarch64::irq_is_masked());
    let lane = match process::linux_security_profile(None) {
        Some(3) => 0,
        Some(8) => 1,
        _ => return Err(13),
    };
    let other = lane ^ 1;
    let mut state = STATE.load(Ordering::Relaxed);
    let active = state & 1 == lane;
    let enabled = (state & (4 << other)) != 0;
    if code != wire::TASK {
        if !active {
            return if code == wire::PRESENT {
                Ok(Some(0))
            } else {
                Err(11)
            };
        }
        if code == wire::PRESENT && arg != 0 {
            let place = Placement::decode(arg)?;
            // A task might have closed between an input poll and the next
            // present. Fall back to the redacted card in the base surface.
            return display::present_rgba(memory, |scene| {
                if enabled && state & 2 == 0 && state & (4 << lane) != 0 {
                    card(other, |s| s.composite(scene, place));
                }
            })
            .map(Some);
        }
        return Ok(None);
    }
    match arg {
        // Poll. Return own UID offset, foreground, quit and peer availability.
        0 => {
            return Ok(Some(
                (lane
                    | (usize::from(active) << 1)
                    | ((state & 2) << 1)
                    | (usize::from(enabled) << 3)) as u64,
            ));
        }
        1 if active && enabled && state & 2 == 0 && state & (4 << lane) != 0 => {
            state ^= 1;
            state &= !(4 << other);
            crate::kprintln!("APK_PAIR_SWITCH from={} to={}", lane, other);
        }
        1 => return Ok(Some(0)),
        2 => {
            card(lane, Snapshot::clear);
            crate::linux_share::reset();
            state &= !(4 << lane);
            if active {
                state ^= 1;
                state &= !(4 << other);
            }
        }
        3 if active => {
            for lane in 0..2 {
                card(lane, Snapshot::clear);
            }
            crate::linux_share::reset();
            state |= 2;
        }
        4 => {
            if state & (4 << lane) == 0 {
                crate::kprintln!("APK_PAIR_PARKED lane={}", lane);
            }
            state |= 4 << lane;
            if active && enabled && state & 2 == 0 && crate::linux_share::activate(other) {
                state ^= 1;
                state &= !(4 << other);
                crate::kprintln!("APK_PAIR_SWITCH from={} to={}", lane, other);
            }
        }
        9 => return Ok(Some(SETTINGS.load(Ordering::Relaxed) as u64)),
        0x1000..=0x1fff => {
            if active && state & 2 == 0 {
                SETTINGS.store(arg as usize, Ordering::Relaxed);
            }
            return Ok(Some(1));
        }
        5 => {
            card(lane, Snapshot::discard);
            state &= !(4 << lane);
        }
        6 | 7 if state & 2 == 0 && state & (4 << lane) == 0 => {
            // A preview is an optional optimisation. Under memory pressure
            // keep the redacted placeholder and allow the task to stop.
            let result = card(lane, |s| {
                s.publish(arg == 7, |off, buf| memory.read(off, buf))
            });
            crate::kprintln!(
                "APK_PAIR_CARD lane={} visible={}",
                lane,
                usize::from(arg == 6 && result.is_ok())
            );
            return Ok(Some(u64::from(result.is_ok())));
        }
        6 | 7 => return Ok(Some(0)),
        8 => {
            if active && enabled && state & 2 == 0 {
                return card(other, |s| match s.icon() {
                    Some(icon) => Ok(Some(u64::from(memory.write(0, icon)? == icon.len()))),
                    None => Ok(Some(0)),
                });
            }
            return Ok(Some(0));
        }
        _ => return Err(22),
    }
    STATE.store(state, Ordering::Relaxed);
    Ok(Some(1))
}

pub fn ioctl(file: &FileRef, code: u64, arg: u64) -> Result<u64, i64> {
    let grants = process::linux_security_profile(None)
        .and_then(userboot::linux_launch)
        .ok_or(13)?
        .device_grants;
    let needed = match code {
        wire::PRESENT => SCANOUT,
        #[cfg(feature = "apk-pair")]
        wire::TASK => SCANOUT,
        wire::TOUCH => POINTER,
        wire::KEY => KEYBOARD,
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
    #[cfg(feature = "apk-pair")]
    if let Some(result) = pair(memory, code, arg)? {
        return Ok(result);
    }
    if needed == SCANOUT {
        if arg != 0 {
            return Err(22);
        }
        return display::present_rgba(memory, |_| {});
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
