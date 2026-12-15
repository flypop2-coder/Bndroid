//! Android timer descriptors, pselect6 mask restoration and ppoll.
use bndroid_abi_probes::{Fd, delay, duration, now, rejected, report};
use libc::*;
use std::{
    mem, ptr,
    sync::atomic::{AtomicU32, Ordering::SeqCst},
    thread,
};
static DELIVERED: AtomicU32 = AtomicU32::new(0);

extern "C" fn handler(signal: i32, info: *mut siginfo_t, _: *mut c_void) {
    // SAFETY: SA_SIGINFO supplies an initialized sender record. Only
    // async-signal-safe calls and a lock-free increment in this handler.
    unsafe {
        if signal != SIGUSR1
            || info.is_null()
            || (*info).si_uid() != getuid()
            || (*info).si_pid() != getpid()
        {
            _exit(62)
        }
    }
    DELIVERED.fetch_add(1, SeqCst);
}
fn interrupt() -> thread::JoinHandle<()> {
    // SAFETY: The leader remains alive and joins this worker.
    let leader = unsafe { pthread_self() };
    thread::spawn(move || {
        delay(20);
        // SAFETY: leader is live until after this worker has joined.
        assert_eq!(unsafe { pthread_kill(leader, SIGUSR1) }, 0);
    })
}
fn timer(clock: i32, flags: i32) -> Fd {
    // SAFETY: No pointer arguments.
    Fd::take(unsafe { timerfd_create(clock, flags) })
}
fn arm(fd: &Fd, flags: i32, setting: &itimerspec) -> itimerspec {
    let mut old = oneshot();
    // SAFETY: Both itimerspec records remain live for the call.
    assert_eq!(
        unsafe { timerfd_settime(fd.raw(), flags, setting, &mut old) },
        0
    );
    old
}
fn oneshot() -> itimerspec {
    itimerspec {
        it_interval: duration(0),
        it_value: duration(20_000_000),
    }
}
pub fn check() {
    // SAFETY: The handler has sigaction's extended ABI and all records
    // are initialized before use. The leader owns the signal state.
    unsafe {
        let mut action: sigaction = mem::zeroed();
        action.sa_sigaction = handler as *const () as usize;
        action.sa_flags = SA_SIGINFO;
        assert_eq!(sigemptyset(&mut action.sa_mask), 0);
        assert_eq!(sigaction(SIGUSR1, &action, ptr::null_mut()), 0);
        assert_eq!(raise(SIGUSR1), 0);
        assert_eq!(DELIVERED.load(SeqCst), 1);
    }
    periodic();
    ppoll_timers();
    select_sets();
}
fn periodic() {
    let fd = timer(CLOCK_MONOTONIC, TFD_NONBLOCK | TFD_CLOEXEC);
    assert_eq!(fd.flags(F_GETFD), FD_CLOEXEC);
    assert_ne!(fd.flags(F_GETFL) & O_NONBLOCK, 0);
    let link = std::fs::read_link(format!("/proc/self/fd/{}", fd.raw())).unwrap();
    assert_eq!(link.as_os_str(), "anon_inode:[timerfd]");
    let setting = itimerspec {
        it_interval: duration(5_000_000),
        it_value: duration(1_000_000),
    };
    arm(&fd, 0, &setting);
    delay(35);
    assert!(fd.read() >= 3);
    let mut old = oneshot();
    // SAFETY: Bad flag/time inputs still refer to valid records.
    unsafe {
        assert_eq!(timerfd_gettime(fd.raw(), &mut old), 0);
        assert_eq!(old.it_interval.tv_nsec, 5_000_000);
        assert!(old.it_value.tv_sec == 0 && old.it_value.tv_nsec <= 5_000_000);
        let mut bad = setting;
        bad.it_value.tv_nsec = 1_000_000_000;
        rejected!(timerfd_settime(fd.raw(), 0, &bad, ptr::null_mut()), EINVAL);
        rejected!(
            timerfd_settime(fd.raw(), 2, &setting, ptr::null_mut()),
            EINVAL
        );
    }
    let ep = Fd::epoll(EPOLL_CLOEXEC);
    ep.watch(EPOLL_CTL_ADD, &fd, EPOLLIN | EPOLLET | EPOLLONESHOT, 0x71);
    assert_eq!(arm(&fd, 0, &oneshot()).it_interval.tv_nsec, 5_000_000);
    let event = ep.wait(1000).unwrap();
    assert_eq!(event.u64, 0x71);
    assert_ne!(event.events & EPOLLIN as u32, 0);
    let duplicate = fd.duplicate();
    let old_number = fd.raw();
    drop(fd);
    let reused = Fd::open(c"/dev/null", O_RDONLY);
    assert_eq!(reused.raw(), old_number);
    assert_eq!(duplicate.read(), 1);
    let mut word = 0_u64;
    // SAFETY: One initialized result per synchronous call.
    unsafe {
        rejected!(read(duplicate.raw(), (&raw mut word).cast(), 8), EAGAIN);
        assert_eq!(timerfd_gettime(duplicate.raw(), &mut old), 0);
        assert_eq!((old.it_value.tv_sec, old.it_value.tv_nsec), (0, 0));
    }
    drop((reused, duplicate, ep));
    for clock in [CLOCK_REALTIME, CLOCK_BOOTTIME] {
        let fd = timer(clock, 0);
        arm(
            &fd,
            TFD_TIMER_ABSTIME,
            &itimerspec {
                it_interval: duration(0),
                it_value: now(clock),
            },
        );
        assert_eq!(fd.read(), 1);
    }
    let blocking = timer(CLOCK_MONOTONIC, 0);
    let worker = interrupt();
    // SAFETY: The 8-byte destination remains valid across interruption.
    rejected!(
        unsafe { read(blocking.raw(), (&raw mut word).cast(), 8) },
        EINTR
    );
    worker.join().unwrap();
    assert_eq!(DELIVERED.load(SeqCst), 2);
}

fn ppoll_timers() {
    let clock = timer(CLOCK_MONOTONIC, TFD_NONBLOCK);
    let metadata = Fd::open(c"/dev/null", O_PATH);
    let mut set = [clock.raw(), -1, 9999, metadata.raw()].map(|fd| pollfd {
        fd,
        events: POLLIN,
        revents: 0,
    });
    arm(&clock, 0, &oneshot());
    // SAFETY: Only two entries are used after the last fd is closed.
    unsafe {
        assert_eq!(ppoll(set.as_mut_ptr(), 4, &duration(0), ptr::null()), 2);
        assert_eq!(
            [set[1].revents, set[2].revents, set[3].revents],
            [0, POLLNVAL, POLLNVAL]
        );
        drop(metadata);
        assert_eq!(
            ppoll(set.as_mut_ptr(), 2, &duration(1_000_000_000), ptr::null()),
            1
        );
        assert_eq!(set[0].revents, POLLIN);
        assert_eq!(clock.read(), 1);
        drop(clock);
        assert_eq!(
            ppoll(ptr::null_mut(), 0, &duration(1_000_000), ptr::null()),
            0
        );
    }
    report("LAUNCH_PPOLL_OK invalid=1 ignored=1 timer_wake=1 timeout=1");
    report("LAUNCH_TIMERS_OK periodic=1 absolute=1 poll=1 lifetime=1 interrupted=1");
}

fn select_sets() {
    let count = Fd::event(1, EFD_NONBLOCK | EFD_CLOEXEC);
    let fd = count.raw();
    assert!(fd >= 0 && (fd as usize) < FD_SETSIZE);
    // SAFETY: The sets are initialized and all selected numeric
    // descriptors are below the width of Bionic's fd_set.
    unsafe {
        let mut readers: fd_set = mem::zeroed();
        FD_ZERO(&mut readers);
        FD_SET(fd, &mut readers);
        let (mut writers, mut exceptions) = (readers, readers);
        let mut zero: timeval = mem::zeroed();
        assert_eq!(
            select(
                fd + 1,
                &mut readers,
                &mut writers,
                &mut exceptions,
                &mut zero
            ),
            2
        );
        assert!(FD_ISSET(fd, &readers) && FD_ISSET(fd, &writers) && !FD_ISSET(fd, &exceptions));
        assert_eq!(count.read(), 1);
        let mut wait = duration(1_000_000);
        assert_eq!(
            pselect(
                fd + 1,
                &mut readers,
                ptr::null_mut(),
                ptr::null_mut(),
                &wait,
                ptr::null()
            ),
            0
        );
        assert!(!FD_ISSET(fd, &readers));
        assert_eq!(wait.tv_nsec, 1_000_000);
        drop(count);
        FD_SET(fd, &mut readers);
        rejected!(
            pselect(
                fd + 1,
                &mut readers,
                ptr::null_mut(),
                ptr::null_mut(),
                &wait,
                ptr::null()
            ),
            EBADF
        );

        // The public wrapper preserves its input. Check timeout writeback
        // using the kernel ABI directly for expiry, readiness and EINTR.
        assert_eq!(
            syscall(SYS_ppoll, 0usize, 0usize, &mut wait, 0usize, 0usize),
            0
        );
        assert_eq!((wait.tv_sec, wait.tv_nsec), (0, 0));
        let clock = timer(CLOCK_MONOTONIC, TFD_NONBLOCK);
        let fd = clock.raw();
        assert!(fd >= 0 && (fd as usize) < FD_SETSIZE);
        FD_ZERO(&mut readers);
        FD_SET(fd, &mut readers);
        arm(&clock, 0, &oneshot());
        wait = duration(2_000_000_000);
        assert_eq!(
            syscall(
                SYS_pselect6,
                fd + 1,
                &mut readers,
                0usize,
                0usize,
                &mut wait,
                0usize
            ),
            1
        );
        assert!(
            FD_ISSET(fd, &readers) && wait.tv_sec < 2 && (wait.tv_sec != 0 || wait.tv_nsec != 0)
        );
        assert_eq!(clock.read(), 1);
        drop(clock);
        let mut one: sigset_t = mem::zeroed();
        let (mut before, mut during, mut after) = (one, one, one);
        assert_eq!(sigemptyset(&mut one), 0);
        assert_eq!(sigaddset(&mut one, SIGUSR1), 0);
        assert_eq!(pthread_sigmask(SIG_BLOCK, &one, &mut before), 0);
        assert_eq!(sigemptyset(&mut during), 0);
        #[repr(C)]
        struct Mask {
            bits: *const sigset_t,
            bytes: usize,
        }
        let mut mask = Mask {
            bits: &during,
            bytes: 1,
        };
        wait = duration(2_000_000_000);
        rejected!(
            syscall(SYS_pselect6, 0, 0usize, 0usize, 0usize, &mut wait, &mask),
            EINVAL
        );
        mask.bytes = size_of::<sigset_t>();
        let worker = interrupt();
        rejected!(
            syscall(SYS_pselect6, 0, 0usize, 0usize, 0usize, &mut wait, &mask),
            EINTR
        );
        worker.join().unwrap();
        assert_eq!(DELIVERED.load(SeqCst), 3);
        assert!(wait.tv_sec < 2 && (wait.tv_sec != 0 || wait.tv_nsec != 0));
        assert_eq!(pthread_sigmask(SIG_SETMASK, &before, &mut after), 0);
        assert_eq!(sigismember(&after, SIGUSR1), 1);
    }
    report(
        "LAUNCH_SELECT_OK sets=2 invalid=1 timeout=1 timer_wake=1 remaining=1 interrupted=1 restored=1",
    );
}
