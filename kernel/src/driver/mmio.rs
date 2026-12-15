//! Single-register device accesses. LLVM can turn volatile accesses in loops
//! into post-indexed instructions. Their stage-2 abort has no valid instruction
//! syndrome for an AArch64 hypervisor to emulate. Keep the address in one
//! register, with no writeback, and retain the compiler memory barrier.
use core::arch::asm;

/// # Safety
/// The caller must provide a mapped device register readable as a byte.
pub unsafe fn read8(address: usize) -> u8 {
    let value: u32;
    unsafe {
        asm!("ldrb {value:w}, [{address}]", value = out(reg) value,
             address = in(reg) address, options(nostack, preserves_flags));
    }
    value as u8
}

/// # Safety
/// The caller must provide a mapped device register writable as a byte.
pub unsafe fn write8(address: usize, value: u8) {
    unsafe {
        asm!("strb {value:w}, [{address}]", value = in(reg) u32::from(value),
             address = in(reg) address, options(nostack, preserves_flags));
    }
}

/// # Safety
/// The caller must provide an aligned, mapped 32-bit device register.
pub unsafe fn read32(address: usize) -> u32 {
    let value: u32;
    unsafe {
        asm!("ldr {value:w}, [{address}]", value = out(reg) value,
             address = in(reg) address, options(nostack, preserves_flags));
    }
    value
}

/// # Safety
/// The caller must provide an aligned, writable 32-bit device register.
pub unsafe fn write32(address: usize, value: u32) {
    unsafe {
        asm!("str {value:w}, [{address}]", value = in(reg) value,
             address = in(reg) address, options(nostack, preserves_flags));
    }
}

/// # Safety
/// The caller must provide an aligned, mapped 64-bit device register.
pub unsafe fn read64(address: usize) -> u64 {
    let value: u64;
    unsafe {
        asm!("ldr {value}, [{address}]", value = out(reg) value,
             address = in(reg) address, options(nostack, preserves_flags));
    }
    value
}

/// # Safety
/// The caller must provide an aligned, writable 64-bit device register.
pub unsafe fn write64(address: usize, value: u64) {
    unsafe {
        asm!("str {value}, [{address}]", value = in(reg) value,
             address = in(reg) address, options(nostack, preserves_flags));
    }
}
