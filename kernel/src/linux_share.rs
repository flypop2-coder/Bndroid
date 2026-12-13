//! Bounded, one-shot SEND handoff. Only the receiving manager can register
//! its parser-verified root while stopped. The sending manager cannot select
//! a component, grant access to a URI or pass a Binder handle.
use crate::{linux_display, linux_runtime, process};
use alloc::vec::Vec;
use bndr_sm::android_extras;
use bndroid_kernel::linux_attachment::{Attachment, MASK, TEXT};
use core::cell::UnsafeCell;

pub(crate) const TRANSFER: u64 = 0x424e5348;
const REGISTER: u64 = 0;
const QUERY: u64 = 1;
const SEND: u64 = 2;
const RECEIVE: u64 = 3;
const CANCEL: u64 = 4;
const SEND_FILE: u64 = 5;
const RECEIVE_FILE: u64 = 6;
const OPEN_FILE: u64 = 7;
const FILE_SIZE: u64 = 8;

struct Handoff {
    accepts: [u64; 2],
    pending: Option<Attachment>,
    inbox: [Option<Attachment>; 2],
    destination: Option<usize>,
    ready: bool,
    bytes: Vec<u8>,
}

impl Handoff {
    const fn empty() -> Self {
        Self {
            accepts: [0; 2],
            pending: None,
            inbox: [None, None],
            destination: None,
            ready: false,
            bytes: Vec::new(),
        }
    }

    fn discard(&mut self) {
        self.bytes.fill(0);
        self.bytes.clear();
        self.pending = None;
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
        let kind = slot.pending.as_ref().map_or(TEXT, |item| item.kind);
        if slot.destination != Some(destination)
            || slot.accepts[destination] & kind == 0
            || slot.ready
        {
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
    with_slot(|slot| {
        let available = if linux_display::can_send(lane) && slot.destination.is_none() {
            slot.accepts[peer]
        } else {
            0
        };
        let ready = slot.ready && slot.destination == Some(lane) && linux_display::foreground(lane);
        match r[1] {
            REGISTER if address & !MASK == 0 && size == 0 => {
                slot.accepts[lane] = address;
                Ok(0)
            }
            QUERY if address == 0 && size == 0 => Ok(available),
            SEND_FILE => {
                let kind = r[3];
                if !kind.is_power_of_two() || kind == TEXT || available & kind == 0 {
                    return Err(13);
                }
                let file = process::with_linux_files(|table| table.file(address))?;
                let item = Attachment::new(file, kind)?;
                let size = item.size();
                slot.pending = Some(item);
                slot.destination = Some(peer);
                crate::kprintln!(
                    "APK_PAIR_FILE from={} to={} kind={} bytes={}",
                    lane,
                    peer,
                    kind,
                    size
                );
                Ok(0)
            }
            RECEIVE_FILE if address == 0 && size == 0 => {
                if !ready || slot.pending.is_none() {
                    return Ok(0);
                }
                let item = slot.pending.take().unwrap();
                let kind = item.kind;
                slot.inbox[lane] = Some(item);
                slot.discard();
                Ok(kind)
            }
            FILE_SIZE if address == 0 && size == 0 => {
                Ok(slot.inbox[lane].as_ref().map_or(0, Attachment::size))
            }
            OPEN_FILE if address == 0 && size == 0 => {
                let view = slot.inbox[lane].as_ref().ok_or(2)?.open()?;
                process::with_linux_files(|table| table.insert(view, 3, true))
            }
            SEND if address != 0 && (1..=android_extras::MAX_BYTES).contains(&size) => {
                if available & TEXT == 0 {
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
                if !ready || slot.pending.is_some() {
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
        }
    })
}
