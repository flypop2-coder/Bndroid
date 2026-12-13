//! One optional private volume per APK boot. The host supplies its input
//! through fw_cfg and reads only this fixed symbol after a verified shutdown.
use crate::driver::fw_cfg::FwCfgMmio;
use bndroid_kernel::{
    fw_cfg::find_unique_file,
    linux_private::{
        Volume,
        state::{CAPACITY, Checkpoint},
    },
};
use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicUsize, Ordering},
};

#[repr(C, align(4096))]
struct Transfer(UnsafeCell<[u8; CAPACITY]>);
// SAFETY: single CPU. Each transition consumes its predecessor exclusively.
// No userspace mappings, pointers in serial logs or guest-controlled offsets.
unsafe impl Sync for Transfer {}
#[unsafe(no_mangle)]
static BNDROID_APP_FILES: Transfer = Transfer(UnsafeCell::new([0; CAPACITY]));
static INPUT: AtomicUsize = AtomicUsize::new(0);
static CLAIMED: AtomicUsize = AtomicUsize::new(0);

pub fn init(transport: &mut FwCfgMmio, directory: &[u8]) -> Result<(), &'static str> {
    let file = find_unique_file(directory, b"opt/bndroid/app-files")
        .map_err(|_| "ambiguous APK data")?
        .ok_or("missing APK data")?;
    let length = file.size as usize;
    if !(1..=CAPACITY).contains(&length) {
        return Err("invalid APK data length");
    }
    transport
        .dma_read(file.selector, BNDROID_APP_FILES.0.get() as usize, length)
        .map_err(|_| "APK data read failed")?;
    INPUT.store(length, Ordering::Release);
    Ok(())
}

pub fn open(package: &'static str) -> Result<Volume, i64> {
    let length = INPUT.swap(0, Ordering::AcqRel);
    if length == 0 {
        return Err(13);
    }
    // SAFETY: the DMA has finished. The export path is still disarmed.
    let data =
        unsafe { core::slice::from_raw_parts(BNDROID_APP_FILES.0.get().cast::<u8>(), length) };
    let (volume, checkpoint) = Volume::restore(package, data)?;
    crate::kprintln!(
        "APK_FILES_OPEN generation={} entries={} bytes={}",
        checkpoint.generation,
        checkpoint.count,
        checkpoint.bytes
    );
    CLAIMED.store(length, Ordering::Release);
    Ok(volume)
}

pub fn close(volume: &Volume, pid: u64) {
    let length = CLAIMED.swap(0, Ordering::AcqRel);
    if length == 0 {
        return;
    }
    // SAFETY: the only process with this volume has stopped. No borrow
    // survives open and no other process can reopen the transfer buffer.
    let data = unsafe { &mut *BNDROID_APP_FILES.0.get() };
    let saved = Checkpoint::parse(&data[..length]).and_then(|state| volume.checkpoint(state, data));
    match saved {
        Ok(state) => {
            data[state.bytes..length.max(state.bytes)].fill(0);
            crate::kprintln!(
                "APK_FILES_SAVED pid={} generation={} entries={} bytes={}",
                pid,
                state.generation,
                state.count,
                state.bytes
            );
        }
        Err(errno) => crate::kprintln!("APK_FILES_FAILED errno={}", errno),
    }
}
