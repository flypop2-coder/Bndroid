//! Interrupt-controller layout and register calculations shared by boot and IRQ code.
//! This module has no register access, so firmware inputs can be checked on the host.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GicVersion {
    V2,
    V3,
}

impl GicVersion {
    pub const fn name(self) -> &'static str {
        match self {
            Self::V2 => "gicv2",
            Self::V3 => "gicv3",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GicLayout {
    pub version: GicVersion,
    pub distributor: u64,
    pub distributor_bytes: u64,
    /// CPU interface on GICv2, first redistributor frame on GICv3.
    pub local: u64,
    pub local_bytes: u64,
    /// Zero selects the architectural frame size reported by each GICR_TYPER.
    pub stride: u64,
}

pub const GICR_RD_BYTES: usize = 0x10000;
pub const GICR_FRAME_BYTES: usize = 2 * GICR_RD_BYTES;
pub const GICR_TYPER_LAST: u64 = 1 << 4;
const GICR_TYPER_VLPIS: u64 = 1 << 1;

impl GicLayout {
    pub fn valid(self) -> bool {
        let Some(end) = self.distributor.checked_add(self.distributor_bytes) else {
            return false;
        };
        let Some(local_end) = self.local.checked_add(self.local_bytes) else {
            return false;
        };
        if self.distributor < local_end && self.local < end {
            return false;
        }
        let aligned = |n: u64, alignment: u64| n.is_multiple_of(alignment);
        match self.version {
            GicVersion::V2 => {
                self.stride == 0
                    && self.distributor_bytes >= 0x1000
                    && self.local_bytes >= 0x1000
                    && aligned(self.distributor, 0x1000)
                    && aligned(self.local, 0x1000)
            }
            GicVersion::V3 => {
                let granule = GICR_RD_BYTES as u64;
                let minimum = GICR_FRAME_BYTES as u64;
                self.distributor_bytes >= granule
                    && self.local_bytes >= minimum
                    && aligned(self.distributor, granule)
                    && aligned(self.local, granule)
                    && aligned(self.local_bytes, granule)
                    && (self.stride == 0
                        || (self.stride >= minimum
                            && self.stride <= self.local_bytes
                            && aligned(self.stride, granule)))
            }
        }
    }

    /// Select the RD/SGI pair for this CPU. Check bounds *before* every
    /// register read. The optional extra VLPI frames must not be mistaken
    /// for another CPU's redistributor.
    pub fn redistributor(
        self,
        mpidr: u64,
        mut read_typer: impl FnMut(usize) -> u64,
    ) -> Option<usize> {
        if self.version != GicVersion::V3 || !self.valid() {
            return None;
        }
        let mut at = usize::try_from(self.local).ok()?;
        let limit = at.checked_add(usize::try_from(self.local_bytes).ok()?)?;
        let stride = usize::try_from(self.stride).ok()?;
        while at.checked_add(GICR_FRAME_BYTES)? <= limit {
            let typer = read_typer(at);
            let frames = if typer & GICR_TYPER_VLPIS == 0 { 2 } else { 4 };
            let bytes = frames * GICR_RD_BYTES;
            if at.checked_add(bytes)? > limit || (stride != 0 && stride < bytes) {
                return None;
            }
            if (typer >> 32) as u32 == rd_affinity(mpidr) {
                return Some(at);
            }
            if typer & GICR_TYPER_LAST != 0 {
                break;
            }
            at = at.checked_add(stride.max(bytes))?;
        }
        None
    }
}

/// GICD_IROUTER, IRM=0. Strip RES1, U, MT and all other non-affinity bits.
pub const fn spi_affinity(mpidr: u64) -> u64 {
    mpidr & 0x00ff_00ff_ffff
}

pub const fn rd_affinity(mpidr: u64) -> u32 {
    let affinity = spi_affinity(mpidr);
    ((affinity >> 8) as u32 & 0xff00_0000) | (affinity as u32 & 0x00ff_ffff)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trigger {
    LevelHigh,
    EdgeRising,
}

pub const fn icfgr_with_trigger(configuration: u32, id: usize, trigger: Trigger) -> u32 {
    let edge_bit = 1 << ((id % 16) * 2 + 1);
    match trigger {
        Trigger::LevelHigh => configuration & !edge_bit,
        Trigger::EdgeRising => configuration | edge_bit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUT: GicLayout = GicLayout {
        version: GicVersion::V3,
        distributor: 0x1710_0000,
        distributor_bytes: 0x10000,
        local: 0x1718_0000,
        local_bytes: 0x20_0000,
        stride: 0x40000,
    };

    #[test]
    fn routes_affinities_without_mpidr_control_bits() {
        let id = 0x1234_56ab_ff34_5678;
        assert_eq!(spi_affinity(id), 0xab_0034_5678);
        assert_eq!(rd_affinity(id), 0xab34_5678);
    }

    #[test]
    fn uses_padded_stride_and_stops_after_last_rd() {
        let index = |base| (base - LAYOUT.local as usize) / 0x40000;
        let read = |base| {
            let index = index(base);
            assert!(index < 8);
            (index as u64) << 32 | if index == 7 { GICR_TYPER_LAST } else { 0 }
        };
        assert_eq!(LAYOUT.redistributor(7, read), Some(0x1734_0000));
        assert_eq!(LAYOUT.redistributor(8, read), None);
        let mut count = 0;
        assert_eq!(
            LAYOUT.redistributor(1, |_| {
                count += 1;
                GICR_TYPER_LAST
            }),
            None
        );
        assert_eq!(count, 1);
    }

    #[test]
    fn skips_vlpi_frames_and_never_reads_past_range() {
        let layout = GicLayout {
            local_bytes: 0x60000,
            stride: 0,
            ..LAYOUT
        };
        let read = |at| match at {
            0x1718_0000 => GICR_TYPER_VLPIS,
            0x171c_0000 => 1 << 32,
            _ => panic!("read outside a valid RD frame"),
        };
        assert_eq!(layout.redistributor(1, read), Some(0x171c_0000));
        assert_eq!(layout.redistributor(2, read), None);
        let truncated = GicLayout {
            local_bytes: 0x20000,
            ..layout
        };
        assert_eq!(truncated.redistributor(0, read), None);
        assert_eq!(
            GicLayout {
                stride: 0x20000,
                ..layout
            }
            .redistributor(1, read),
            None
        );
    }

    #[test]
    fn rejects_wrapping_overlapping_and_truncated_ranges() {
        for layout in [
            GicLayout {
                local: u64::MAX - 65535,
                ..LAYOUT
            },
            GicLayout {
                distributor: LAYOUT.local,
                ..LAYOUT
            },
            GicLayout {
                local_bytes: 65536,
                ..LAYOUT
            },
            GicLayout {
                stride: 0x30001,
                ..LAYOUT
            },
            GicLayout {
                distributor_bytes: 0,
                ..LAYOUT
            },
        ] {
            assert!(
                layout
                    .redistributor(0, |_| panic!("invalid MMIO"))
                    .is_none()
            );
        }
    }
}

#[cfg(test)]
mod trigger_tests {
    use super::{Trigger, icfgr_with_trigger};

    #[test]
    fn edge_trigger_sets_only_the_selected_edge_bit() {
        let original = 0x5a5a_a525;
        let updated = icfgr_with_trigger(original, 35, Trigger::EdgeRising);
        let selected_edge_bit = 1 << 7;
        assert_eq!(updated, original | selected_edge_bit);
        assert_eq!(updated & !selected_edge_bit, original & !selected_edge_bit);
    }

    #[test]
    fn level_trigger_clears_only_the_selected_edge_bit() {
        let original = u32::MAX;
        let updated = icfgr_with_trigger(original, 47, Trigger::LevelHigh);
        let selected_edge_bit = 1 << 31;
        assert_eq!(updated, original & !selected_edge_bit);
        assert_eq!(updated & !selected_edge_bit, original & !selected_edge_bit);
    }

    #[test]
    fn trigger_encoding_uses_the_interrupt_index_within_its_register() {
        assert_eq!(
            icfgr_with_trigger(0, 32, Trigger::EdgeRising),
            icfgr_with_trigger(0, 48, Trigger::EdgeRising)
        );
        assert_eq!(icfgr_with_trigger(0, 32, Trigger::EdgeRising), 1 << 1);
    }
}
