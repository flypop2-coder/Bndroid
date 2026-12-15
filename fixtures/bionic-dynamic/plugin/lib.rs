//! Test real dynamic ELF TLS resolved by linker64 for a dlopen'd DSO.
#![no_std]
#[macro_use]
#[path = "../../support/bionic.rs"]
mod abi;
use core::{
    arch::global_asm,
    sync::atomic::{
        AtomicBool,
        Ordering::{Acquire, Release},
    },
};

static READY: AtomicBool = AtomicBool::new(false);
extern "C" fn init() {
    READY.store(true, Release);
}
extern "C" fn fini() {
    // SAFETY: the immutable message is NUL-terminated.
    unsafe {
        libc::puts(c"DYNAMIC_PLUGIN_UNLOADED".as_ptr());
    }
}
hooks!(init, fini);

// The descriptor is relocated by the Android linker, even if the plugin
// was loaded after threads started. Follow the AArch64 TLSDESC convention.
global_asm!(
    r#"
.pushsection .tbss,"awT",%nobits
.balign 4
.type calls, %tls_object
calls:
.zero 4
.size calls, 4
.popsection
.pushsection .text
.balign 4
.hidden calls_address
.type calls_address,%function
calls_address:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    adrp x0, :tlsdesc:calls
    ldr x1, [x0, :tlsdesc_lo12:calls]
    add x0, x0, :tlsdesc_lo12:calls
    .tlsdesccall calls
    blr x1
    mrs x1, tpidr_el0
    add x0, x1, x0
    ldp x29, x30, [sp], #16
    ret
.size calls_address, .-calls_address
.popsection
"#
);
unsafe extern "C" {
    fn calls_address() -> *mut i32;
}

#[unsafe(no_mangle)]
pub extern "C" fn bndroid_plugin_compute(value: i32) -> i32 {
    if !READY.load(Acquire) {
        return -1;
    }
    // SAFETY: the aligned word is local to the calling thread and
    // remains live for the duration of this synchronous plugin call.
    unsafe {
        let ptr = calls_address();
        let calls = ptr.read_volatile();
        ptr.write_volatile(calls.wrapping_add(1));
        value.wrapping_add(36).wrapping_add(calls)
    }
}
