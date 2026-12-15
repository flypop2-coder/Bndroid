//! Only target ABI glue shared by the two Bionic executables and their DSO.
//! No guest-side Bndroid code can be linked into a consumer of its ABI.

macro_rules! hooks {
    ($init:ident, $fini:ident) => {
        #[used]
        #[unsafe(link_section = ".init_array")]
        static INIT: extern "C" fn() = $init;
        #[used]
        #[unsafe(link_section = ".fini_array")]
        static FINI: extern "C" fn() = $fini;
    };
}

// Stable Rust's thread_local! requires a runtime. These executable-only
// words must be real ELF PT_TLS inputs visible to the unmodified NDK CRT.
// Name them locally to prevent interposition by the plugin.
#[allow(unused_macros)]
macro_rules! tls_word {
    ($name:ident, $section:literal, $value:literal) => {
        core::arch::global_asm!(concat!(
            ".pushsection ", $section, ",\"awT\"\n.balign 4\n",
            ".type ", stringify!($name), ", %tls_object\n",
            stringify!($name), ":\n.word ", stringify!($value), "\n",
            ".size ", stringify!($name), ", 4\n.popsection"
        ));
        fn $name() -> *mut i32 {
            let address;
            // SAFETY: local-exec relocation into this thread's four-byte
            // aligned TLS block. Only invoked after CRT initialization.
            unsafe {
                core::arch::asm!(
                    "mrs {addr}, tpidr_el0",
                    concat!("add {addr}, {addr}, :tprel_hi12:", stringify!($name)),
                    concat!("add {addr}, {addr}, :tprel_lo12_nc:", stringify!($name)),
                    addr = out(reg) address,
                    options(nostack, preserves_flags)
                );
            }
            address
        }
    };
}
