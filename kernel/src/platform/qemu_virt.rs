use crate::driver::interrupt::{Controller, GicV2, GicV3, IrqId, SpiError};
use bndroid_kernel::gic::{GicLayout, GicVersion};
use core::sync::atomic::{AtomicU8, Ordering};

const GICD_BASE: usize = 0x0800_0000;
const GICC_BASE: usize = 0x0801_0000;
const GICR_BASE: u64 = 0x080a_0000;

static GIC_V2: GicV2 = unsafe { GicV2::new(GICD_BASE, GICC_BASE) };
static GIC_V3: GicV3 = unsafe { GicV3::new(GICD_BASE) };
static SELECTED: AtomicU8 = AtomicU8::new(0);

/// The MMU maps the low gigabyte as Device memory. Do not turn a DTB
/// supplied by the boot loader into an unrestricted MMIO capability.
pub fn init_controller(layout: GicLayout) -> Result<usize, SpiError> {
    if !layout.valid()
        || layout.distributor != GICD_BASE as u64
        || layout.distributor_bytes != 0x10000
        || SELECTED.load(Ordering::Acquire) != 0
    {
        return Err(SpiError::UnsupportedController);
    }
    let (kind, controller): (u8, &dyn Controller) = match layout.version {
        GicVersion::V2 if layout.local == GICC_BASE as u64 && layout.local_bytes == 0x10000 => {
            (2, &GIC_V2)
        }
        GicVersion::V3
            if layout.local == GICR_BASE
                && layout.local_bytes <= 0xf60000
                && layout.stride == 0 =>
        {
            (3, &GIC_V3)
        }
        _ => return Err(SpiError::UnsupportedController),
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
pub const PL031_RTC_BASE: usize = 0x0901_0000;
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
