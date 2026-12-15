//! Standalone Bionic signal delivery workload. The register exerciser
//! is linked by rustc so no C support object or build script is needed.
#![deny(unsafe_op_in_unsafe_fn)]
mod waits;
use bndroid_abi_probes::{
    Fd, delay,
    memory::{self, Mapping, PAGE, RW, UContext},
    rejected, report,
};
use libc::*;
use std::{
    mem, ptr,
    sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::SeqCst},
};

core::arch::global_asm!(include_str!("registers.S"));
unsafe extern "C" {
    fn signal_register_probe(pid: i32, tid: i32, signal: i32) -> i32;
    fn sigqueue(pid: pid_t, sig: i32, value: sigval) -> i32;
}
const STACK: usize = 32768;
const AUTODISARM: i32 = i32::MIN;
const FPSIMD: usize = 464;
const _: () = assert!(size_of::<UContext>() == 4560 && FPSIMD + 4096 == size_of::<UContext>());
static LEADER: AtomicI32 = AtomicI32::new(0);
static REALTIME: AtomicI32 = AtomicI32::new(0);
static WORD: AtomicI32 = AtomicI32::new(0);
static NESTING: AtomicI32 = AtomicI32::new(0);
static ALTERNATE: AtomicUsize = AtomicUsize::new(0);
static DISARM: AtomicBool = AtomicBool::new(false);
static PROTECTED: AtomicBool = AtomicBool::new(false);
static NEGATIVE: AtomicI32 = AtomicI32::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);
static RECEIVED: AtomicUsize = AtomicUsize::new(0);
static VALUES: [AtomicI32; 4] = [const { AtomicI32::new(0) }; 4];
static FAILURE: AtomicUsize = AtomicUsize::new(0);

fn checked() {
    assert_eq!(FAILURE.load(SeqCst), 0, "signal callback validation");
}
// No allocation, panic, lock, I/O formatting or TLS initialization
// in the callback. Report the first failed assertion on the main path.
macro_rules! require {
    ($value:expr) => {
        if !$value {
            let _ = FAILURE.compare_exchange(0, line!() as usize, SeqCst, SeqCst);
        }
    };
}
extern "C" fn handler(sig: i32, info: *mut siginfo_t, opaque: *mut c_void) {
    // SAFETY: SA_SIGINFO supplies Android arm64 signal records. Restore
    // the interrupted errno even for nested signal delivery.
    unsafe {
        let saved = *__errno();
        if info.is_null() || opaque.is_null() {
            _exit(97);
        }
        let context = opaque.cast::<UContext>();
        let mark = 0u8;
        let mut mask: sigset_t = mem::zeroed();
        require!(sigprocmask(SIG_SETMASK, ptr::null(), &mut mask) == 0);
        require!((*info).si_signo == sig);
        if syscall(SYS_gettid) as i32 == LEADER.load(SeqCst) {
            let base = ALTERNATE.load(SeqCst);
            let at = (&raw const mark) as usize;
            require!(at >= base && at < base.wrapping_add(STACK));
            let mut active: stack_t = mem::zeroed();
            require!(sigaltstack(ptr::null(), &mut active) == 0);
            let mut off: stack_t = mem::zeroed();
            off.ss_flags = SS_DISABLE;
            if DISARM.load(SeqCst) {
                require!(active.ss_flags == SS_DISABLE);
                require!(sigaltstack(&off, ptr::null_mut()) == 0);
            } else {
                require!(active.ss_flags & SS_ONSTACK != 0);
                require!(sigaltstack(&off, ptr::null_mut()) == -1 && *__errno() == EPERM);
            }
        }
        if matches!(sig, SIGSEGV | SIGBUS) {
            let expected = if sig == SIGBUS {
                BUS_ADRERR
            } else if PROTECTED.load(SeqCst) {
                2
            } else {
                1
            };
            require!((*info).si_code == expected);
            (*context).machine.pc = (*context).machine.pc.wrapping_add(4);
        } else {
            require!((*info).si_pid() == getpid() && (*info).si_uid() == getuid());
            if sig == REALTIME.load(SeqCst) {
                let slot = RECEIVED.fetch_add(1, SeqCst);
                if let Some(entry) = VALUES.get(slot) {
                    entry.store((*info).si_value().sival_ptr as i32, SeqCst);
                }
            }
        }
        // Negative runs exercise the existing corrupt-frame rejection
        // cases. They must terminate, never return through the signal.
        match NEGATIVE.load(SeqCst) {
            1 => (*context).machine.pstate = 0x345,
            2 => (*context).machine.pc = 0x4008_0000,
            3 => opaque.cast::<u8>().add(FPSIMD + 4).cast::<u32>().write(16),
            _ => {}
        }
        require!(sigismember(&mask, SIGUSR2) == 1);
        let nested = NESTING.load(SeqCst);
        require!(sigismember(&mask, sig) == i32::from(sig != SIGUSR1 || nested == 0));
        if sig == SIGUSR1 && nested == 1 {
            NESTING.store(2, SeqCst);
            require!(raise(SIGUSR1) == 0);
            require!(NESTING.load(SeqCst) == 3);
        } else if nested == 2 {
            NESTING.store(3, SeqCst);
        }
        require!(
            syscall(
                SYS_futex,
                WORD.as_ptr(),
                FUTEX_WAIT | FUTEX_PRIVATE_FLAG,
                123,
                0usize,
                0,
                0
            ) == -1
                && *__errno() == EAGAIN
        );
        core::arch::asm!("movi v8.16b, #0","msr fpcr, xzr","msr fpsr, xzr",out("v8") _,options(nostack));
        CALLS.fetch_add(1, SeqCst);
        *__errno() = saved;
    }
}
fn set(signal: i32) -> sigset_t {
    // SAFETY: one Bionic signal set.
    unsafe {
        let mut mask: sigset_t = mem::zeroed();
        assert_eq!(sigemptyset(&mut mask), 0);
        assert_eq!(sigaddset(&mut mask, signal), 0);
        mask
    }
}
fn blocked(signal: i32) -> sigset_t {
    // SAFETY: mask and output do not overlap.
    unsafe {
        let mut old = mem::zeroed();
        assert_eq!(sigprocmask(SIG_BLOCK, &set(signal), &mut old), 0);
        old
    }
}
fn restore(old: &sigset_t) {
    // SAFETY: restore a previously captured thread mask.
    assert_eq!(unsafe { sigprocmask(SIG_SETMASK, old, ptr::null_mut()) }, 0);
}
fn queue(value: usize) -> i32 {
    // SAFETY: sival_int overlays the low word of the sigval union.
    // Bionic copies the number, no pointer is dereferenced.
    unsafe {
        sigqueue(
            getpid(),
            REALTIME.load(SeqCst),
            sigval {
                sival_ptr: ptr::without_provenance_mut(value),
            },
        )
    }
}
fn negative(mode: &str, base: *mut c_void) {
    let sig = match mode {
        "signal-default" => {
            blocked(REALTIME.load(SeqCst));
            let _blocked = waits::launch(waits::Request::Interrupted);
            delay(20);
            for n in 0..32 {
                assert_eq!(queue(n), 0);
            }
            rejected!(queue(32), EAGAIN);
            report("SIGNAL_DEFAULT_ARMED");
            SIGKILL
        }
        "signal-guard" => {
            // SAFETY: the entire alternate stack belongs to this process.
            assert_eq!(unsafe { mprotect(base, STACK, PROT_NONE) }, 0);
            report("SIGNAL_GUARD_ARMED");
            SIGUSR1
        }
        "signal-bad-frame" | "signal-bad-pc" | "signal-bad-fp" => {
            NEGATIVE.store(
                match mode {
                    "signal-bad-pc" => 2,
                    "signal-bad-fp" => 3,
                    _ => 1,
                },
                SeqCst,
            );
            report("SIGNAL_BAD_FRAME_ARMED");
            SIGUSR1
        }
        _ => panic!("unsupported signal workload"),
    };
    // SAFETY: this is a disposable test process signaling only itself.
    unsafe {
        if sig == SIGKILL {
            kill(getpid(), sig);
        } else {
            raise(sig);
        }
    }
    panic!("negative mode returned");
}

fn delivery(action: &mut sigaction, rt: i32, leader: i32) {
    // SAFETY: All signal sets are owned by this thread. The deliberately
    // invalid address is only passed to the guest's syscall validator.
    unsafe {
        rejected!(sigaction(SIGKILL, action, ptr::null_mut()), EINVAL);
        rejected!(syscall(SYS_tkill, 0, SIGUSR1), EINVAL);
        rejected!(syscall(SYS_tgkill, getpid(), 0, SIGUSR1), EINVAL);
        rejected!(
            syscall(SYS_rt_sigaction, SIGUSR1, 0usize, 0usize, 16),
            EINVAL
        );
        rejected!(
            syscall(SYS_rt_sigaction, SIGUSR1, 0x4008_0000usize, 0usize, 8),
            EFAULT
        );
        assert_eq!(signal_register_probe(getpid(), leader, SIGUSR1), 0);
        checked();
        assert_eq!(CALLS.load(SeqCst), 1);
        let old = blocked(SIGUSR1);
        assert_eq!(kill(getpid(), SIGUSR1), 0);
        assert_eq!(kill(getpid(), SIGUSR1), 0);
        let mut pending: sigset_t = mem::zeroed();
        assert_eq!(sigpending(&mut pending), 0);
        assert_eq!(sigismember(&pending, SIGUSR1), 1);
        assert_eq!(CALLS.load(SeqCst), 1);
        restore(&old);
        assert_eq!(CALLS.load(SeqCst), 2);
        action.sa_flags |= SA_NODEFER;
        assert_eq!(sigaction(SIGUSR1, action, ptr::null_mut()), 0);
        NESTING.store(1, SeqCst);
        assert_eq!(raise(SIGUSR1), 0);
        assert_eq!(NESTING.load(SeqCst), 3);
        NESTING.store(0, SeqCst);
        action.sa_flags &= !SA_NODEFER;
        assert_eq!(sigaction(SIGUSR1, action, ptr::null_mut()), 0);
        assert_eq!(sigaction(rt, action, ptr::null_mut()), 0);
        let old = blocked(rt);
        assert_eq!(queue(10), 0);
        assert_eq!(queue(11), 0);
        restore(&old);
        assert_eq!(RECEIVED.load(SeqCst), 2);
        assert_eq!((VALUES[0].load(SeqCst), VALUES[1].load(SeqCst)), (10, 11));
        assert_eq!(sigaction(SIGSEGV, action, ptr::null_mut()), 0);
        assert_eq!(sigaction(SIGBUS, action, ptr::null_mut()), 0);
    }
}
fn memory_faults() {
    // SAFETY: each invalid access is a single assembly instruction
    // resumed by the installed handler. No Rust reference is created.
    unsafe {
        core::arch::asm!("ldr xzr, [{p}]",p=in(reg)0usize,options(nostack,preserves_flags));
        let page = mmap(
            ptr::null_mut(),
            PAGE,
            RW,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        );
        assert_ne!(page, MAP_FAILED);
        page.cast::<u32>().write_volatile(0xdead_beef);
        assert_eq!(mprotect(page, PAGE, PROT_READ), 0);
        assert_eq!(madvise(page, PAGE, MADV_DONTNEED), 0);
        let before = CALLS.load(SeqCst);
        PROTECTED.store(true, SeqCst);
        core::arch::asm!("str {v:w}, [{p}]",v=in(reg)0x12345678u32,p=in(reg)page,options(nostack,preserves_flags));
        PROTECTED.store(false, SeqCst);
        assert_eq!(CALLS.load(SeqCst), before + 1);
        assert_eq!(page.cast::<u32>().read_volatile(), 0);
        checked();
        assert_eq!(munmap(page, PAGE), 0);
        let jar = Fd::open(c"/apex/com.android.art/javalib/core-oj.jar", O_RDONLY);
        let offset = (memory::status(&jar).st_size + 4095) & !4095;
        let beyond = Mapping::new(&jar, PAGE, PROT_READ, MAP_PRIVATE, offset);
        core::arch::asm!("ldr xzr, [{p}]",p=in(reg)beyond.at(0),options(nostack,preserves_flags));
        drop((beyond, jar));
        checked();
    }
}
fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "signals".into());
    let rt = SIGRTMIN() + 4;
    // SAFETY: scalar thread identity query.
    let leader = unsafe { syscall(SYS_gettid) as i32 };
    LEADER.store(leader, SeqCst);
    REALTIME.store(rt, SeqCst);
    // SAFETY: the alternate stack is a private mapping kept live until
    // after the final action, then explicitly disabled before unmapping.
    unsafe {
        let base = mmap(
            ptr::null_mut(),
            STACK,
            RW,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        );
        assert_ne!(base, MAP_FAILED);
        ALTERNATE.store(base as usize, SeqCst);
        let mut stack: stack_t = mem::zeroed();
        stack.ss_sp = base;
        stack.ss_size = STACK;
        let mut old_stack = stack;
        assert_eq!(sigaltstack(&stack, &mut old_stack), 0);
        let mut action: sigaction = mem::zeroed();
        action.sa_sigaction = handler as *const () as usize;
        action.sa_flags = SA_SIGINFO | SA_ONSTACK;
        action.sa_mask = set(SIGUSR2);
        let mut old = action;
        assert_eq!(sigaction(SIGUSR1, &action, &mut old), 0);
        assert_eq!(sigaction(SIGUSR1, ptr::null(), &mut old), 0);
        assert_eq!(old.sa_sigaction, action.sa_sigaction);
        assert_ne!(old.sa_flags & SA_ONSTACK, 0);
        if mode != "signals" {
            negative(&mode, base);
        }
        delivery(&mut action, rt, leader);
        memory_faults();
        waits::check(&mut action);
        action.sa_flags |= SA_RESETHAND;
        assert_eq!(sigaction(SIGUSR2, &action, ptr::null_mut()), 0);
        assert_eq!(raise(SIGUSR2), 0);
        assert_eq!(sigaction(SIGUSR2, ptr::null(), &mut old), 0);
        assert_eq!(old.sa_sigaction, SIG_DFL);
        DISARM.store(true, SeqCst);
        stack.ss_flags = AUTODISARM;
        assert_eq!(sigaltstack(&stack, ptr::null_mut()), 0);
        assert_eq!(raise(SIGUSR1), 0);
        assert_eq!(sigaltstack(ptr::null(), &mut old_stack), 0);
        assert_eq!(old_stack.ss_flags, AUTODISARM);
        DISARM.store(false, SeqCst);
        waits::synchronization();
        let text: [&[u8]; 2] = [b"ART_SIGNAL_STDERR", b"_OK\n"];
        let vector = text.map(|s| iovec {
            iov_base: s.as_ptr().cast_mut().cast(),
            iov_len: s.len(),
        });
        assert_eq!(writev(STDERR_FILENO, vector.as_ptr(), 2), 21);
        stack.ss_flags = SS_DISABLE;
        assert_eq!(sigaltstack(&stack, ptr::null_mut()), 0);
        assert_eq!(munmap(base, STACK), 0);
    }
    checked();
    report(
        "ART_SIGNALS_OK handlers=1 altstack=1 registers=1 masks=1 realtime=1 faults=1 threads=1 restart=1 waits=1",
    );
}
