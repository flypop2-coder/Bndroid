//! Timed waits through Bionic, followed by direct Linux ABI error cases.
use core::{mem::MaybeUninit, ptr::null_mut};
use libc::*;

fn now() -> timespec {
    let mut t = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a single live timespec is filled on success.
    unsafe {
        check!(clock_gettime(CLOCK_MONOTONIC, &mut t) == 0);
    }
    t
}

pub fn run(mutex: *mut pthread_mutex_t) {
    // SAFETY: mutex was initialized by our caller and all other users
    // have joined. Neither condition storage nor its attributes move.
    unsafe {
        let mut attrs = MaybeUninit::<pthread_condattr_t>::uninit();
        let mut cond = MaybeUninit::<pthread_cond_t>::uninit();
        check!(pthread_condattr_init(attrs.as_mut_ptr()) == 0);
        check!(pthread_condattr_setclock(attrs.as_mut_ptr(), CLOCK_MONOTONIC) == 0);
        check!(pthread_cond_init(cond.as_mut_ptr(), attrs.as_ptr()) == 0);
        let mut until = now();
        until.tv_nsec += 10_000_000;
        if until.tv_nsec >= 1_000_000_000 {
            until.tv_sec += 1;
            until.tv_nsec -= 1_000_000_000;
        }
        check!(pthread_mutex_lock(mutex) == 0);
        check!(pthread_cond_timedwait(cond.as_mut_ptr(), mutex, &until) == ETIMEDOUT);
        let after = now();
        check!((after.tv_sec, after.tv_nsec) >= (until.tv_sec, until.tv_nsec));
        check!(pthread_mutex_unlock(mutex) == 0);
        check!(
            pthread_cond_destroy(cond.as_mut_ptr()) == 0
                && pthread_condattr_destroy(attrs.as_mut_ptr()) == 0
        );
    }
    rejected_calls();
}
fn rejected_calls() {
    // SAFETY: syscall receives these values as integer arguments. Our code
    // never accesses the invalid addresses. Neither clone request is valid.
    unsafe {
        let word = 7i32;
        let addr = &raw const word as usize;
        let zero = timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let wait = |address: usize, op: i32, value: i32, timeout: usize| {
            syscall(
                SYS_futex,
                address,
                op | FUTEX_PRIVATE_FLAG,
                value,
                timeout,
                0usize,
                0,
            )
        };
        check!(wait(addr, FUTEX_WAIT, 8, 0) == -1 && *__errno() == EAGAIN);
        check!(
            wait(addr, FUTEX_WAIT, 7, &raw const zero as usize) == -1 && *__errno() == ETIMEDOUT
        );
        check!(wait(addr + 1, FUTEX_WAIT, 7, 0) == -1 && *__errno() == EINVAL);
        check!(wait(0x40080000, FUTEX_WAIT, 7, 0) == -1 && *__errno() == EFAULT);
        check!(wait(addr, FUTEX_WAIT_BITSET, 7, 0) == -1 && *__errno() == EINVAL);
        let stack = mmap(
            null_mut(),
            4096,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        );
        check!(stack != MAP_FAILED);
        let clone = |flags: i32, tid: usize| {
            syscall(SYS_clone, flags, stack.byte_add(4096), tid, 0usize, 0usize)
        };
        check!(clone(0x3d0f00 | SIGCHLD, 0) == -1 && *__errno() == EINVAL);
        check!(clone(0x3d0f00, 0x40080000) == -1 && *__errno() == EFAULT);
        check!(munmap(stack, 4096) == 0);
    }
}
