// Shared by build.rs and the kernel. Keep the link address, direct map
// and private low virtual address window in sync for each RAM layout.
pub const RAM_START: usize = if cfg!(feature = "arm64-ram-at-2g") {
    2 << 30
} else {
    1 << 30
};
pub const KERNEL_START: usize = RAM_START + 0x80000;
