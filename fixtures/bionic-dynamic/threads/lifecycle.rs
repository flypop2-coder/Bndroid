//! Termination cases must release the entire group even with blocked peers.
use super::delay;
use core::{
    arch::asm,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, AtomicI32, Ordering::SeqCst},
};
use libc::*;

static READY: AtomicBool = AtomicBool::new(false);
static RELEASE: AtomicBool = AtomicBool::new(false);
static WORD: AtomicI32 = AtomicI32::new(0);
const LEADER: bool = cfg!(feature = "leader-exit");
const GROUP: bool = cfg!(feature = "group-exit");
const FAULT: bool = cfg!(feature = "worker-fault");

extern "C" fn waiter(_: *mut c_void) -> *mut c_void {
    // SAFETY: wait on stable storage, no time limit or second futex.
    unsafe {
        READY.store(true, SeqCst);
        check!(
            syscall(
                SYS_futex,
                WORD.as_ptr(),
                FUTEX_WAIT | FUTEX_PRIVATE_FLAG,
                0,
                0usize,
                0usize,
                0
            ) == 0
        );
        crate::dprintf(2, c"THREAD_LIFECYCLE_WAIT_RETURNED\n".as_ptr());
        _exit(2);
    }
}
extern "C" fn actor(_: *mut c_void) -> *mut c_void {
    while !RELEASE.load(SeqCst) {
        delay(10_000_000);
    }
    delay(10_000_000);
    // SAFETY: run only in a disposable child. The negative check issues
    // exactly one hardware load from a known inaccessible guest address.
    unsafe {
        if LEADER {
            crate::dprintf(1, c"THREAD_LEADER_EXIT_LAST_WORKER_OK\n".as_ptr());
            return null_mut();
        }
        if GROUP {
            crate::dprintf(1, c"THREAD_GROUP_EXIT_ARMED\n".as_ptr());
            syscall(SYS_exit_group, 0);
        } else {
            crate::dprintf(
                1,
                c"THREAD_WORKER_FAULT_ARMED address=0x40080000\n".as_ptr(),
            );
            asm!("ldrb wzr, [{}]",in(reg) 0x40080000usize,options(nostack));
        }
        crate::dprintf(2, c"THREAD_LIFECYCLE_MISSED\n".as_ptr());
        _exit(2);
    }
}

pub fn run() {
    if !(LEADER || GROUP || FAULT) {
        return;
    }
    // SAFETY: neither entry receives a pointer into the leader's stack.
    unsafe {
        let mut handle = 0;
        if !LEADER {
            check!(pthread_create(&mut handle, null(), waiter, null_mut()) == 0);
            while !READY.load(SeqCst) {
                delay(10_000_000);
            }
            delay(10_000_000);
        }
        check!(pthread_create(&mut handle, null(), actor, null_mut()) == 0);
        RELEASE.store(true, SeqCst);
        if LEADER {
            crate::dprintf(1, c"THREAD_LEADER_EXIT_ARMED\n".as_ptr());
            pthread_exit(null_mut());
        }
        loop {
            delay(10_000_000);
        }
    }
}
