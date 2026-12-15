//! Exercise the same immutable Bionic mapping and descriptor APIs as ART.
use bndroid_abi_probes::{Fd, memory::*, rejected, report};
use libc::*;
use std::{
    ffi::CStr,
    mem,
    sync::atomic::{AtomicUsize, Ordering::SeqCst},
};
const ASHMEM_GET_SIZE: i32 = 0x7704;
static FAULT: AtomicUsize = AtomicUsize::new(0);
static EXPECTED: AtomicUsize = AtomicUsize::new(0);
const SEGV_ACCERR: i32 = 2;
extern "C" fn handler(signal: i32, info: *mut siginfo_t, context: *mut c_void) {
    let step = FAULT.load(SeqCst);
    let expected = if step < 2 {
        (SIGSEGV, SEGV_ACCERR)
    } else {
        (SIGBUS, BUS_ADRERR)
    };
    // SAFETY: Bionic supplies a signal frame. Each expected access is
    // a single arm64 instruction or a call to the non-executable alias.
    unsafe {
        if step >= 4
            || info.is_null()
            || context.is_null()
            || expected != (signal, (*info).si_code)
            || (*info).si_addr() as usize != EXPECTED.load(SeqCst)
        {
            _exit(90);
        }
        let state = &mut (*context.cast::<UContext>()).machine;
        state.pc = if step == 1 {
            state.regs[30]
        } else {
            state.pc + 4
        };
        FAULT.store(step + 1, SeqCst);
    }
}

fn metadata() -> (Fd, Fd) {
    // SAFETY: initialized records and NUL-terminated names, except for the
    // explicit invalid guest address never accessed by this process.
    unsafe {
        let mut system: utsname = mem::zeroed();
        assert_eq!(uname(&mut system), 0);
        assert_eq!(
            CStr::from_ptr(system.release.as_ptr()),
            c"4.14.0-bndroid-abi"
        );
        rejected!(syscall(SYS_memfd_create, c"invalid".as_ptr(), 4), EINVAL);
        rejected!(syscall(SYS_memfd_create, 0x4008_0000usize, 0), EFAULT);
        let mut long = [b'a'; 251];
        long[250] = 0;
        rejected!(syscall(SYS_memfd_create, long.as_ptr(), 0), EINVAL);
        let fd = file(c"bndroid-code", MFD_ALLOW_SEALING | MFD_CLOEXEC);
        assert_eq!(fd.flags(F_GETFD), FD_CLOEXEC);
        assert_eq!(fd.flags(F_GET_SEALS), 0);
        let alias = fd.duplicate();
        assert_eq!(alias.flags(F_GETFD), 0);
        resize(&fd, 2 * PAGE);
        assert_eq!(ioctl(alias.raw(), ASHMEM_GET_SIZE), 2 * PAGE as i32);
        rejected!(ioctl(STDOUT_FILENO, ASHMEM_GET_SIZE), ENOTTY);
        let st = status(&alias);
        assert_eq!(st.st_mode & S_IFMT, S_IFREG);
        assert_eq!(st.st_size, 2 * PAGE as i64);
        assert_eq!((st.st_uid, st.st_gid, st.st_nlink), (getuid(), getgid(), 0));
        let mut fs: statfs = mem::zeroed();
        assert_eq!(fstatfs(fd.raw(), &mut fs), 0);
        assert_eq!((fs.f_type, fs.f_bsize), (0x0102_1994, PAGE as u64));
        let path = std::fs::read_link(format!("/proc/self/fd/{}", fd.raw())).unwrap();
        assert_eq!(path.as_os_str(), "/memfd:bndroid-code (deleted)");
        (fd, alias)
    }
}

fn private_pages(fd: &Fd, alias: &Fd, rw: &Mapping, rx: &Mapping) -> Mapping {
    let (a, b) = (fd.raw(), alias.raw());
    assert_ne!(rw.at(0), rx.at(0));
    // SAFETY: ranges refer to guarded pages and to a five-byte stack buffer.
    unsafe {
        for hint in [MADV_DONTFORK, MADV_DOFORK] {
            assert_eq!(madvise(rw.at(0).cast(), 3 * PAGE, hint), 0);
        }
        rw.put(PAGE, 0x58);
        assert_eq!(rx.byte(PAGE), 0x58);
        write_at(fd, b"hello", 100);
        rx.check(100, b"hello");
        assert_eq!(lseek(a, 100, SEEK_SET), 100);
        let mut word = [0u8; 5];
        assert_eq!(read(b, word.as_mut_ptr().cast(), 5), 5);
        assert_eq!(&word, b"hello");
        assert_eq!(lseek(a, 0, SEEK_CUR), 105);
        assert_eq!(&read_at::<5>(fd, 100), b"hello");
        assert_eq!(lseek(a, 0, SEEK_CUR), 105);
        rejected!(getrandom(rx.at(0).cast(), 1, 0), EFAULT);
        rejected!(mprotect(rx.at(0).cast(), PAGE, WX), EACCES);
    }
    rejected_map(a, WX, MAP_SHARED, EACCES);
    let copy = Mapping::new(fd, 3 * PAGE, RW, MAP_PRIVATE | MAP_POPULATE, 0);
    let other = Mapping::new(alias, PAGE, PROT_READ, MAP_PRIVATE, PAGE as i64);
    assert_eq!((copy.byte(PAGE), other.byte(0)), (0x58, 0x58));
    other.protect(0, PAGE, RW);
    write_at(fd, b"a", PAGE as i64 + 1);
    assert_eq!((copy.byte(PAGE + 1), other.byte(1)), (b'a', b'a'));
    copy.put(PAGE + 1, b'b');
    copy.protect(PAGE, PAGE, PROT_READ);
    // SAFETY: the guest should reject writing to the now read-only page.
    rejected!(unsafe { getrandom(copy.at(PAGE).cast(), 1, 0) }, EFAULT);
    copy.protect(PAGE, PAGE, RW);
    write_at(fd, b"c", PAGE as i64 + 1);
    assert_eq!((copy.byte(PAGE + 1), other.byte(1)), (b'b', b'c'));
    // SAFETY: both read destinations span five mapped bytes.
    unsafe {
        assert_eq!(pread(a, other.at(0).cast(), 5, 100), 5);
        other.check(0, b"hello");
        assert_eq!(msync(other.at(0).cast(), PAGE, MS_SYNC), 0);
        assert_eq!((rw.byte(PAGE), rx.byte(PAGE + 1)), (0x58, b'c'));
        other.discard(0, PAGE);
        assert_eq!((other.byte(0), other.byte(1)), (0x58, b'c'));
        drop(other);
        copy.put(PAGE + 9, 0x9d);
        assert_eq!(pread(a, copy.at(PAGE - 2).cast(), 5, 100), 5);
    }
    copy.check(PAGE - 2, b"hello");
    assert_eq!(
        (
            copy.byte(PAGE + 9),
            rw.byte(PAGE - 2),
            rw.byte(PAGE),
            rw.byte(PAGE + 9)
        ),
        (0x9d, 0, 0x58, 0)
    );
    copy.discard(0, PAGE);
    assert_eq!(copy.byte(PAGE - 2), 0);
    rejected_map(a, WX, MAP_PRIVATE, EACCES);
    // SAFETY: ftruncate has no pointer arguments.
    rejected!(unsafe { ftruncate(a, 129 * 1024 * 1024) }, EFBIG);
    assert_eq!(rx.byte(PAGE), 0x58);
    copy
}

fn write_test_function(rw: *mut u8, rx: *mut u8, replace: bool) {
    // A fixed two-instruction API check. MOV W0,#42 (or 43) and RET.
    let code = [
        if replace {
            0x5280_0560_u32
        } else {
            0x5280_0540
        },
        0xd65f_03c0,
    ];
    // SAFETY: the aliases cover at least a page. Write only through
    // the writable alias. Synchronize both addresses before calling.
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), rw.cast(), if replace { 1 } else { 2 });
        // The only payload is two aligned instructions at a page
        // boundary. Synchronize both words in each alias even on a
        // machine with the smallest possible cache line.
        for base in [rw, rx] {
            for address in [base, base.add(4)] {
                core::arch::asm!("dc cvau, {a}",a=in(reg)address,options(nostack,preserves_flags));
            }
        }
        core::arch::asm!("dsb ish", options(nostack, preserves_flags));
        for base in [rw, rx] {
            for address in [base, base.add(4)] {
                core::arch::asm!("ic ivau, {a}",a=in(reg)address,options(nostack,preserves_flags));
            }
        }
        core::arch::asm!("dsb ish", "isb", options(nostack, preserves_flags));
    }
}
fn call_test_function(rx: *mut u8) -> u32 {
    let value: u32;
    // SAFETY: the code above implements the no-argument AAPCS function.
    // For the negative access the handler returns directly through LR.
    unsafe {
        core::arch::asm!("blr {entry}",entry=in(reg)rx,lateout("w0")value,clobber_abi("C"));
    }
    value
}
fn faults(fd: &Fd, rw: &Mapping, rx: &Mapping, copy: Mapping) {
    write_test_function(rw.at(0), rx.at(0), false);
    assert_eq!(call_test_function(rx.at(0)), 42);
    write_test_function(rw.at(0), rx.at(0), true);
    assert_eq!(call_test_function(rx.at(0)), 43);
    install(&[SIGSEGV, SIGBUS], handler);
    EXPECTED.store(rx.at(0) as usize, SeqCst);
    // SAFETY: the handler validates and skips this protected store.
    unsafe {
        core::arch::asm!("strb {v:w}, [{at}]",v=in(reg)255u32,at=in(reg)rx.at(0),options(nostack,preserves_flags));
    }
    assert_eq!(FAULT.load(SeqCst), 1);
    assert_eq!(call_test_function(rx.at(0)), 43);
    EXPECTED.store(rw.at(0) as usize, SeqCst);
    let _ = call_test_function(rw.at(0));
    assert_eq!(FAULT.load(SeqCst), 2);
    resize(fd, PAGE + 17);
    assert_eq!((rw.byte(PAGE), rx.byte(PAGE + 17)), (0x58, 0));
    resize(fd, PAGE);
    for (i, p) in [rx.at(PAGE), copy.at(PAGE)].into_iter().enumerate() {
        EXPECTED.store(p as usize, SeqCst);
        // SAFETY: access beyond EOF is checked by the signal handler.
        unsafe {
            core::arch::asm!("ldrb wzr, [{p}]",p=in(reg)p,options(nostack,preserves_flags));
        }
        assert_eq!(FAULT.load(SeqCst), i + 3);
    }
    // SAFETY: The page has no backing. The kernel must reject this output.
    rejected!(
        unsafe { pread(fd.raw(), copy.at(PAGE).cast(), 1, 0) },
        EFAULT
    );
    resize(fd, 3 * PAGE);
    assert_eq!((copy.byte(PAGE), copy.byte(PAGE + 9)), (0, 0));
    copy.put(2 * PAGE, 0x76);
    assert_eq!((rw.byte(2 * PAGE), copy.byte(2 * PAGE)), (0, 0x76));
    let (first, rest) = copy.split(PAGE);
    let (middle, last) = rest.split(PAGE);
    drop((middle, first, last));
    assert_eq!((rx.byte(PAGE), rx.byte(2 * PAGE)), (0, 0));
    rw.put(2 * PAGE, 0x79);
    assert_eq!(rx.byte(2 * PAGE), 0x79);
}

fn seals(fd: Fd, alias: Fd, rw: Mapping, rx: Mapping) {
    let n = fd.raw();
    // SAFETY: F_ADD_SEALS takes an integer mask. The single-byte pwrite
    // source is valid, even though the seal will reject the operation.
    unsafe {
        rejected!(fcntl(n, F_ADD_SEALS, F_SEAL_WRITE), EBUSY);
        assert_eq!(fd.flags(F_GET_SEALS), 0);
        assert_eq!(
            fcntl(
                n,
                F_ADD_SEALS,
                F_SEAL_FUTURE_WRITE | F_SEAL_SHRINK | F_SEAL_GROW
            ),
            0
        );
        rejected!(pwrite(n, b"x".as_ptr().cast(), 1, 0), EPERM);
        rejected!(ftruncate(n, PAGE as i64), EPERM);
        rejected!(ftruncate(n, 4 * PAGE as i64), EPERM);
    }
    rejected_map(n, RW, MAP_SHARED, EPERM);
    let sealed = Mapping::new(&fd, PAGE, PROT_READ, MAP_SHARED, 0);
    // SAFETY: mprotect covers this guard's one mapped page.
    rejected!(unsafe { mprotect(sealed.at(0).cast(), PAGE, RW) }, EACCES);
    rw.put(101, 0x7a);
    assert_eq!((sealed.byte(101), rx.byte(101)), (0x7a, 0x7a));
    drop((rw, rx));
    let private = Mapping::new(&fd, PAGE, RW, MAP_PRIVATE, 0);
    // SAFETY: the private alias cannot prevent the shared write seal.
    unsafe {
        assert_eq!(fcntl(n, F_ADD_SEALS, F_SEAL_WRITE | F_SEAL_SEAL), 0);
        assert_eq!(alias.flags(F_GET_SEALS), 31);
        rejected!(fcntl(n, F_ADD_SEALS, 0), EPERM);
    }
    drop((fd, alias));
    let reused = file(c"reused-descriptor", 0);
    assert_eq!(n, reused.raw());
    write_at(&reused, b"other", 101);
    assert_eq!(private.byte(101), 0x7a);
    private.put(101, 0x53);
    assert_eq!((private.byte(101), sealed.byte(101)), (0x53, 0x7a));
    drop(sealed);
    private.discard(0, PAGE);
    assert_eq!(private.byte(101), 0x7a);
    drop((private, reused));
    let fixed = file(c"fixed", 0);
    assert_eq!(fixed.flags(F_GET_SEALS), F_SEAL_SEAL);
    // SAFETY: no pointer arguments.
    rejected!(
        unsafe { fcntl(fixed.raw(), F_ADD_SEALS, F_SEAL_WRITE) },
        EPERM
    );
    write_at(&fixed, b"end", PAGE as i64 + 10);
    // SAFETY: no pointer arguments.
    assert_eq!(unsafe { lseek(fixed.raw(), 0, SEEK_END) }, PAGE as i64 + 13);
    assert_eq!(read_at::<1>(&fixed, PAGE as i64), [0]);
}
fn layout() {
    const HALF: usize = 32 * 1024 * 1024;
    let cache = file(c"jit-layout", 0);
    resize(&cache, 2 * HALF);
    let write = Mapping::new(&cache, HALF, RW, MAP_SHARED, HALF as i64);
    let data = Mapping::new(&cache, HALF, RW, MAP_SHARED, 0);
    let read = Mapping::hint(&cache, 2 * HALF, PROT_READ, MAP_SHARED, 0, 0x9000_0000);
    let code = read.at(HALF);
    // SAFETY: MAP_FIXED replaces only the upper half of our own mapping,
    // with the same file, length and offset. The original guard still
    // unmaps the entire contiguous range on return.
    let mapped = unsafe {
        mmap(
            code.cast(),
            HALF,
            RX,
            MAP_SHARED | MAP_FIXED,
            cache.raw(),
            HALF as i64,
        )
    };
    assert_eq!(mapped, code.cast());
    data.put(17, 0x5b);
    assert_eq!(read.byte(17), 0x5b);
    write_test_function(write.at(0), code, false);
    assert_eq!(call_test_function(code), 42);
    drop(cache);
    assert_eq!(read.byte(17), 0x5b);
    drop((write, data));
    assert_eq!(call_test_function(code), 42);
}
fn main() {
    let (fd, duplicate) = metadata();
    let rw = Mapping::new(&fd, 3 * PAGE, RW, MAP_SHARED, 0);
    let rx = Mapping::new(&duplicate, 3 * PAGE, RX, MAP_SHARED, 0);
    let copy = private_pages(&fd, &duplicate, &rw, &rx);
    faults(&fd, &rw, &rx, copy);
    seals(fd, duplicate, rw, rx);
    layout();
    report(
        "ART_MEMFD_OK aliases=1 code=1 truncate=1 seals=1 lifetime=1 wx=1 cow=1 usercopy=1 discard=1",
    );
}
