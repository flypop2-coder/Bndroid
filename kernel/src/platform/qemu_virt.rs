use crate::driver::interrupt::{Controller, GicV2, GicV3, IrqId, SpiError};
use bndroid_kernel::gic::{GicLayout, GicVersion};
use core::sync::atomic::{AtomicU8, Ordering};

use bndroid_kernel::fdt::board::{Board, VIRT_CPU as GICC_BASE, VIRT_DIST as GICD_BASE};

static GIC_V2: GicV2 = unsafe { GicV2::new(GICD_BASE, GICC_BASE) };
static GIC_V3: GicV3 = unsafe { GicV3::new(GICD_BASE) };
static SELECTED: AtomicU8 = AtomicU8::new(0);

pub fn init_controller(layout: GicLayout) -> Result<usize, SpiError> {
    if !Board::Virt.accepts_gic(layout) || SELECTED.load(Ordering::Acquire) != 0 {
        return Err(SpiError::UnsupportedController);
    }
    let (kind, controller): (u8, &dyn Controller) = match layout.version {
        GicVersion::V2 => (2, &GIC_V2),
        GicVersion::V3 => (3, &GIC_V3),
    };
    let count = controller.init_boot_cpu(layout)?;
    SELECTED.store(kind, Ordering::Release);
    Ok(count)
}

pub fn gic() -> &'static dyn Controller {
    match SELECTED.load(Ordering::Acquire) {
        2 => &GIC_V2,
        3 => &GIC_V3,
        _ => panic!("interrupt before GIC initialization"),
    }
}

pub fn gic_name() -> &'static str {
    match SELECTED.load(Ordering::Acquire) {
        2 => GicVersion::V2.name(),
        3 => GicVersion::V3.name(),
        _ => "uninitialized",
    }
}

// The HVF guest sees the architected virtual timer, delivered on PPI 27.
#[cfg(feature = "virtual-timer")]
pub const TIMER_IRQ: IrqId = IrqId::new(27);
#[cfg(not(feature = "virtual-timer"))]
pub const TIMER_IRQ: IrqId = IrqId::new(30);
#[cfg(any(feature = "mobile-ui-runtime", feature = "art-runtime"))]
pub use bndroid_kernel::fdt::board::PL031 as PL031_RTC_BASE;
#[cfg(any(feature = "mobile-ui-runtime", feature = "art-runtime"))]
pub const PL031_DATA_REGISTER_OFFSET: usize = 0;

/// Reads QEMU `virt`'s PL031 data register as an unsigned Unix timestamp.
///
/// The fixed address is part of the QEMU `virt` platform contract and lies in
/// the kernel's identity-mapped Device region. This is deliberately a
/// read-only preview-platform primitive; no RTC control or match register is
/// exposed to userspace.
#[cfg(any(feature = "mobile-ui-runtime", feature = "art-runtime"))]
pub fn read_pl031_unix_seconds() -> u64 {
    let register = (PL031_RTC_BASE + PL031_DATA_REGISTER_OFFSET) as *const u32;
    // SAFETY: these runtime profiles run only on QEMU `virt`, whose PL031 data
    // register is a readable 32-bit MMIO register at this identity-mapped
    // Device address. Volatile access preserves the required MMIO read.
    u64::from(unsafe { core::ptr::read_volatile(register) })
}
