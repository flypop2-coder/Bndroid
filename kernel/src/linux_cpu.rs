//! The Linux single-vCPU profile exposes only stateless Arm instructions and
//! the FP/SIMD state preserved by TrapFrame. Keep auxv and procfs in sync.
use crate::linux_proc::Text;
use alloc::vec::Vec;
use core::fmt::Write;

const FEATURES: &[(u32, &str)] = &[
    (0, "fp"),
    (1, "asimd"),
    (3, "aes"),
    (4, "pmull"),
    (5, "sha1"),
    (6, "sha2"),
    (7, "crc32"),
    (8, "atomics"),
    (9, "fphp"),
    (10, "asimdhp"),
    (12, "asimdrdm"),
    (17, "sha3"),
    (20, "asimddp"),
    (21, "sha512"),
];

#[derive(Clone, Copy)]
pub struct Cpu {
    midr: u32,
    pub hwcap: u64,
}

impl Cpu {
    /// Decode the registers presented by the virtual CPU. Unknown or reserved
    /// field values do not imply a feature. In particular, CPUID needs EL0
    /// register access and SVE needs additional context switch state.
    pub fn from_registers(midr: u64, pfr0: u64, isar0: u64) -> Self {
        let fp = (pfr0 >> 16) & 15;
        let simd = (pfr0 >> 20) & 15;
        let field = |shift: u32| (isar0 >> shift) & 15;
        let mut hwcap = 0;
        let mut add = |bit: u32, supported: bool| hwcap |= u64::from(supported) << bit;
        add(0, fp <= 1);
        add(1, simd <= 1);
        add(7, field(16) == 1);
        add(8, matches!(field(20), 2 | 3));
        add(9, fp == 1);
        if simd <= 1 {
            add(3, matches!(field(4), 1 | 2));
            add(4, field(4) == 2);
            add(5, field(8) == 1);
            add(6, matches!(field(12), 1 | 2));
            add(10, simd == 1);
            add(12, field(28) == 1);
            add(17, field(32) == 1);
            add(20, field(44) == 1);
            add(21, field(12) == 2);
        }
        Self {
            midr: midr as u32,
            hwcap,
        }
    }

    pub fn cpuinfo(self) -> Result<Vec<u8>, i64> {
        let mut text = Text::new();
        text.write_str("processor\t: 0\nFeatures\t:")
            .map_err(|_| 12)?;
        for &(bit, name) in FEATURES {
            if self.hwcap & (1 << bit) != 0 {
                write!(text, " {name}").map_err(|_| 12)?;
            }
        }
        let id = self.midr;
        writeln!(text, "\nCPU implementer\t: 0x{:02x}\nCPU architecture: 8\nCPU variant\t: 0x{:x}\nCPU part\t: 0x{:03x}\nCPU revision\t: {}\n",
                 id >> 24, (id >> 20) & 15, (id >> 4) & 0xfff, id & 15).map_err(|_| 12)?;
        Ok(text.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_names_and_auxv_follow_the_same_guest_registers() {
        let cpu = Cpu::from_registers(0x413f_d075, 0x11_0000, 0x1001_1021_2120);
        let bytes = cpu.cpuinfo().unwrap();
        let s = core::str::from_utf8(&bytes).unwrap();
        assert!(s.contains("Features\t: fp asimd aes pmull sha1 sha2 crc32 atomics fphp asimdhp asimdrdm sha3 asimddp sha512\n"));
        assert!(s.contains("CPU implementer\t: 0x41\n"));
        assert!(s.contains("CPU variant\t: 0x3\nCPU part\t: 0xd07\nCPU revision\t: 5\n"));
        assert_eq!(cpu.hwcap.count_ones() as usize, FEATURES.len());
        assert_eq!(cpu.hwcap & ((1 << 2) | (1 << 11) | (1 << 22)), 0);
        assert_eq!(Cpu::from_registers(0, 0, 0).hwcap, 3);
        assert_eq!(Cpu::from_registers(0, u64::MAX, u64::MAX).hwcap, 0);
        assert_eq!(Cpu::from_registers(0, 0, 0x1010).hwcap, 3 | 8 | 64);
    }
}
