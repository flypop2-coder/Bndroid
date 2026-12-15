mod gicv2;
mod gicv3;

pub use bndroid_kernel::gic::Trigger;
use bndroid_kernel::gic::{GicLayout, icfgr_with_trigger};
pub use gicv2::GicV2;
pub use gicv3::GicV3;

const GICD_CTLR: usize = 0x000;
const GICD_TYPER: usize = 0x004;
const GICD_ISENABLER: usize = 0x100;
const GICD_ICENABLER: usize = 0x180;
const GICD_ICPENDR: usize = 0x280;
const GICD_ICACTIVER: usize = 0x380;
const GICD_IPRIORITYR: usize = 0x400;
const GICD_ICFGR: usize = 0xc00;

const FIRST_SPI_ID: usize = 32;
const ARCHITECTURAL_INTERRUPT_LIMIT: usize = 1020;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrqId(u16);

impl IrqId {
    pub const fn new(value: u16) -> Self {
        Self(value)
    }

    pub const fn raw(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Copy)]
pub struct IrqAck(u32);

impl IrqAck {
    pub const fn id(self) -> IrqId {
        IrqId::new((self.0 & 0x3ff) as u16)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpiError {
    NotSpi,
    InterruptUnavailable,
    UnsupportedTargetCpu,
    UnsupportedController,
    RedistributorUnavailable,
    WaitTimeout,
    NoSystemRegisters,
}

impl SpiError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotSpi => "interrupt ID is not an SPI",
            Self::InterruptUnavailable => "interrupt is not implemented by the controller",
            Self::UnsupportedController => "unavailable GIC layout or affinity routing",
            Self::RedistributorUnavailable => "no redistributor for boot CPU",
            Self::WaitTimeout => "GIC register update timed out",
            Self::NoSystemRegisters => "GICv3 system register interface unavailable",
            Self::UnsupportedTargetCpu => "only CPU 0 SPI routing is supported",
        }
    }
}

pub trait Controller: Sync {
    fn init_boot_cpu(&self, layout: GicLayout) -> Result<usize, SpiError>;
    fn enable_ppi(&self, irq: IrqId, priority: u8) -> Result<(), SpiError>;
    fn configure_enable_spi(
        &self,
        irq: IrqId,
        trigger: Trigger,
        cpu: u8,
        priority: u8,
    ) -> Result<(), SpiError>;
    /// Keep any edge raised by a rebuilt device while delivery was masked.
    fn reconfigure_enable_spi_preserving_pending(
        &self,
        irq: IrqId,
        trigger: Trigger,
        cpu: u8,
        priority: u8,
    ) -> Result<(), SpiError>;
    fn disable_and_clear_pending(&self, irq: IrqId) -> Result<(), SpiError>;
    fn acknowledge(&self) -> Option<IrqAck>;
    fn end(&self, acknowledge: IrqAck);
}

fn barrier() {
    unsafe {
        core::arch::asm!("dsb sy", "isb", options(nostack, preserves_flags));
    }
}
