use super::{
    ARCHITECTURAL_INTERRUPT_LIMIT, Controller, FIRST_SPI_ID, GICD_CTLR, GICD_ICACTIVER,
    GICD_ICENABLER, GICD_ICFGR, GICD_ICPENDR, GICD_IPRIORITYR, GICD_ISENABLER, GICD_TYPER,
    GicLayout, IrqAck, IrqId, SpiError, Trigger, barrier, icfgr_with_trigger,
};
use crate::driver::mmio;

use bndroid_kernel::gic::{GICR_RD_BYTES, spi_affinity};
use core::{
    arch::asm,
    sync::atomic::{AtomicUsize, Ordering},
};

const IGROUPR: usize = 0x080;
const GICD_IROUTER: usize = 0x6000;
const GICD_RWP: u32 = 1 << 31;
const GICD_ARE_NS: u32 = 1 << 4;
const GICD_SINGLE_SECURITY: u32 = 1 << 6;
const GICR_TYPER: usize = 0x08;
const GICR_WAKER: usize = 0x14;
const GICR_RWP: u32 = 1 << 3;
const PROCESSOR_SLEEP: u32 = 1 << 1;
const CHILDREN_ASLEEP: u32 = 1 << 2;

pub struct GicV3 {
    distributor: usize,
    boot_rd: AtomicUsize,
}

impl GicV3 {
    /// # Safety
    /// The distributor and the redistributor range passed to init_boot_cpu
    /// must be permanent, platform-validated Device mappings. Only the boot
    /// CPU may call this driver. The firmware must allow ICC_* accesses at EL1.
    pub const unsafe fn new(distributor: usize) -> Self {
        Self {
            distributor,
            boot_rd: AtomicUsize::new(0),
        }
    }

    fn count(&self) -> usize {
        let typer = unsafe { mmio::read32(self.distributor + GICD_TYPER) };
        (((typer as usize & 31) + 1) * 32).min(ARCHITECTURAL_INTERRUPT_LIMIT)
    }

    fn wait_distributor(&self) -> Result<(), SpiError> {
        wait_clear(self.distributor + GICD_CTLR, GICD_RWP)
    }

    fn disable_spi(&self, irq: IrqId) -> Result<usize, SpiError> {
        let id = usize::from(irq.raw());
        if !(FIRST_SPI_ID..ARCHITECTURAL_INTERRUPT_LIMIT).contains(&id) {
            return Err(SpiError::NotSpi);
        }
        if id >= self.count() {
            return Err(SpiError::InterruptUnavailable);
        }
        write_irq_bit(self.distributor, GICD_ICENABLER, id);
        self.wait_distributor()?;
        Ok(id)
    }

    fn clear_spi(&self, id: usize) {
        write_irq_bit(self.distributor, GICD_ICPENDR, id);
        write_irq_bit(self.distributor, GICD_ICACTIVER, id);
        barrier();
    }

    fn route(
        &self,
        irq: IrqId,
        trigger: Trigger,
        cpu: u8,
        priority: u8,
        preserve_pending: bool,
    ) -> Result<(), SpiError> {
        if cpu != 0 {
            return Err(SpiError::UnsupportedTargetCpu);
        }
        let id = self.disable_spi(irq)?;
        let cfg = self.distributor + GICD_ICFGR + (id / 16) * 4;
        unsafe {
            let current = mmio::read32(cfg);
            let new = icfgr_with_trigger(current, id, trigger);
            if new != current {
                mmio::write32(cfg, new);
            }
            mmio::write64(
                self.distributor + GICD_IROUTER + 8 * id,
                spi_affinity(mpidr()),
            );
            mmio::write8(self.distributor + GICD_IPRIORITYR + id, priority);
        }
        if !preserve_pending {
            self.clear_spi(id);
        }
        barrier();
        write_irq_bit(self.distributor, GICD_ISENABLER, id);
        self.wait_distributor()?;
        barrier();
        Ok(())
    }
}

impl Controller for GicV3 {
    fn init_boot_cpu(&self, layout: GicLayout) -> Result<usize, SpiError> {
        if layout.distributor != self.distributor as u64 || layout.local == 0 {
            return Err(SpiError::UnsupportedController);
        }
        let rd = layout
            .redistributor(mpidr(), |at| unsafe { mmio::read64(at + GICR_TYPER) })
            .ok_or(SpiError::RedistributorUnavailable)?;
        enable_system_registers()?;
        let distributor = self.distributor;
        let ctlr = distributor + GICD_CTLR;
        let count = self.count();

        // Preserve ARE if firmware already enabled affinity routing. Clearing
        // it after enable is architecturally unpredictable.
        let control = unsafe { mmio::read32(ctlr) };
        unsafe { mmio::write32(ctlr, control & !0b111) };
        self.wait_distributor()?;
        unsafe { mmio::write32(ctlr, (control & !0b111) | GICD_ARE_NS) };
        self.wait_distributor()?;
        let are = unsafe { mmio::read32(ctlr) };
        if are & GICD_ARE_NS == 0 {
            return Err(SpiError::UnsupportedController);
        }
        for n in 1..count.div_ceil(32) {
            unsafe { mmio::write32(distributor + GICD_ICENABLER + n * 4, u32::MAX) };
        }
        self.wait_distributor()?;
        for n in 1..count.div_ceil(32) {
            reset_group(distributor, n);
        }
        // SGIs and PPIs belong to the selected CPU's SGI frame, never GICD.
        let sgi = rd + GICR_RD_BYTES;
        unsafe {
            let waker = mmio::read32(rd + GICR_WAKER);
            mmio::write32(rd + GICR_WAKER, waker & !PROCESSOR_SLEEP);
        }
        wait_clear(rd + GICR_WAKER, CHILDREN_ASLEEP)?;
        unsafe { mmio::write32(sgi + GICD_ICENABLER, u32::MAX) };
        wait_clear(rd, GICR_RWP)?;
        reset_group(sgi, 0);
        barrier();

        let group_one = if are & GICD_SINGLE_SECURITY != 0 {
            2
        } else {
            3
        };
        unsafe { mmio::write32(ctlr, are | group_one) };
        self.wait_distributor()?;
        // Use a combined priority drop and deactivation on ICC_EOIR1_EL1.
        unsafe {
            let ctl: u64;
            asm!("mrs {reg}, ICC_CTLR_EL1",reg=out(reg) ctl,options(nostack,preserves_flags));
            asm!("msr ICC_CTLR_EL1, {ctl}", "msr ICC_PMR_EL1, {pmr}", "msr ICC_BPR1_EL1, xzr",
                "isb", "msr ICC_IGRPEN1_EL1, {one}", "isb",
                ctl=in(reg) ctl & !2, pmr=in(reg) 0xff_u64, one=in(reg) 1_u64,
                options(nostack,preserves_flags));
        }
        self.boot_rd.store(rd, Ordering::Release);
        Ok(count)
    }

    fn enable_ppi(&self, irq: IrqId, priority: u8) -> Result<(), SpiError> {
        let rd = self.boot_rd.load(Ordering::Acquire);
        let id = usize::from(irq.raw());
        if !(16..FIRST_SPI_ID).contains(&id) || rd == 0 {
            return Err(SpiError::InterruptUnavailable);
        }
        let sgi = rd + GICR_RD_BYTES;
        unsafe { mmio::write8(sgi + GICD_IPRIORITYR + id, priority) };
        write_irq_bit(sgi, GICD_ICPENDR, id);
        write_irq_bit(sgi, GICD_ISENABLER, id);
        wait_clear(rd, GICR_RWP)?;
        barrier();
        Ok(())
    }

    fn configure_enable_spi(
        &self,
        irq: IrqId,
        trigger: Trigger,
        cpu: u8,
        priority: u8,
    ) -> Result<(), SpiError> {
        self.route(irq, trigger, cpu, priority, false)
    }

    fn reconfigure_enable_spi_preserving_pending(
        &self,
        irq: IrqId,
        trigger: Trigger,
        cpu: u8,
        priority: u8,
    ) -> Result<(), SpiError> {
        self.route(irq, trigger, cpu, priority, true)
    }

    fn disable_and_clear_pending(&self, irq: IrqId) -> Result<(), SpiError> {
        let id = self.disable_spi(irq)?;
        self.clear_spi(id);
        Ok(())
    }

    fn acknowledge(&self) -> Option<IrqAck> {
        let iar: u64;
        unsafe {
            asm!("mrs {id}, ICC_IAR1_EL1", "dsb sy", id=out(reg) iar, options(nostack,preserves_flags));
        }
        // Check the *entire* INTID before narrowing it. LPIs and special
        // responses must not alias our timer or a wired peripheral.
        (iar < ARCHITECTURAL_INTERRUPT_LIMIT as u64).then_some(IrqAck(iar as u32))
    }

    fn end(&self, acknowledge: IrqAck) {
        unsafe {
            asm!("dsb sy","msr ICC_EOIR1_EL1, {id}","isb",id=in(reg) u64::from(acknowledge.0),options(nostack,preserves_flags));
        }
    }
}

fn reset_group(base: usize, n: usize) {
    unsafe {
        mmio::write32(base + GICD_ICPENDR + n * 4, u32::MAX);
        mmio::write32(base + GICD_ICACTIVER + n * 4, u32::MAX);
        mmio::write32(base + IGROUPR + n * 4, u32::MAX);
    }
}

fn write_irq_bit(base: usize, offset: usize, id: usize) {
    unsafe { mmio::write32(base + offset + (id / 32) * 4, 1 << (id % 32)) };
}

fn wait_clear(address: usize, mask: u32) -> Result<(), SpiError> {
    for _ in 0..1_000_000 {
        if unsafe { mmio::read32(address) } & mask == 0 {
            return Ok(());
        }
        core::hint::spin_loop();
    }
    Err(SpiError::WaitTimeout)
}

fn mpidr() -> u64 {
    let value: u64;
    unsafe { asm!("mrs {id}, MPIDR_EL1",id=out(reg) value,options(nostack,preserves_flags)) };
    value
}

fn enable_system_registers() -> Result<(), SpiError> {
    let features: u64;
    unsafe {
        asm!("mrs {reg}, ID_AA64PFR0_EL1", reg=out(reg) features, options(nostack,preserves_flags))
    };
    if (features >> 24) & 15 == 0 {
        return Err(SpiError::NoSystemRegisters);
    }
    let read: u64;
    let enabled: u64;
    unsafe {
        asm!("mrs {reg}, ICC_SRE_EL1",reg=out(reg) read,options(nostack,preserves_flags));
        asm!("msr ICC_SRE_EL1, {sre}","isb","mrs {reg}, ICC_SRE_EL1",
            sre=in(reg) read|1,reg=out(reg) enabled,options(nostack,preserves_flags));
    }
    if enabled & 1 == 0 {
        return Err(SpiError::NoSystemRegisters);
    }
    unsafe {
        asm!(
            "msr ICC_IGRPEN1_EL1, xzr",
            "isb",
            options(nostack, preserves_flags)
        )
    };
    Ok(())
}
