//! Preserve old VMAs on rejected moves, retain permissions on success.
use super::{HUGE, INVALID, PAGE, PRIVATE, Region};
use bndroid_abi_probes::{errno, memory::UContext, rejected, report};
use libc::*;
use std::{
    mem, ptr,
    sync::atomic::{AtomicUsize, Ordering::SeqCst},
};
const NO_REPLACE: i32 = 0x100000;
const MAYMOVE: i32 = 1;
const FIXED: i32 = 2;
const MOVE: i32 = FIXED | MAYMOVE;
const ADDRESS: usize = 0x30_0000_0000;
static PROTECTED: AtomicUsize = AtomicUsize::new(0);
static WRITES: AtomicUsize = AtomicUsize::new(0);
unsafe extern "C" {
    fn mremap(old: *mut c_void, size: usize, new_size: usize, flags: i32, ...) -> *mut c_void;
}
extern "C" fn handler(sig: i32, info: *mut siginfo_t, ctx: *mut c_void) {
    // SAFETY: Validate the one deliberate protected store. The ARM64
    // instruction is exactly four bytes and the frame belongs to this thread.
    unsafe {
        if sig != SIGSEGV
            || info.is_null()
            || ctx.is_null()
            || (*info).si_code != 2
            || (*info).si_addr() as usize != PROTECTED.load(SeqCst)
        {
            _exit(99);
        }
        WRITES.fetch_add(1, SeqCst);
        (*ctx.cast::<UContext>()).machine.pc += 4;
    }
}
pub fn movable() {
    let old = Region::new(0, 3 * PAGE, PRIVATE);
    old.write(0, 0x5a);
    old.write(PAGE, 0x7b);
    old.protect(0, PAGE, PROT_READ);
    // SAFETY: The old guard retains the original range with a one-page
    // hole. The moved extent is released separately after shrinking.
    unsafe {
        let moved = mremap(old.base.cast(), PAGE, 2 * PAGE, MAYMOVE);
        assert_ne!(moved, MAP_FAILED);
        assert_ne!(moved, old.base.cast());
        let byte = moved.cast::<u8>();
        assert_eq!(
            (byte.read_volatile(), byte.add(PAGE).read_volatile()),
            (0x5a, 0)
        );
        rejected!(msync(old.base.cast(), PAGE, 0), ENOMEM);
        assert_eq!(old.read(PAGE), 0x7b);
        rejected!(getrandom(moved, 1, 0), EFAULT);
        assert_eq!(mremap(moved, 2 * PAGE, PAGE, 0), moved);
        assert_eq!(byte.read_volatile(), 0x5a);
        assert_eq!(mremap(moved, PAGE, HUGE, MAYMOVE), MAP_FAILED);
        assert_eq!(errno(), ENOMEM);
        assert_eq!(byte.read_volatile(), 0x5a);
        assert_eq!(munmap(moved, PAGE), 0);
    }
}
pub fn fixed() {
    let source = Region::new(0, 2 * PAGE, PRIVATE);
    let target = Region::new(ADDRESS, 4 * PAGE, PRIVATE | NO_REPLACE);
    assert_eq!(target.base as usize, ADDRESS);
    source.fill(0x53);
    target.fill(0x74);
    let src = source.base.cast::<c_void>();
    let dest = target.at(PAGE).cast::<c_void>();
    // SAFETY: Every successful replacement stays within one of the two
    // guard extents. The negative cases use the guest kernel's unmapped
    // range, misalignment, an overlap or an unsupported reservation.
    unsafe {
        for (from, to, flags, at, err) in [
            (PAGE, PAGE, FIXED, target.base, EINVAL),
            (2 * PAGE, PAGE, MOVE, source.at(PAGE), EINVAL),
            (PAGE, PAGE, MOVE, target.at(1), EINVAL),
            (
                PAGE,
                PAGE,
                MOVE,
                ptr::without_provenance_mut(INVALID),
                ENOMEM,
            ),
            (PAGE, HUGE, MOVE, target.base, ENOMEM),
        ] {
            assert_eq!(mremap(src, from, to, flags, at), MAP_FAILED);
            assert_eq!(errno(), err);
        }
        assert_eq!((source.read(0), source.read(PAGE)), (0x53, 0x53));
        assert_eq!((target.read(0), target.read(3 * PAGE)), (0x74, 0x74));
        source.protect(0, PAGE, PROT_READ);
        assert_eq!(mremap(src, PAGE, 2 * PAGE, MOVE, dest), dest);
        for i in 0..PAGE {
            assert_eq!(
                (target.read(PAGE + i), target.read(2 * PAGE + i)),
                (0x53, 0)
            );
        }
        assert_eq!(
            (target.read(0), target.read(3 * PAGE), source.read(PAGE)),
            (0x74, 0x74, 0x53)
        );
        rejected!(getrandom(dest, 1, 0), EFAULT);
        rejected!(mprotect(src, PAGE, PROT_READ), ENOMEM);
        let mut action: sigaction = mem::zeroed();
        let mut old = action;
        action.sa_sigaction = handler as *const () as usize;
        action.sa_flags = SA_SIGINFO;
        assert_eq!(sigemptyset(&mut action.sa_mask), 0);
        PROTECTED.store(dest as usize, SeqCst);
        assert_eq!(sigaction(SIGSEGV, &action, &mut old), 0);
        core::arch::asm!("strb {value:w}, [{p}]",p=in(reg)dest,value=in(reg)255u32,options(nostack,preserves_flags));
        assert_eq!(WRITES.load(SeqCst), 1);
        assert_eq!(target.read(PAGE), 0x53);
        assert_eq!(sigaction(SIGSEGV, &old, ptr::null_mut()), 0);
        assert_eq!(mremap(dest, 2 * PAGE, PAGE, MOVE, src), src);
        assert_eq!((source.read(0), source.read(PAGE)), (0x53, 0x53));
        assert_eq!(mremap(src, PAGE, PAGE, MOVE, dest), dest);
        assert_eq!(
            (target.read(PAGE), target.read(0), target.read(3 * PAGE)),
            (0x53, 0x74, 0x74)
        );
        rejected!(getrandom(dest, 1, 0), EFAULT);
        rejected!(mprotect(src, PAGE, PROT_READ), ENOMEM);
    }
    drop((source, target));
    report(
        "ART_REMAP_OK fixed=1 replaced=1 readonly=1 growth_zero=1 source_unmapped=1 atomic_failure=1",
    );
}
