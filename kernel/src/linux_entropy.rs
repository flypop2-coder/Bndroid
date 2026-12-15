//! APK sessions use virtio-rng. A one-shot host pool covers early boot and
//! profiles without a device. Neither source recycles consumed bytes.
use crate::platform::inputs::BootInputs;
use core::{
    cell::UnsafeCell,
    ptr,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

pub const POOL_BYTES: usize = 65536;
#[repr(align(4096))]
struct Storage(UnsafeCell<[u8; POOL_BYTES]>);
// Before READY, only boot initialization writes. Afterwards atomic reservation
// grants each consumer a disjoint slice, which is never made available again.
unsafe impl Sync for Storage {}
static POOL: Storage = Storage(UnsafeCell::new([0; POOL_BYTES]));
static READY: AtomicBool = AtomicBool::new(false);
static USED: AtomicUsize = AtomicUsize::new(0);

pub fn init(inputs: &mut BootInputs) -> Result<(), &'static str> {
    if READY.load(Ordering::Acquire) {
        return Err("entropy already initialized");
    }
    // Boot owns the pool until all input bytes have been written.
    inputs
        .read(
            b"opt/bndroid/entropy",
            unsafe { &mut *POOL.0.get() },
            POOL_BYTES,
        )?
        .ok_or("missing host entropy input")?;
    READY.store(true, Ordering::Release);
    crate::kprintln!(
        "LINUX_ENTROPY_OK source=host-fw-cfg bytes={} reuse=0",
        POOL_BYTES
    );
    Ok(())
}

pub fn fill(output: &mut [u8]) -> Result<(), ()> {
    if !READY.load(Ordering::Acquire) {
        return Err(());
    }
    #[cfg(feature = "apk-runtime")]
    if crate::driver::virtio::entropy::fill(output).is_ok() {
        return Ok(());
    }
    let start = USED
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |used| {
            used.checked_add(output.len())
                .filter(|end| *end <= POOL_BYTES)
        })
        .map_err(|_| ())?;
    for (index, byte) in output.iter_mut().enumerate() {
        let source = unsafe { POOL.0.get().cast::<u8>().add(start + index) };
        *byte = unsafe { ptr::read_volatile(source) };
        unsafe {
            ptr::write_volatile(source, 0);
        }
    }
    Ok(())
}

pub fn consumed() -> usize {
    let used = USED.load(Ordering::Acquire);
    #[cfg(feature = "apk-runtime")]
    let used = used.saturating_add(crate::driver::virtio::entropy::consumed());
    used
}
