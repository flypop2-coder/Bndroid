//! One bounded text clip for the lifetime of a paired, offline APK guest.
//! Android managers retain their own Binder listeners and local parcel copies.
//! No descriptor, caller attribution or host clipboard crosses this boundary.
use crate::{linux_display, linux_runtime, process};
use alloc::vec::Vec;
use bndr_sm::android_clip;
use core::cell::UnsafeCell;

pub(crate) const TRANSFER: u64 = 0x424e434c;
const VERSION: u64 = 0;
const READ: u64 = 1;
const WRITE: u64 = 2;

struct Snapshot {
    version: u32,
    bytes: Vec<u8>,
}

struct Slot(UnsafeCell<Snapshot>);
// Single CPU. The syscall and final process teardown both hold the IRQ mask.
// Neither operation can block, invoke a guest callback or yield.
unsafe impl Sync for Slot {}
static CLIP: Slot = Slot(UnsafeCell::new(Snapshot {
    version: 1,
    bytes: Vec::new(),
}));

pub(crate) fn reset() {
    assert!(crate::arch::aarch64::irq_is_masked());
    let clip = unsafe { &mut *CLIP.0.get() };
    clip.bytes.fill(0);
    clip.bytes = Vec::new();
    clip.version = 1;
}

pub(crate) fn transfer(r: &[u64; 31]) -> Result<u64, i64> {
    assert!(crate::arch::aarch64::irq_is_masked());
    let lane = bndroid_kernel::linux_apk::clipboard_lane((
        process::linux_security_profile(None).ok_or(1)?,
        process::linux_current_credentials(),
    ))?;
    if !linux_display::foreground(lane) {
        return Err(13);
    }
    let clip = unsafe { &mut *CLIP.0.get() };
    let address = r[2];
    let size = r[3] as usize;
    match r[1] {
        VERSION if r[2..5] == [0; 3] => Ok(clip.version.into()),
        READ if size == android_clip::MAX_BYTES && address != 0 => {
            if r[4] != u64::from(clip.version) {
                return Err(11);
            }
            if !clip.bytes.is_empty() && linux_runtime::copy_out(address, &clip.bytes) != 0 {
                return Err(14);
            }
            Ok(clip.bytes.len() as u64)
        }
        WRITE if r[4] == 0 && size <= android_clip::MAX_BYTES && (size == 0) == (address == 0) => {
            let mut bytes = Vec::new();
            if size != 0 {
                bytes.try_reserve_exact(size).map_err(|_| 12)?;
                bytes.resize(size, 0);
                linux_runtime::copy_in(address, &mut bytes)?;
                if !android_clip::complete(&bytes) {
                    return Err(22);
                }
            }
            // Commit only after the entire replacement was copied and decoded.
            if size != 0 || !clip.bytes.is_empty() {
                clip.bytes.fill(0);
                clip.bytes = bytes;
                clip.version = clip.version % i32::MAX as u32 + 1;
            }
            Ok(clip.version.into())
        }
        _ => Err(22),
    }
}
