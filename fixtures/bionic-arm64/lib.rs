//! Exercise the real NDK crtbegin_static.o, Scudo and Bionic without
//! Rust's standard library or an additional process startup routine.
#![no_std]
#[macro_use]
#[path = "../support/bionic.rs"]
mod abi;
use core::{
    arch::asm,
    ptr::null_mut,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};
use libc::*;

tls_word!(initialized, ".tdata", 73);
tls_word!(zero, ".tbss", 0);
static CONSTRUCTED: AtomicBool = AtomicBool::new(false);
static CLEANED: AtomicBool = AtomicBool::new(false);
const PAGE: usize = 4096;
const RW: i32 = PROT_READ | PROT_WRITE;
const PRIVATE: i32 = MAP_PRIVATE | MAP_ANONYMOUS;
const NO_REPLACE: i32 = PRIVATE | 0x100000; // Linux MAP_FIXED_NOREPLACE

unsafe extern "C" {
    fn dprintf(fd: i32, fmt: *const c_char, ...) -> i32;
}
macro_rules! check {
    ($expr:expr) => {
        if !$expr {
            dprintf(
                2,
                c"BIONIC_CHECK_FAILED line=%d errno=%d\n".as_ptr(),
                line!() as i32,
                *__errno(),
            );
            _exit(line!() as i32 % 250 + 1);
        }
    };
}

fn write_all(mut bytes: &[u8]) {
    // SAFETY: only read the remainder of a live slice. Use the descriptor
    // directly even when invoked after stdio cleanup.
    unsafe {
        while !bytes.is_empty() {
            let n = write(1, bytes.as_ptr().cast(), bytes.len());
            let Some(rest) = bytes.get(n as usize..) else {
                _exit(201)
            };
            if n == 0 {
                _exit(201);
            }
            bytes = rest;
        }
    }
}
fn tls_is(a: i32, b: i32) -> bool {
    // SAFETY: the two TLS words belong to the calling thread.
    unsafe { initialized().read_volatile() == a && zero().read_volatile() == b }
}
extern "C" fn before_main() {
    if !tls_is(73, 0) {
        unsafe { _exit(202) }
    }
    CONSTRUCTED.store(true, Relaxed);
}
extern "C" fn on_exit() {
    if !tls_is(91, 19) {
        unsafe { _exit(203) }
    }
    CLEANED.store(true, Relaxed);
    write_all(b"BIONIC_ATEXIT_OK\n");
}
extern "C" fn after_main() {
    if !CLEANED.load(Relaxed) {
        unsafe { _exit(204) }
    }
    write_all(b"BIONIC_DESTRUCTOR_OK\n");
}
hooks!(before_main, after_main);

fn allocator() {
    // SAFETY: all reads and writes are inside live Scudo allocations. Keep
    // them volatile to make both the calloc and the page touches observable.
    unsafe {
        let memory = calloc(1024, 1);
        check!(!memory.is_null());
        for index in 0..1024 {
            check!(memory.cast::<u8>().add(index).read_volatile() == 0);
        }
        let text = c"real Bionic allocation";
        strcpy(memory.cast(), text.as_ptr());
        let memory = realloc(memory, 8192);
        check!(!memory.is_null() && strcmp(memory.cast(), text.as_ptr()) == 0);
        free(memory);
        const PAGES: usize = 512;
        let large = malloc(PAGES * PAGE).cast::<u8>();
        check!(!large.is_null());
        for i in 0..PAGES {
            large.add(i * PAGE).write_volatile(i as u8);
        }
        for i in 0..PAGES {
            check!(large.add(i * PAGE).read_volatile() == i as u8);
        }
        free(large.cast());
    }
}
fn mappings() {
    // SAFETY: the process owns all successful mappings. Invalid and
    // inaccessible addresses are only passed to the kernel via Bionic.
    unsafe {
        let region = mmap(null_mut(), 3 * PAGE, PROT_NONE, PRIVATE, -1, 0);
        check!(region != MAP_FAILED);
        let middle = region.wrapping_byte_add(PAGE);
        let first = middle.cast::<u8>();
        let last = first.wrapping_add(PAGE - 1);
        check!(write(1, region, 1) == -1 && *__errno() == EFAULT);
        check!(mprotect(middle, PAGE, RW) == 0);
        first.write_volatile(19);
        last.write_volatile(81);
        check!(mprotect(middle, PAGE, PROT_READ) == 0);
        check!(getrandom(middle, 1, 0) == -1 && *__errno() == EFAULT);
        check!(mprotect(middle, PAGE, RW) == 0);
        check!(first.read_volatile() == 19 && last.read_volatile() == 81);
        check!(
            mmap(middle, PAGE, PROT_READ, NO_REPLACE, -1, 0) == MAP_FAILED && *__errno() == EEXIST
        );
        check!(munmap(middle, PAGE) == 0);
        check!(mprotect(region, 3 * PAGE, RW) == -1 && *__errno() == ENOMEM);
        check!(write(1, region, 1) == -1 && *__errno() == EFAULT);
        let replacement = mmap(middle, PAGE, RW, PRIVATE | MAP_FIXED, -1, 0);
        check!(replacement == middle);
        let start = replacement.cast::<u8>();
        check!(start.read_volatile() == 0 && start.add(PAGE - 1).read_volatile() == 0);
        check!(
            mmap(null_mut(), PAGE, RW | PROT_EXEC, PRIVATE, -1, 0) == MAP_FAILED
                && *__errno() == EACCES
        );
        check!(mmap(0x40000000_usize as _, PAGE, RW, PRIVATE | MAP_FIXED, -1, 0) == MAP_FAILED);
        check!(munmap(region, 3 * PAGE) == 0);
        check!(getrandom(region, 1, 0) == -1 && *__errno() == EFAULT);
        let limit = 0x7000000000_usize as *mut c_void;
        check!(mmap(limit, 1 << 30, RW, NO_REPLACE, -1, 0) == MAP_FAILED && *__errno() == ENOMEM);
        check!(mmap(limit, PAGE, RW, NO_REPLACE, -1, 0) == limit);
        check!(munmap(limit, PAGE) == 0);
    }
}

fn random_and_tags() {
    let mut bytes = [0u8; 32];
    let mut next = [0u8; 32];
    let first = bytes.as_mut_ptr().cast::<c_void>();
    // SAFETY: only the system call sees the tagged address. Never form a
    // Rust reference from a deliberately malformed user pointer.
    unsafe {
        check!(getrandom(first, 32, 0) == 32);
        check!(getrandom(next.as_mut_ptr().cast(), 32, 0) == 32);
        check!(bytes != next);
        check!(getrandom(first, 1, 0x80) == -1 && *__errno() == EINVAL);
        mappings();
        let control = |cmd, value: u64| prctl(cmd, value, 0u64, 0u64, 0u64);
        check!(control(PR_GET_TAGGED_ADDR_CTRL, 0) == PR_TAGGED_ADDR_ENABLE as i32);
        let tagged = first.map_addr(|a| (a & 0x00ffffffffffffff) | 0xa500000000000000);
        check!(getrandom(tagged, 16, 0) == 16);
        check!(control(PR_SET_TAGGED_ADDR_CTRL, 0) == 0);
        check!(getrandom(tagged, 1, 0) == -1 && *__errno() == EFAULT);
        check!(control(PR_SET_TAGGED_ADDR_CTRL, 1) == 0);
        check!(getrandom(0xab00000040000000usize as _, 1, 0) == -1 && *__errno() == EFAULT);
        check!(control(PR_SET_TAGGED_ADDR_CTRL, 2) == -1 && *__errno() == EINVAL);
    }
}

#[unsafe(no_mangle)]
extern "C" fn main(argc: i32, argv: *const *const c_char) -> i32 {
    // SAFETY: crtbegin_static provides argc NUL-terminated strings and
    // initialized per-thread errno. All syscall buffers are caller-owned.
    unsafe {
        check!(argc == 2 && strcmp(*argv, c"/system/bin/bionic-probe".as_ptr()) == 0);
        check!(strcmp(*argv.add(1), c"--verify".as_ptr()) == 0 && CONSTRUCTED.load(Relaxed));
        check!(getauxval(AT_PAGESZ) == PAGE as u64 && getauxval(AT_RANDOM) != 0);
        check!(tls_is(73, 0));
        initialized().write_volatile(91);
        zero().write_volatile(19);
        *__errno() = EDOM;
        for _ in 0..3 {
            asm!("wfi", options(nostack));
            check!(getpid() > 1 && *__errno() == EDOM);
            check!(tls_is(91, 19));
        }
        check!(close(999) == -1 && *__errno() == EBADF);
        let mut now = timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        check!(
            clock_gettime(CLOCK_MONOTONIC, &mut now) == 0
                && (0..1_000_000_000).contains(&now.tv_nsec)
        );
        check!(fcntl(1, F_GETFL) == O_WRONLY);
        check!(fcntl(1, F_SETFD, FD_CLOEXEC) == 0);
        check!(fcntl(1, F_GETFD) == FD_CLOEXEC);
        check!(fcntl(1, F_SETFD, 0) == 0);
        let mut limits = rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        check!(
            getrlimit(RLIMIT_NOFILE, &mut limits) == 0
                && limits.rlim_cur == 3
                && limits.rlim_max == 3
        );
        check!(getrlimit(RLIMIT_STACK, &mut limits) == 0 && limits.rlim_cur >= 4 * 4096);
        allocator();
        random_and_tags();
        check!(atexit(on_exit) == 0);
        let mut byte = 0u8;
        check!(read(0, (&raw mut byte).cast(), 1) == 0);
        check!(close(0) == 0);
        check!(read(0, (&raw mut byte).cast(), 1) == -1 && *__errno() == EBADF);
        printf(c"BIONIC_PROBE_OK constructors=1 tls=1 errno=1 allocator=1 vm=1 random=1 tagged_pointers=1 stdio=1\n".as_ptr());
    }
    0
}
