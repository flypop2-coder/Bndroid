//! Bounded, one-shot SEND handoff. Only the receiving manager can register
//! its parser-verified root while stopped. The sending manager cannot select
//! a component, grant access to a URI or pass a Binder handle.
use crate::{linux_display, linux_runtime, process};
use alloc::vec::Vec;
use bndr_sm::android_extras;
use core::cell::UnsafeCell;

pub(crate) const TRANSFER: u64 = 0x424e5348;
const REGISTER: u64 = 0;
const QUERY: u64 = 1;
const SEND: u64 = 2;
const RECEIVE: u64 = 3;
const CANCEL: u64 = 4;

struct Handoff {
    accepts: [bool; 2],
    destination: Option<usize>,
    ready: bool,
    bytes: Vec<u8>,
}

impl Handoff {
    const fn empty() -> Self {
        Self {
            accepts: [false; 2],
            destination: None,
            ready: false,
            bytes: Vec::new(),
        }
    }

    fn discard(&mut self) {
        self.bytes.fill(0);
        self.bytes.clear();
        self.destination = None;
        self.ready = false;
    }
}

struct Slot(UnsafeCell<Handoff>);
// All callers are IRQ-masked, single CPU and nonblocking. No shared pointer
// escapes to a manager, and no operation reenters with_slot.
unsafe impl Sync for Slot {}
static HANDOFF: Slot = Slot(UnsafeCell::new(Handoff::empty()));

fn with_slot<R>(operation: impl FnOnce(&mut Handoff) -> R) -> R {
    assert!(crate::arch::aarch64::irq_is_masked());
    operation(unsafe { &mut *HANDOFF.0.get() })
}

pub(crate) fn reset() {
    with_slot(|slot| {
        slot.discard();
        *slot = Handoff::empty();
    });
}

// The device owner has acknowledged Android's pause and stop. Only now
// may the other controller take focus and issue the restore request.
pub(crate) fn activate(destination: usize) -> bool {
    with_slot(|slot| {
        if slot.destination != Some(destination) || !slot.accepts[destination] || slot.ready {
            return false;
        }
        slot.ready = true;
        true
    })
}

pub(crate) fn transfer(r: &[u64; 31]) -> Result<u64, i64> {
    let lane = bndroid_kernel::linux_apk::manager_lane((
        process::linux_security_profile(None).ok_or(1)?,
        process::linux_current_credentials(),
    ))?;
    let peer = lane ^ 1;
    if r[4] != 0 {
        return Err(22);
    }
    let address = r[2];
    let size = r[3] as usize;
    with_slot(|slot| match r[1] {
        REGISTER if address <= 1 && size == 0 => {
            slot.accepts[lane] = address == 1;
            Ok(0)
        }
        QUERY if address == 0 && size == 0 => Ok(u64::from(
            linux_display::can_send(lane) && slot.accepts[peer] && slot.destination.is_none(),
        )),
        SEND if address != 0 && (1..=android_extras::MAX_BYTES).contains(&size) => {
            if !linux_display::can_send(lane) || !slot.accepts[peer] || slot.destination.is_some() {
                return Err(13);
            }
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(size).map_err(|_| 12)?;
            bytes.resize(size, 0);
            linux_runtime::copy_in(address, &mut bytes)?;
            if !android_extras::share_text(&bytes) {
                return Err(22);
            }
            slot.destination = Some(peer);
            slot.ready = false;
            slot.bytes = bytes;
            crate::kprintln!("APK_PAIR_SEND from={} to={}", lane, peer);
            Ok(0)
        }
        RECEIVE if address != 0 && size == android_extras::MAX_BYTES => {
            if !slot.ready || slot.destination != Some(lane) || !linux_display::foreground(lane) {
                return Ok(0);
            }
            if linux_runtime::copy_out(address, &slot.bytes) != 0 {
                return Err(14);
            }
            let count = slot.bytes.len();
            slot.discard();
            Ok(count as u64)
        }
        CANCEL if address == 0 && size == 0 => {
            if slot.destination == Some(peer) && !slot.ready {
                slot.discard();
            }
            Ok(0)
        }
        _ => Err(22),
    })
}
