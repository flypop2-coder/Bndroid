//! Bionic eventfd and epoll workload for the Android ABI. Raw descriptors
//! cross a thread boundary only to test a blocked operation's lifetime.
#![deny(unsafe_op_in_unsafe_fn)]
use bndroid_abi_probes::{Fd, delay, duration, monotonic, read_word, rejected, report, write_word};
use libc::*;
use std::{
    mem,
    os::unix::thread::JoinHandleExt,
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
    },
    thread,
};
const TOKEN: u64 = 0x1234_5678_9abc_def0;
const _: () = assert!(size_of::<epoll_event>() == 16);
static HANDLED: AtomicU32 = AtomicU32::new(0);
extern "C" fn handler(sig: i32) {
    if sig != SIGUSR1 {
        // SAFETY: _exit is async-signal-safe.
        unsafe { _exit(93) }
    }
    HANDLED.fetch_add(1, SeqCst);
}

unsafe extern "C" {
    fn epoll_pwait(
        ep: i32,
        events: *mut epoll_event,
        count: i32,
        ms: i32,
        mask: *const sigset_t,
    ) -> i32;
}
struct Waiter {
    job: thread::JoinHandle<()>,
    done: Arc<AtomicBool>,
}
impl Waiter {
    fn start(f: impl FnOnce() + Send + 'static) -> Self {
        let ready = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let (entered, finished) = (ready.clone(), done.clone());
        let job = thread::spawn(move || {
            entered.store(true, SeqCst);
            f();
            finished.store(true, SeqCst);
        });
        while !ready.load(SeqCst) {
            delay(1);
        }
        delay(30);
        assert!(!done.load(SeqCst));
        Self { job, done }
    }
    fn signal(&self) {
        // SAFETY: A joinable thread retains its pthread identity until joined.
        assert_eq!(
            unsafe { pthread_kill(self.job.as_pthread_t() as pthread_t, SIGUSR1) },
            0
        );
    }
    fn finished(&self) -> bool {
        self.done.load(SeqCst)
    }
    fn join(self) {
        self.job.join().unwrap();
        assert!(self.done.load(SeqCst));
    }
}
fn counters() {
    // SAFETY: All reads and writes are bounded by their stack objects.
    // iovecs split one word at two different byte boundaries.
    unsafe {
        rejected!(eventfd(0, 4), EINVAL);
        let fd = Fd::event(0, EFD_NONBLOCK | EFD_CLOEXEC);
        assert_eq!(fd.flags(F_GETFD), FD_CLOEXEC);
        assert_ne!(fd.flags(F_GETFL) & O_NONBLOCK, 0);
        let mut v = 0_u64;
        rejected!(read(fd.raw(), (&raw mut v).cast(), 8), EAGAIN);
        rejected!(read(fd.raw(), (&raw mut v).cast(), 7), EINVAL);
        rejected!(write(fd.raw(), (&raw const v).cast(), 7), EINVAL);
        v = u64::MAX;
        rejected!(write(fd.raw(), (&raw const v).cast(), 8), EINVAL);
        fd.write(5);
        fd.write(7);
        assert_eq!(fd.read(), 12);
        fd.write(u64::MAX - 1);
        v = 1;
        rejected!(write(fd.raw(), (&raw const v).cast(), 8), EAGAIN);
        assert_eq!(fd.read(), u64::MAX - 1);
        fd.write(0);
        rejected!(read(fd.raw(), (&raw mut v).cast(), 8), EAGAIN);
        let mut src = 0x0102_0304_0506_0708_u64.to_ne_bytes();
        let mut dst = [0u8; 8];
        fn segments(bytes: &mut [u8], split: usize) -> [iovec; 2] {
            let (a, b) = bytes.split_at_mut(split);
            [a, b].map(|s| iovec {
                iov_base: s.as_mut_ptr().cast(),
                iov_len: s.len(),
            })
        }
        assert_eq!(writev(fd.raw(), segments(&mut src, 3).as_ptr(), 2), 8);
        assert_eq!(readv(fd.raw(), segments(&mut dst, 5).as_ptr(), 2), 8);
        assert_eq!(src, dst);
        let alias = fd.duplicate();
        assert_eq!(fcntl(alias.raw(), F_SETFD, 0), 0);
        assert_eq!(fd.flags(F_GETFD), FD_CLOEXEC);
        assert_eq!(fcntl(alias.raw(), F_SETFL, 0), 0);
        assert_eq!(fd.flags(F_GETFL) & O_NONBLOCK, 0);
        alias.write(9);
        let mut words = [0_u64, 0x55];
        assert_eq!(read(fd.raw(), words.as_mut_ptr().cast(), 16), 8);
        assert_eq!(words, [9, 0x55]);
        drop((alias, fd));
        let semaphore = Fd::event(3, EFD_SEMAPHORE | EFD_NONBLOCK);
        for _ in 0..3 {
            assert_eq!(semaphore.read(), 1);
        }
        rejected!(read(semaphore.raw(), (&raw mut v).cast(), 8), EAGAIN);
    }
}

fn modes() {
    // SAFETY: The Bionic calls copy buffers synchronously. The deliberate
    // EFAULT cases pass an unmapped guest address to the syscall without
    // forming a Rust reference. No Rust code accesses that address.
    unsafe {
        rejected!(epoll_create1(1), EINVAL);
        let ep = Fd::epoll(EPOLL_CLOEXEC);
        let (a, b) = (Fd::event(0, EFD_NONBLOCK), Fd::event(0, EFD_NONBLOCK));
        assert_eq!(ep.flags(F_GETFD), FD_CLOEXEC);
        let mut event = epoll_event {
            events: EPOLLIN as u32,
            u64: 1,
        };
        let mut result = [event; 2];
        rejected!(
            epoll_ctl(ep.raw(), EPOLL_CTL_ADD, ep.raw(), &mut event),
            EINVAL
        );
        let plain = Fd::open(c"/dev/null", O_RDONLY);
        rejected!(
            epoll_ctl(ep.raw(), EPOLL_CTL_ADD, plain.raw(), &mut event),
            EPERM
        );
        drop(plain);
        let invalid = ptr::without_provenance_mut(0x4008_0000);
        rejected!(epoll_ctl(ep.raw(), EPOLL_CTL_ADD, a.raw(), invalid), EFAULT);
        ep.watch(EPOLL_CTL_ADD, &a, EPOLLIN, TOKEN);
        rejected!(
            epoll_ctl(ep.raw(), EPOLL_CTL_ADD, a.raw(), &mut event),
            EEXIST
        );
        rejected!(epoll_wait(ep.raw(), result.as_mut_ptr(), 0, 0), EINVAL);
        assert!(ep.wait(0).is_none());
        a.write(1);
        for _ in 0..2 {
            let got = ep.wait(0).unwrap();
            assert_eq!((got.events, got.u64), (EPOLLIN as u32, TOKEN));
        }
        ep.watch(EPOLL_CTL_MOD, &a, EPOLLIN | EPOLLET, 2);
        assert_eq!(ep.wait(0).unwrap().u64, 2);
        assert!(ep.wait(0).is_none());
        a.write(1);
        assert!(ep.wait(0).is_some());
        assert_eq!(a.read(), 2);
        assert!(ep.wait(0).is_none());
        ep.watch(EPOLL_CTL_MOD, &a, EPOLLIN | EPOLLONESHOT, 3);
        a.write(1);
        rejected!(epoll_wait(ep.raw(), invalid, 1, 0), EFAULT);
        assert_eq!(ep.wait(0).unwrap().u64, 3);
        assert!(ep.wait(0).is_none());
        ep.watch(EPOLL_CTL_MOD, &a, EPOLLIN | EPOLLONESHOT, 4);
        assert_eq!(ep.wait(0).unwrap().u64, 4);
        ep.watch(EPOLL_CTL_MOD, &a, EPOLLIN, 10);
        ep.watch(EPOLL_CTL_ADD, &b, EPOLLIN, 20);
        b.write(1);
        assert_ne!(ep.wait(0).unwrap().u64, ep.wait(0).unwrap().u64);
        assert_eq!((a.read(), b.read()), (1, 1));
        let start = monotonic();
        assert_eq!(epoll_wait(ep.raw(), result.as_mut_ptr(), 2, 20), 0);
        assert!(monotonic() - start >= 20_000_000);
        let mut time = duration(15_000_000);
        let start = monotonic();
        assert_eq!(
            syscall(
                SYS_epoll_pwait2,
                ep.raw(),
                result.as_mut_ptr(),
                2,
                &time,
                0usize,
                8usize
            ),
            0
        );
        assert!(monotonic() - start >= 15_000_000);
        time.tv_nsec = 1_000_000_000;
        rejected!(
            syscall(
                SYS_epoll_pwait2,
                ep.raw(),
                result.as_mut_ptr(),
                2,
                &time,
                0usize,
                8usize
            ),
            EINVAL
        );
        let mut empty: sigset_t = mem::zeroed();
        assert_eq!(sigemptyset(&mut empty), 0);
        rejected!(
            syscall(
                SYS_epoll_pwait,
                ep.raw(),
                result.as_mut_ptr(),
                2,
                0,
                &empty,
                4usize
            ),
            EINVAL
        );
        ep.watch(EPOLL_CTL_DEL, &a, 0, 0);
        ep.watch(EPOLL_CTL_DEL, &b, 0, 0);
    }
}

fn lifetimes() {
    let ep = Fd::epoll(0);
    let fd = Fd::event(0, 0);
    let alias = fd.duplicate();
    ep.watch(EPOLL_CTL_ADD, &fd, EPOLLIN, 11);
    let old = fd.raw();
    drop(fd);
    let reused = Fd::event(0, EFD_NONBLOCK);
    assert_eq!(reused.raw(), old);
    let mut event = epoll_event {
        events: EPOLLIN as u32,
        u64: 0,
    };
    // SAFETY: The kernel copies one initialized event structure.
    rejected!(
        unsafe { epoll_ctl(ep.raw(), EPOLL_CTL_MOD, reused.raw(), &mut event) },
        ENOENT
    );
    reused.write(9);
    assert!(ep.wait(0).is_none());
    alias.write(7);
    assert_eq!(ep.wait(0).unwrap().u64, 11);
    drop(alias);
    assert!(ep.wait(0).is_none());
    ep.watch(EPOLL_CTL_ADD, &reused, EPOLLIN, 12);
    assert_eq!(ep.wait(0).unwrap().u64, 12);
    drop((ep, reused));

    let fd = Fd::event(0, 0);
    let alias = fd.duplicate();
    let old = fd.raw();
    let reader = Waiter::start(move || assert_eq!(read_word(old), 42));
    drop(fd);
    let reused = Fd::event(0, EFD_NONBLOCK);
    assert_eq!(reused.raw(), old);
    alias.write(42);
    reader.join();
    drop((alias, reused));

    let fd = Fd::event(0, 0);
    fd.write(u64::MAX - 1);
    let old = fd.raw();
    let writer = Waiter::start(move || write_word(old, 1));
    assert_eq!(fd.read(), u64::MAX - 1);
    writer.join();
    assert_eq!(fd.read(), 1);
    drop(fd);

    let ep = Fd::epoll(0);
    let fd = Fd::event(0, 0);
    ep.watch(EPOLL_CTL_ADD, &fd, EPOLLIN, TOKEN);
    let old = ep.raw();
    let observer = Waiter::start(move || {
        let mut event = epoll_event { events: 0, u64: 0 };
        // SAFETY: one stack-owned result, the descriptor is retained by the blocked wait.
        assert_eq!(unsafe { epoll_wait(old, &mut event, 1, 1000) }, 1);
        assert_eq!((event.events, event.u64), (EPOLLIN as u32, TOKEN));
    });
    drop(ep);
    let reused = Fd::event(0, EFD_NONBLOCK);
    assert_eq!(reused.raw(), old);
    fd.write(1);
    observer.join();
}
fn contention() {
    let count = Fd::event(0, EFD_SEMAPHORE);
    let fd = count.raw();
    let take = move || assert_eq!(read_word(fd), 1);
    let first = Waiter::start(take);
    let second = Waiter::start(take);
    count.write(1);
    delay(50);
    assert_ne!(first.finished(), second.finished());
    count.write(1);
    first.join();
    second.join();
}
fn signals() {
    // SAFETY: the installed signal handler only uses lock-free atomics.
    // All masks and the event record remain live through each syscall.
    unsafe {
        let mut action: sigaction = mem::zeroed();
        action.sa_sigaction = handler as *const () as usize;
        assert_eq!(sigemptyset(&mut action.sa_mask), 0);
        assert_eq!(sigaction(SIGUSR1, &action, ptr::null_mut()), 0);
        let counter = Fd::event(0, 0);
        let fd = counter.raw();
        let task = Waiter::start(move || {
            let mut v = 0_u64;
            rejected!(read(fd, (&raw mut v).cast(), 8), EINTR);
        });
        task.signal();
        task.join();
        assert_eq!(HANDLED.load(SeqCst), 1);
        action.sa_flags = SA_RESTART;
        assert_eq!(sigaction(SIGUSR1, &action, ptr::null_mut()), 0);
        let task = Waiter::start(move || assert_eq!(read_word(fd), 73));
        task.signal();
        delay(40);
        assert_eq!(HANDLED.load(SeqCst), 2);
        assert!(!task.finished());
        counter.write(73);
        task.join();

        // A sleeping read must revalidate its output after a wake.
        // Pass only the raw syscall address between threads, never a
        // reference. The page is unmapped before the event becomes ready.
        let page = mmap(
            ptr::null_mut(),
            4096,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        );
        assert_ne!(page, MAP_FAILED);
        let dest = page.expose_provenance();
        let task = Waiter::start(move || {
            rejected!(syscall(SYS_read, fd, dest, 8usize), EFAULT);
        });
        assert_eq!(munmap(page, 4096), 0);
        counter.write(1);
        task.join();
        drop(counter);

        let ep = Fd::epoll(0);
        let raw = ep.raw();
        let task = Waiter::start(move || {
            let mut event = epoll_event { events: 0, u64: 0 };
            rejected!(epoll_wait(raw, &mut event, 1, -1), EINTR);
        });
        task.signal();
        task.join();
        assert_eq!(HANDLED.load(SeqCst), 3);
        let mut mask: sigset_t = mem::zeroed();
        let (mut empty, mut original, mut after) = (mask, mask, mask);
        assert_eq!(sigemptyset(&mut mask), 0);
        assert_eq!(sigaddset(&mut mask, SIGUSR1), 0);
        assert_eq!(sigemptyset(&mut empty), 0);
        assert_eq!(pthread_sigmask(SIG_BLOCK, &mask, &mut original), 0);
        assert_eq!(pthread_kill(pthread_self(), SIGUSR1), 0);
        assert_eq!(HANDLED.load(SeqCst), 3);
        let mut event = epoll_event { events: 0, u64: 0 };
        rejected!(epoll_pwait(raw, &mut event, 1, 1000, &empty), EINTR);
        assert_eq!(HANDLED.load(SeqCst), 4);
        for timeout in [false, true] {
            if timeout {
                assert_eq!(epoll_pwait(raw, &mut event, 1, 0, &empty), 0);
            }
            assert_eq!(pthread_sigmask(SIG_SETMASK, ptr::null(), &mut after), 0);
            assert_eq!(sigismember(&after, SIGUSR1), 1);
        }
        assert_eq!(pthread_sigmask(SIG_SETMASK, &original, ptr::null_mut()), 0);
    }
}
fn nested() {
    let child = Fd::epoll(0);
    let parent = Fd::epoll(0);
    let fd = Fd::event(0, 0);
    child.watch(EPOLL_CTL_ADD, &fd, EPOLLIN | EPOLLET, 21);
    parent.watch(EPOLL_CTL_ADD, &child, EPOLLIN | EPOLLET, 22);
    let mut event = epoll_event {
        events: EPOLLIN as u32,
        u64: 0,
    };
    // SAFETY: The kernel copies one initialized event.
    rejected!(
        unsafe { epoll_ctl(child.raw(), EPOLL_CTL_ADD, parent.raw(), &mut event) },
        ELOOP
    );
    fd.write(1);
    assert_eq!(parent.wait(0).unwrap().u64, 22);
    assert_eq!(child.wait(0).unwrap().u64, 21);
    assert!(parent.wait(0).is_none());
    drop((fd, child, parent));
}
fn main() {
    counters();
    modes();
    lifetimes();
    contention();
    signals();
    nested();
    // Keep the final wait live through process exit. The kernel must
    // cancel the sibling, release its open description and remove watches.
    let ep = Fd::epoll(0);
    let _pending = Waiter::start(move || {
        let _ = ep.wait(-1);
        // SAFETY: Reaching this path violates the pending-exit contract.
        unsafe { _exit(94) }
    });
    report(
        "POLL_NATIVE_OK counter=1 semaphore=1 epoll=1 vectors=1 nested=1 lifetime=1 race=1 signals=1 timeout=1 pending_exit=1",
    );
}
