use super::{
    ARCHITECTURAL_INTERRUPT_LIMIT, Controller, FIRST_SPI_ID, GICD_CTLR, GICD_ICACTIVER,
    GICD_ICENABLER, GICD_ICFGR, GICD_ICPENDR, GICD_IPRIORITYR, GICD_ISENABLER, GICD_TYPER,
    GicLayout, IrqAck, IrqId, SpiError, Trigger, barrier, icfgr_with_trigger,
};
use crate::driver::mmio;

const GICD_ITARGETSR: usize = 0x800;
const GICC_CTLR: usize = 0x000;
const GICC_PMR: usize = 0x004;
const GICC_BPR: usize = 0x008;
const GICC_IAR: usize = 0x00c;
const GICC_EOIR: usize = 0x010;

pub struct GicV2 {
    distributor: usize,
    cpu_interface: usize,
}

impl GicV2 {
    /// # Safety
    ///
    /// Both addresses must be valid, mapped GICv2 MMIO regions for the entire
    /// lifetime of the returned controller. This M1 driver assumes the QEMU
    /// `secure=off` programming model; it does not configure Group1NS.
    pub const unsafe fn new(distributor: usize, cpu_interface: usize) -> Self {
        Self {
            distributor,
            cpu_interface,
        }
    }

    fn validate_spi(&self, irq: IrqId) -> Result<usize, SpiError> {
        let id = irq.raw() as usize;
        if !(FIRST_SPI_ID..ARCHITECTURAL_INTERRUPT_LIMIT).contains(&id) {
            return Err(SpiError::NotSpi);
        }
        if id >= self.implemented_interrupt_count() {
            return Err(SpiError::InterruptUnavailable);
        }
        Ok(id)
    }

    fn implemented_interrupt_count(&self) -> usize {
        ((((self.read_distributor(GICD_TYPER) & 0x1f) + 1) * 32) as usize)
            .min(ARCHITECTURAL_INTERRUPT_LIMIT)
    }

    fn read_distributor(&self, offset: usize) -> u32 {
        unsafe { mmio::read32(self.distributor + offset) }
    }

    fn write_distributor(&self, offset: usize, value: u32) {
        unsafe {
            mmio::write32(self.distributor + offset, value);
        }
    }

    fn write_distributor_byte(&self, offset: usize, value: u8) {
        unsafe {
            mmio::write8(self.distributor + offset, value);
        }
    }

    fn read_cpu(&self, offset: usize) -> u32 {
        unsafe { mmio::read32(self.cpu_interface + offset) }
    }

    fn write_cpu(&self, offset: usize, value: u32) {
        unsafe {
            mmio::write32(self.cpu_interface + offset, value);
        }
    }
}

impl Controller for GicV2 {
    fn init_boot_cpu(&self, _: GicLayout) -> Result<usize, SpiError> {
        self.write_distributor(GICD_CTLR, 0);
        self.write_cpu(GICC_CTLR, 0);

        let interrupt_count = self.implemented_interrupt_count();
        let register_count = interrupt_count.div_ceil(32);

        // SGIs (0..15) remain enabled by architecture; reset all PPIs and SPIs.
        self.write_distributor(GICD_ICENABLER, 0xffff_0000);
        self.write_distributor(GICD_ICPENDR, 0xffff_0000);
        self.write_distributor(GICD_ICACTIVER, 0xffff_0000);
        for register in 1..register_count {
            self.write_distributor(GICD_ICENABLER + register * 4, u32::MAX);
            self.write_distributor(GICD_ICPENDR + register * 4, u32::MAX);
            self.write_distributor(GICD_ICACTIVER + register * 4, u32::MAX);
        }

        self.write_cpu(GICC_PMR, 0xff);
        self.write_cpu(GICC_BPR, 0);
        self.write_cpu(GICC_CTLR, 1);
        self.write_distributor(GICD_CTLR, 1);
        barrier();
        Ok(interrupt_count)
    }

    fn enable_ppi(&self, irq: IrqId, priority: u8) -> Result<(), SpiError> {
        let id = irq.raw() as usize;
        if !(16..FIRST_SPI_ID).contains(&id) {
            return Err(SpiError::InterruptUnavailable);
        }

        self.write_distributor_byte(GICD_IPRIORITYR + id, priority);
        self.write_distributor(GICD_ICPENDR + (id / 32) * 4, 1 << (id % 32));
        self.write_distributor(GICD_ISENABLER + (id / 32) * 4, 1 << (id % 32));
        barrier();
        Ok(())
    }

    /// Configures and enables one GICv2 shared peripheral interrupt.
    ///
    /// Bndroid is currently single-core, so the checked target CPU must be
    /// zero. The update deliberately disables the source before changing its
    /// trigger and routing fields, then drops any stale pending/active state
    /// before enabling it again.
    fn configure_enable_spi(
        &self,
        irq: IrqId,
        trigger: Trigger,
        cpu: u8,
        priority: u8,
    ) -> Result<(), SpiError> {
        let id = self.validate_spi(irq)?;
        if cpu != 0 {
            return Err(SpiError::UnsupportedTargetCpu);
        }

        let register_bit = 1 << (id % 32);
        self.write_distributor(GICD_ICENABLER + (id / 32) * 4, register_bit);

        let configuration_offset = GICD_ICFGR + (id / 16) * 4;
        let configuration = self.read_distributor(configuration_offset);
        self.write_distributor(
            configuration_offset,
            icfgr_with_trigger(configuration, id, trigger),
        );

        // GICD_ITARGETSR and GICD_IPRIORITYR are byte-addressable. A target
        // mask of bit 0 routes this SPI to the only supported CPU.
        self.write_distributor_byte(GICD_ITARGETSR + id, 1);
        self.write_distributor_byte(GICD_IPRIORITYR + id, priority);

        self.write_distributor(GICD_ICPENDR + (id / 32) * 4, register_bit);
        self.write_distributor(GICD_ICACTIVER + (id / 32) * 4, register_bit);
        self.write_distributor(GICD_ISENABLER + (id / 32) * 4, register_bit);
        barrier();
        Ok(())
    }

    /// Reconfigures and reenables an SPI without discarding an edge that may
    /// have arrived while the source was disabled.
    ///
    /// Recovery callers must first use [`Self::disable_and_clear_pending`]
    /// exactly once, while the old device epoch is still quiesced. From this
    /// point onward ICPENDR/ICACTIVER must not be written: an edge raised by
    /// the rebuilt device before or during this method is valid new-epoch
    /// evidence and must remain pending until the logical IRQ gate commits.
    fn reconfigure_enable_spi_preserving_pending(
        &self,
        irq: IrqId,
        trigger: Trigger,
        cpu: u8,
        priority: u8,
    ) -> Result<(), SpiError> {
        let id = self.validate_spi(irq)?;
        if cpu != 0 {
            return Err(SpiError::UnsupportedTargetCpu);
        }

        let register_bit = 1 << (id % 32);
        self.write_distributor(GICD_ICENABLER + (id / 32) * 4, register_bit);

        let configuration_offset = GICD_ICFGR + (id / 16) * 4;
        let configuration = self.read_distributor(configuration_offset);
        self.write_distributor(
            configuration_offset,
            icfgr_with_trigger(configuration, id, trigger),
        );
        self.write_distributor_byte(GICD_ITARGETSR + id, 1);
        self.write_distributor_byte(GICD_IPRIORITYR + id, priority);

        // Deliberately do not touch ICPENDR or ICACTIVER here. The matching
        // disable path already retired the old epoch, and clearing either bit
        // now would lose a legitimate edge from the rebuilt device.
        self.write_distributor(GICD_ISENABLER + (id / 32) * 4, register_bit);
        barrier();
        Ok(())
    }

    /// Prevents a peripheral from raising a new SPI and retires all pending or
    /// active delivery state from the old device epoch.
    #[allow(dead_code)]
    fn disable_and_clear_pending(&self, irq: IrqId) -> Result<(), SpiError> {
        let id = self.validate_spi(irq)?;
        let register_bit = 1 << (id % 32);
        self.write_distributor(GICD_ICENABLER + (id / 32) * 4, register_bit);
        self.write_distributor(GICD_ICPENDR + (id / 32) * 4, register_bit);
        self.write_distributor(GICD_ICACTIVER + (id / 32) * 4, register_bit);
        barrier();
        Ok(())
    }

    fn acknowledge(&self) -> Option<IrqAck> {
        let acknowledge = IrqAck(self.read_cpu(GICC_IAR));
        (usize::from(acknowledge.id().raw()) < ARCHITECTURAL_INTERRUPT_LIMIT).then_some(acknowledge)
    }

    fn end(&self, acknowledge: IrqAck) {
        self.write_cpu(GICC_EOIR, acknowledge.0);
        barrier();
    }
}
