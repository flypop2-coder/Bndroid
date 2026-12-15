unsafe extern "C" {
    static __kernel_start: u8;
    static __kernel_end: u8;
}

pub fn kernel_start() -> usize {
    core::ptr::addr_of!(__kernel_start) as usize
}

pub fn kernel_end() -> usize {
    core::ptr::addr_of!(__kernel_end) as usize
}

/// # Safety
/// Firmware provides a readable DTB at `address`. It must remain immutable
/// until the boot code finishes reading its contents.
pub unsafe fn device_tree<'a>(
    address: usize,
) -> Result<bndroid_kernel::fdt::Fdt<'a>, bndroid_kernel::fdt::FdtError> {
    use bndroid_kernel::fdt::{Fdt, FdtError};
    if address == 0 {
        return Err(FdtError::NullPointer);
    }
    address.checked_add(8).ok_or(FdtError::AddressTooLarge)?;
    let ptr = address as *const u8;
    let size = Fdt::declared_size(unsafe { core::slice::from_raw_parts(ptr, 8) })?;
    address.checked_add(size).ok_or(FdtError::AddressTooLarge)?;
    Fdt::parse(unsafe { core::slice::from_raw_parts(ptr, size) })
}
