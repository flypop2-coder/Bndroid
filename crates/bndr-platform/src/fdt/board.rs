use super::{
    Fdt, FdtError, FwCfgMmioRegion, VirtioMmioRegions, dt_string_equals, read_be_u32, read_be_u64,
    string_list_contains, walk::Event,
};
use crate::gic::{GicLayout, GicVersion};

pub const PL011: usize = 0x0900_0000;
pub const PL031: usize = 0x0901_0000;
pub const FW_CFG: usize = 0x0902_0000;
pub const VIRTIO_START: usize = 0x0a00_0000;
pub const VIRTIO_END: usize = VIRTIO_START + 32 * 0x200;
pub const VIRT_DIST: usize = 0x0800_0000;
pub const VIRT_CPU: usize = 0x0801_0000;
const VIRT_RD: u64 = 0x080a_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Board {
    Virt,
    Chenfeng,
    Cliffs,
    Unknown,
}

impl Board {
    pub fn accepts_gic(self, gic: GicLayout) -> bool {
        if !gic.valid() || gic.distributor_bytes != 0x10000 {
            return false;
        }
        match self {
            Self::Virt if gic.distributor == VIRT_DIST as u64 => match gic.version {
                GicVersion::V2 => gic.local == VIRT_CPU as u64 && gic.local_bytes == 0x10000,
                GicVersion::V3 => {
                    gic.local == VIRT_RD && gic.local_bytes <= 0xf60000 && gic.stride == 0
                }
            },
            Self::Chenfeng => {
                gic.version == GicVersion::V3
                    && gic.distributor == 0x1710_0000
                    && gic.local == 0x1718_0000
                    && gic.local_bytes == 0x20_0000
                    && gic.stride == 0x4_0000
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BoardInfo {
    pub board: Board,
    pub overlay: bool,
    pub uart: bool,
    pub rtc: bool,
}

#[derive(Default)]
struct Peripheral<'a> {
    compatible: Option<&'a [u8]>,
    status: Option<&'a [u8]>,
    reg: Option<&'a [u8]>,
}

fn set<'a>(dst: &mut Option<&'a [u8]>, value: &'a [u8]) -> Result<(), FdtError> {
    if dst.replace(value).is_some() {
        return Err(FdtError::InvalidToken);
    }
    Ok(())
}

impl Peripheral<'_> {
    fn matches(&self, kind: &[u8], address: usize) -> bool {
        self.compatible
            .is_some_and(|list| string_list_contains(list, kind))
            && self
                .status
                .is_none_or(|s| dt_string_equals(s, b"okay") || dt_string_equals(s, b"ok"))
            && self.reg.is_some_and(|reg| {
                reg.len() == 16
                    && read_be_u64(reg, 0) == address as u64
                    && read_be_u64(reg, 8) == 0x1000
            })
    }
}

impl Fdt<'_> {
    pub fn board_info(&self) -> Result<BoardInfo, FdtError> {
        let (mut compatible, mut model, mut soc, mut board, mut device) =
            (None, None, None, None, None);
        let (mut addr, mut size) = (None, None);
        let mut peripheral = Peripheral::default();
        let mut info = BoardInfo {
            board: Board::Unknown,
            overlay: false,
            uart: false,
            rtc: false,
        };
        self.walk(|depth, event| {
            match (depth, event) {
                (0, Event::Property(key, value)) => match key {
                    b"compatible" => set(&mut compatible, value)?,
                    b"model" => set(&mut model, value)?,
                    b"#address-cells" => set(&mut addr, value)?,
                    b"#size-cells" => set(&mut size, value)?,
                    b"qcom,msm-id" => set(&mut soc, value)?,
                    b"qcom,board-id" => set(&mut board, value)?,
                    b"xiaomi,miboard-id" => set(&mut device, value)?,
                    _ => {}
                },
                (1, Event::Begin(name)) => {
                    info.overlay |= name.starts_with(b"fragment@") || name == b"__fixups__";
                    peripheral = Peripheral::default();
                }
                (1, Event::Property(key, value)) => match key {
                    b"compatible" => set(&mut peripheral.compatible, value)?,
                    b"reg" => set(&mut peripheral.reg, value)?,
                    b"status" => set(&mut peripheral.status, value)?,
                    _ => {}
                },
                (1, Event::End) => {
                    info.uart |= peripheral.matches(b"arm,pl011", PL011);
                    info.rtc |= peripheral.matches(b"arm,pl031", PL031);
                }
                _ => {}
            }
            Ok(())
        })?;
        let wide = addr == Some(&2u32.to_be_bytes()[..]) && size == Some(&2u32.to_be_bytes()[..]);
        if !wide {
            info.uart = false;
            info.rtc = false;
        }
        let ids = soc.unwrap_or_default();
        let compatible = compatible.unwrap_or_default();
        info.board = if wide
            && !info.overlay
            && dt_string_equals(compatible, b"linux,dummy-virt")
            && device.is_none()
            && board.is_none()
            && soc.is_none()
        {
            Board::Virt
        } else if string_list_contains(compatible, b"qcom,cliffs")
            && model.is_some_and(|m| {
                dt_string_equals(m, b"Qualcomm Technologies, Inc. Chenfeng based on SM8635")
            })
            && matches!(ids.len(), 8 | 16)
            && ids
                .chunks_exact(8)
                .all(|id| matches!(read_be_u32(id, 0), 614 | 632) && read_be_u32(id, 4) == 0x10000)
            && board == Some(&(8u64 << 32).to_be_bytes()[..])
            && device == Some(&(9u64 << 32).to_be_bytes()[..])
        {
            Board::Chenfeng
        } else if string_list_contains(compatible, b"qcom,cliffs") {
            Board::Cliffs
        } else {
            Board::Unknown
        };
        Ok(info)
    }
}

pub fn virt_transports(
    cfg: Option<FwCfgMmioRegion>,
    devices: &VirtioMmioRegions,
) -> Result<(), FdtError> {
    if cfg.is_some_and(|r| r.start != FW_CFG || r.size != 24 || !r.dma_coherent) {
        return Err(FdtError::InvalidFwCfgMmioReg);
    }
    let mut slots = 0u32;
    for d in devices {
        if !(VIRTIO_START..VIRTIO_END).contains(&d.start)
            || !d.start.is_multiple_of(0x200)
            || d.size != 0x200
        {
            return Err(FdtError::InvalidVirtioMmioReg);
        }
        let idx = (d.start - VIRTIO_START) / 0x200;
        if slots & (1 << idx) != 0 || d.interrupts.is_some_and(|irq| irq.id as usize != idx + 48) {
            return Err(FdtError::InvalidVirtioMmioInterrupts);
        }
        slots |= 1 << idx;
    }
    Ok(())
}
