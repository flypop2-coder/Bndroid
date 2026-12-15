//! Real Android waits, interruption, restart and absolute deadlines.
use super::{LEADER, REALTIME, WORD, blocked, checked, restore, set};
use bndroid_abi_probes::{delay, duration, monotonic, now, rejected, report};
use libc::*;
use std::{
    mem,
    os::unix::thread::JoinHandleExt,
    ptr,
    sync::atomic::{AtomicI32, Ordering::SeqCst},
    thread,
};

const WAIT: i32 = FUTEX_WAIT | FUTEX_PRIVATE_FLAG;
const WAKE: i32 = FUTEX_WAKE | FUTEX_PRIVATE_FLAG;
static READY: AtomicI32 = AtomicI32::new(0);
static SOURCE: AtomicI32 = AtomicI32::new(0);
static TARGET: AtomicI32 = AtomicI32::new(0);
unsafe extern "C" {
    fn sigwaitinfo(set: *const sigset_t, info: *mut siginfo_t) -> i32;
}
#[derive(Clone, Copy)]
pub enum Request {
    Interrupted,
    Restart,
    Timeout,
    Sleep,
    Queued,
    Leader,
}
fn work(kind: Request) {
    let rt = REALTIME.load(SeqCst);
    READY.store(1, SeqCst);
    // SAFETY: WORD is static and aligned. All masks, timeout and
    // siginfo arguments are initialized and owned by this worker.
    unsafe {
        match kind {
            Request::Sleep => {
                let mut remaining = duration(0);
                rejected!(nanosleep(&duration(1_000_000_000), &mut remaining), EINTR);
                assert!(
                    remaining.tv_sec == 0
                        && remaining.tv_nsec > 500_000_000
                        && remaining.tv_nsec < 1_000_000_000
                );
            }
            Request::Queued => {
                let mut info: siginfo_t = mem::zeroed();
                assert_eq!(sigwaitinfo(&set(rt), &mut info), rt);
                assert_eq!(info.si_pid(), getpid());
            }
            Request::Leader => {
                delay(20);
                assert_eq!(
                    syscall(SYS_tgkill, getpid(), LEADER.load(SeqCst), SIGUSR1),
                    0
                );
            }
            _ => {
                let timeout = duration(200_000_000);
                let bound = if matches!(kind, Request::Timeout) {
                    &timeout as *const timespec
                } else {
                    ptr::null()
                };
                let start = monotonic();
                let status = syscall(SYS_futex, WORD.as_ptr(), WAIT, 0, bound, 0, 0);
                match kind {
                    Request::Interrupted => rejected!(status, EINTR),
                    Request::Restart => {
                        assert_eq!(status, 0);
                        assert_eq!(WORD.load(SeqCst), 1);
                    }
                    Request::Timeout => {
                        rejected!(status, ETIMEDOUT);
                        assert!((180_000_000..300_000_000).contains(&(monotonic() - start)));
                    }
                    _ => unreachable!(),
                }
            }
        }
    }
}
pub fn launch(kind: Request) -> thread::JoinHandle<()> {
    READY.store(0, SeqCst);
    WORD.store(0, SeqCst);
    let task = thread::spawn(move || work(kind));
    while READY.load(SeqCst) == 0 {
        thread::yield_now();
    }
    task
}
fn signal(task: &thread::JoinHandle<()>, kind: i32, ms: u32) {
    delay(ms);
    // SAFETY: only joinable, still-live worker handles enter this function.
    assert_eq!(
        unsafe { pthread_kill(task.as_pthread_t() as pthread_t, kind) },
        0
    );
}
fn join(task: thread::JoinHandle<()>) {
    task.join().unwrap();
    checked();
}
pub fn check(action: &mut sigaction) {
    let rt = REALTIME.load(SeqCst);
    let worker = launch(Request::Interrupted);
    signal(&worker, SIGUSR1, 20);
    join(worker);
    action.sa_flags |= SA_RESTART;
    // SAFETY: the action is initialized by the leader at startup.
    assert_eq!(unsafe { sigaction(SIGUSR1, action, ptr::null_mut()) }, 0);
    let worker = launch(Request::Restart);
    signal(&worker, SIGUSR1, 20);
    delay(20);
    WORD.store(1, SeqCst);
    // SAFETY: an aligned static atomic is the common futex key.
    assert_eq!(
        unsafe { syscall(SYS_futex, WORD.as_ptr(), WAKE, 1, 0usize, 0, 0) },
        1
    );
    join(worker);
    for (kind, ms) in [(Request::Timeout, 150), (Request::Sleep, 20)] {
        let worker = launch(kind);
        signal(&worker, SIGUSR1, ms);
        join(worker);
    }
    let previous = blocked(rt);
    let worker = launch(Request::Queued);
    signal(&worker, rt, 20);
    join(worker);
    // SAFETY: timeouts and masks remain live during these waits.
    unsafe {
        let mut info: siginfo_t = mem::zeroed();
        rejected!(
            sigtimedwait(&set(rt), &mut info, &duration(10_000_000)),
            EAGAIN
        );
        restore(&previous);
        let initial = blocked(SIGUSR1);
        let worker = launch(Request::Leader);
        let mut empty: sigset_t = mem::zeroed();
        assert_eq!(sigemptyset(&mut empty), 0);
        rejected!(sigsuspend(&empty), EINTR);
        join(worker);
        assert_eq!(sigprocmask(SIG_SETMASK, ptr::null(), &mut empty), 0);
        assert_eq!(sigismember(&empty, SIGUSR1), 1);
        restore(&initial);
    }
}

fn requeue(compare: bool) {
    const MOVE: i32 = FUTEX_REQUEUE | FUTEX_PRIVATE_FLAG;
    const CMP: i32 = FUTEX_CMP_REQUEUE | FUTEX_PRIVATE_FLAG;
    READY.store(0, SeqCst);
    let workers: [_; 3] = std::array::from_fn(|_| {
        thread::spawn(|| {
            READY.fetch_add(1, SeqCst);
            // SAFETY: the source and target futexes live for the process lifetime.
            assert_eq!(
                unsafe { syscall(SYS_futex, SOURCE.as_ptr(), WAIT, 0, 0usize, 0, 0) },
                0
            );
        })
    });
    while READY.load(SeqCst) < 3 {
        thread::yield_now();
    }
    delay(20);
    // SAFETY: wait keys point to aligned static atomics. The EFAULT
    // call passes a deliberately unmapped destination to the guest kernel.
    unsafe {
        let src = SOURCE.as_ptr();
        let dst = TARGET.as_ptr();
        rejected!(syscall(SYS_futex, src, CMP, 1, 2, dst, 1), EAGAIN);
        rejected!(syscall(SYS_futex, src, MOVE, -1, 2, dst, 0), EINVAL);
        rejected!(
            syscall(SYS_futex, src, MOVE, 1, 2, 0x4008_0000usize, 0),
            EFAULT
        );
        assert_eq!(
            syscall(
                SYS_futex,
                src,
                if compare { CMP } else { MOVE },
                1,
                2,
                dst,
                0
            ),
            3
        );
        assert_eq!(syscall(SYS_futex, src, WAKE, 3, 0usize, 0, 0), 0);
        assert_eq!(syscall(SYS_futex, dst, WAKE, 3, 0usize, 0, 0), 2);
    }
    for worker in workers {
        join(worker);
    }
}
fn nanos(time: timespec) -> i64 {
    time.tv_sec * 1_000_000_000 + time.tv_nsec
}
pub fn synchronization() {
    requeue(false);
    requeue(true);
    let real = now(CLOCK_REALTIME);
    assert!(real.tv_sec > 1_600_000_000);
    // SAFETY: kernel timeval and two-word timezone outputs. Negative
    // addresses are used only for expected invalid-buffer returns.
    unsafe {
        let mut wall: timeval = mem::zeroed();
        let mut zone = [1_i32, 1];
        assert_eq!(syscall(SYS_gettimeofday, &mut wall, zone.as_mut_ptr()), 0);
        assert_eq!(zone, [0, 0]);
        assert!((real.tv_sec..=real.tv_sec + 1).contains(&wall.tv_sec));
        assert!((0..1_000_000).contains(&wall.tv_usec));
        assert_eq!(syscall(SYS_gettimeofday, 0usize, 0usize), 0);
        rejected!(syscall(SYS_gettimeofday, 0x4008_0000usize, 0usize), EFAULT);
        rejected!(syscall(SYS_gettimeofday, 0usize, 0x4008_0000usize), EFAULT);
    }
    let coarse = now(CLOCK_REALTIME_COARSE);
    assert!((real.tv_sec - 1..=real.tv_sec + 1).contains(&coarse.tv_sec));
    let deadline = duration(nanos(real) + 30_000_000);
    let start = monotonic();
    // SAFETY: the absolute timespec and futex remain live throughout.
    rejected!(
        unsafe {
            syscall(
                SYS_futex,
                SOURCE.as_ptr(),
                FUTEX_WAIT_BITSET | FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME,
                0,
                &deadline,
                0,
                u32::MAX,
            )
        },
        ETIMEDOUT
    );
    assert!((25_000_000..100_000_000).contains(&(monotonic() - start)));
    let later = now(CLOCK_REALTIME);
    assert!((25_000_000..100_000_000).contains(&(nanos(later) - nanos(real))));
    let end = duration(nanos(later) + 20_000_000);
    let start = monotonic();
    // SAFETY: an absolute sleep ignores the remaining time output.
    assert_eq!(
        unsafe { clock_nanosleep(CLOCK_REALTIME, TIMER_ABSTIME, &end, ptr::null_mut()) },
        0
    );
    assert!((15_000_000..100_000_000).contains(&(monotonic() - start)));
    report("ART_SYNC_OK requeue=1 realtime_clock=1 absolute_wait=1");
}
