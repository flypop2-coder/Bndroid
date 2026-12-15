//! A freestanding Linux entry point. Only use libc for target UAPI constants
//! and type layouts. Calling any C runtime function here is a link error.
#![no_std]
use core::{
    arch::{asm, global_asm},
    ffi::{CStr, c_char},
    mem::MaybeUninit,
};
use libc::*;

global_asm!(include_str!("start.S"));
static mut INITIALIZED: u64 = 0x123456789abcdef0;
static mut ZEROED: [u64; 19] = [0; 19];

macro_rules! check {
    ($condition:expr, $code:literal) => {
        if !$condition {
            return $code;
        }
    };
}

#[inline(always)]
unsafe fn call(number: i64, mut first: i64, second: i64, third: i64) -> i64 {
    // SAFETY: Linux arm64 EABI. The caller controls the exact registers,
    // including the intentionally rejected inputs for negative checks.
    unsafe {
        asm!("svc #0", in("x8") number, inout("x0") first, in("x1") second, in("x2") third,
             options(nostack));
    }
    first
}

fn write_all(mut bytes: &[u8]) -> bool {
    while !bytes.is_empty() {
        // SAFETY: stdout receives at most the remaining valid bytes.
        let done = unsafe { call(SYS_write, 1, bytes.as_ptr() as i64, bytes.len() as i64) };
        let Some(rest) = bytes.get(done as usize..) else {
            return false;
        };
        if done == 0 {
            return false;
        }
        bytes = rest;
    }
    true
}

unsafe fn matches_c(ptr: *const c_char, expected: &CStr) -> bool {
    // Compare a bounded prefix including its terminator, without strlen.
    !ptr.is_null()
        && expected
            .to_bytes_with_nul()
            .iter()
            .enumerate()
            .all(|(i, &b)| {
                // SAFETY: caller supplies a kernel-populated string or utsname field.
                unsafe { ptr.cast::<u8>().add(i).read_volatile() == b }
            })
}

fn thread_pointer() -> usize {
    let result;
    // SAFETY: TPIDR_EL0 is accessible at EL0.
    unsafe {
        asm!("mrs {}, tpidr_el0",out(reg) result, options(nostack));
    }
    result
}

#[unsafe(no_mangle)]
extern "C" fn linux_probe_main(stack: *const u64) -> i32 {
    // SAFETY: _start passes the kernel-owned initial stack. This process
    // has no other thread, CRT, TLS access or runtime that could own TPIDR.
    unsafe {
        let read_only: usize;
        asm!("mrs {}, tpidrro_el0", out(reg) read_only, options(nostack));
        check!(thread_pointer() == 0 && read_only == 0, 47);
        let bss = (&raw mut ZEROED).cast::<u64>();
        let cookie = bss as usize;
        asm!("msr tpidr_el0, {}", in(reg) cookie, options(nostack));
        for _ in 0..3 {
            asm!("wfi", options(nostack));
        }
        check!(thread_pointer() == cookie, 48);
        check!(stack as usize & 15 == 0 && stack.read() == 2, 10);
        let argv0 = stack.add(1).read();
        check!(matches_c(argv0 as _, c"/system/bin/linux-probe"), 11);
        check!(
            matches_c(stack.add(2).read() as _, c"--verify") && stack.add(3).read() == 0,
            12
        );
        check!(
            matches_c(stack.add(4).read() as _, c"LANG=C") && stack.add(5).read() == 0,
            13
        );
        let (mut page, mut entry, mut phdr, mut phnum, mut phent, mut execfn) = (0, 0, 0, 0, 0, 0);
        let mut aux = stack.add(6);
        // The bootstrap only supplies a small vector. Reject a missing
        // terminator instead of walking arbitrary memory beyond the stack.
        let mut ended = false;
        for _ in 0..64 {
            let tag = aux.read();
            if tag == AT_NULL {
                ended = true;
                break;
            }
            let value = aux.add(1).read();
            match tag {
                AT_PAGESZ => page = value,
                AT_ENTRY => entry = value,
                AT_PHDR => phdr = value,
                AT_PHENT => phent = value,
                AT_PHNUM => phnum = value,
                AT_EXECFN => execfn = value,
                _ => {}
            }
            aux = aux.add(2);
        }
        check!(
            ended && page == 4096 && entry != 0 && phdr != 0 && phnum >= 3 && phent == 56,
            14
        );
        check!(
            execfn == argv0 && (phdr as *const u32).read_unaligned() == PT_PHDR,
            15
        );
        check!(
            (&raw const INITIALIZED).read_volatile() == 0x123456789abcdef0,
            16
        );
        for i in 0..19 {
            check!(bss.add(i).read_volatile() == 0, 17);
        }
        bss.add(18).write_volatile(42);
        check!(bss.add(18).read_volatile() == 42, 18);

        let scalar = |number| call(number, 0, 0, 0);
        let pid = scalar(SYS_getpid);
        check!(pid > 1 && scalar(SYS_gettid) == pid, 20);
        check!(scalar(SYS_getppid) == 1, 21);
        check!(
            scalar(SYS_getuid) == 10000 && scalar(SYS_geteuid) == 10000,
            22
        );
        check!(
            scalar(SYS_getgid) == 10000 && scalar(SYS_getegid) == 10000,
            23
        );
        // Numbers also present in Bndroid's native IPC namespace.
        check!(scalar(0) == -i64::from(ENOSYS), 24);
        check!(
            scalar(1) == -i64::from(ENOSYS) && scalar(2) == -i64::from(ENOSYS),
            25
        );
        check!(scalar(0x7fffffff) == -i64::from(ENOSYS), 26);
        let rejected: i64;
        asm!("svc #0x42",inout("x0") 0i64=>rejected,options(nostack));
        check!(rejected == -i64::from(ENOSYS), 27);

        let fault = -i64::from(EFAULT);
        check!(call(SYS_write, 7, 0, 0) == -i64::from(EBADF), 30);
        check!(call(SYS_write, 1, 0, 1) == fault, 31);
        check!(call(SYS_write, 1, -1, 2) == fault, 32);
        check!(call(SYS_write, 1, 0, 0) == 0, 33);
        check!(call(SYS_write, 1, 0x40000000, 1) == fault, 44);
        let mut first = [0i64; 2];
        let mut second = [0i64; 2];
        check!(
            call(SYS_clock_gettime, 1, first.as_mut_ptr() as i64, 0) == 0,
            34
        );
        check!(
            call(SYS_clock_gettime, 1, second.as_mut_ptr() as i64, 0) == 0,
            35
        );
        check!(first[0] >= 0 && (0..1_000_000_000).contains(&first[1]), 36);
        check!(
            second >= first && (0..1_000_000_000).contains(&second[1]),
            37
        );
        check!(
            call(SYS_clock_gettime, -1, first.as_mut_ptr() as i64, 0) == -i64::from(EINVAL),
            38
        );
        check!(
            call(SYS_clock_gettime, 1, b"read-only-region".as_ptr() as i64, 0) == fault,
            39
        );
        let mut name = MaybeUninit::<utsname>::uninit();
        check!(call(SYS_uname, name.as_mut_ptr() as i64, 0, 0) == 0, 40);
        let name = name.as_ptr();
        check!(
            matches_c((&raw const (*name).machine).cast(), c"aarch64")
                && matches_c((&raw const (*name).sysname).cast(), c"Linux")
                && matches_c((&raw const (*name).release).cast(), c"0.1.0-bndroid"),
            41
        );
        check!(scalar(SYS_uname) == fault, 42);
        static BOUNDED: [u8; 301] = {
            let mut bytes = [b'.'; 301];
            bytes[300] = b'\n';
            bytes
        };
        check!(call(SYS_write, 2, BOUNDED.as_ptr() as i64, 301) == 256, 45);
        check!(
            call(SYS_write, 2, BOUNDED.as_ptr().add(256) as i64, 45) == 45,
            46
        );
        check!(
            write_all(
                b"LINUX_ARM64_PROBE_OK entry=elf stack=linux syscalls=linux memory=isolated\n"
            ),
            43
        );
        check!(thread_pointer() == cookie, 49);
    }
    0
}
