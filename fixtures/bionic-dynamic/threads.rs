//! Bionic owns the pthreads and their stacks. Per-run state lives through
//! all joins. Detached workers only reach static state and their own TLS.
use crate::{Compute, Plugin, dprintf, files, say};
use core::{
    arch::asm,
    cell::UnsafeCell,
    mem::MaybeUninit,
    ptr::{null, null_mut},
    sync::atomic::{AtomicI32, Ordering::SeqCst},
};
use libc::*;

const WORKERS: usize = 4;
static DESTRUCTORS: AtomicI32 = AtomicI32::new(0);
static DETACHED: AtomicI32 = AtomicI32::new(0);
static KEY: AtomicI32 = AtomicI32::new(0);
tls_word!(worker_tls, ".tdata", 19);

macro_rules! check {
    ($expr:expr) => {
        if !$expr {
            crate::dprintf(
                2,
                c"THREAD_CHECK_FAILED line=%d errno=%d\n".as_ptr(),
                line!() as i32,
                *libc::__errno(),
            );
            libc::_exit(1);
        }
    };
}

mod lifecycle;
mod waits;

unsafe extern "C" {
    fn pthread_setname_np(thread: pthread_t, name: *const c_char) -> i32;
}

fn delay(nanos: i64) {
    let pause = timespec {
        tv_sec: 0,
        tv_nsec: nanos,
    };
    // SAFETY: valid relative timeout. No remainder is requested.
    unsafe {
        check!(nanosleep(&pause, null_mut()) == 0);
    }
}
unsafe extern "C" fn destroy_value(value: *mut c_void) {
    // SAFETY: each pthread owns one allocation associated with this key.
    unsafe {
        check!(!value.is_null());
        free(value);
        DESTRUCTORS.fetch_add(1, SeqCst);
    }
}
fn set_key(size: usize) {
    let key = KEY.load(SeqCst);
    // SAFETY: the key remains live through the last destructor.
    unsafe {
        let ptr = malloc(size);
        check!(
            !ptr.is_null() && pthread_setspecific(key, ptr) == 0 && pthread_getspecific(key) == ptr
        );
    }
}

struct Run {
    main_pid: pid_t,
    fd: i32,
    compute: Compute,
    mutex: UnsafeCell<pthread_mutex_t>,
    barrier: UnsafeCell<MaybeUninit<pthread_barrier_t>>,
    counter: UnsafeCell<i32>,
}
// SAFETY: worker startup and pthread_join bracket all access. Bionic
// serializes the counter with mutex and handles concurrent barrier calls.
unsafe impl Sync for Run {}
impl Run {
    fn barrier(&self) {
        // SAFETY: no teardown until all five participants have left.
        unsafe {
            let result = pthread_barrier_wait(self.barrier.get().cast());
            check!(result == 0 || result == PTHREAD_BARRIER_SERIAL_THREAD);
        }
    }
    fn contend(&self) {
        // SAFETY: each reference to the non-atomic counter lies wholly
        // within the pthread critical section. fd stays live through join.
        unsafe {
            for i in 0..300 {
                check!(pthread_mutex_lock(self.mutex.get()) == 0);
                *self.counter.get() += 1;
                if i == 0 {
                    let mut bytes = [0u8; 4];
                    check!(read(self.fd, bytes.as_mut_ptr().cast(), bytes.len()) == 4);
                    delay(1_000_000);
                }
                check!(pthread_mutex_unlock(self.mutex.get()) == 0);
                if i % 25 == 0 {
                    check!(sched_yield() == 0);
                }
            }
        }
    }
}
struct Job<'a> {
    run: &'a Run,
    index: i32,
    tid: AtomicI32,
}
extern "C" fn worker(input: *mut c_void) -> *mut c_void {
    // SAFETY: each job and its plugin outlive the corresponding join.
    // Each thread has independent TLS, errno and signal mask storage.
    unsafe {
        let job = &*input.cast::<Job<'_>>();
        let run = job.run;
        let index = job.index;
        let tid = syscall(SYS_gettid) as pid_t;
        job.tid.store(tid, SeqCst);
        check!(getpid() == run.main_pid && tid != run.main_pid && gettid() == tid);
        check!(worker_tls().read_volatile() == 19 && (run.compute)(6) == 42);
        worker_tls().write_volatile(100 + index);
        *__errno() = 70 + index;
        for _ in 0..3 {
            asm!("wfi", options(nostack));
        }
        check!(
            worker_tls().read_volatile() == 100 + index
                && *__errno() == 70 + index
                && (run.compute)(6) == 43
        );
        set_key(24);
        check!(pthread_setname_np(pthread_self(), c"bndroid-worker".as_ptr()) == 0);
        let mut name = [0 as c_char; 16];
        check!(
            prctl(PR_GET_NAME, name.as_mut_ptr(), 0u64, 0u64, 0u64) == 0
                && strcmp(name.as_ptr(), c"bndroid-worker".as_ptr()) == 0
        );
        check_blocked();
        let mask = user_signal();
        check!(pthread_sigmask(SIG_UNBLOCK, &mask, null_mut()) == 0);
        run.barrier();
        run.contend();
        check!(worker_tls().read_volatile() == 100 + index);
        (index + 30) as usize as *mut c_void
    }
}
fn user_signal() -> sigset_t {
    // SAFETY: construct a complete signal set before returning it.
    unsafe {
        let mut mask = MaybeUninit::<sigset_t>::uninit();
        check!(sigemptyset(mask.as_mut_ptr()) == 0 && sigaddset(mask.as_mut_ptr(), SIGUSR1) == 0);
        mask.assume_init()
    }
}
fn check_blocked() {
    // SAFETY: querying the current mask fills the out parameter.
    unsafe {
        let mut mask = MaybeUninit::<sigset_t>::uninit();
        check!(
            pthread_sigmask(SIG_SETMASK, null(), mask.as_mut_ptr()) == 0
                && sigismember(mask.as_ptr(), SIGUSR1) == 1
        );
    }
}

extern "C" fn detached(_: *mut c_void) -> *mut c_void {
    // SAFETY: only thread-local storage and atomics are accessed here.
    unsafe {
        check!(worker_tls().read_volatile() == 19);
        worker_tls().write_volatile(88);
        set_key(32);
        asm!("wfi", options(nostack));
        check!(worker_tls().read_volatile() == 88);
        DETACHED.fetch_add(1, SeqCst);
        null_mut()
    }
}
fn recycle() {
    // SAFETY: pthread_create copies the live attributes. The workers use
    // no parent stack address, and key deletion waits for all destructors.
    unsafe {
        let mut attrs = MaybeUninit::<pthread_attr_t>::uninit();
        check!(pthread_attr_init(attrs.as_mut_ptr()) == 0);
        check!(pthread_attr_setdetachstate(attrs.as_mut_ptr(), PTHREAD_CREATE_DETACHED) == 0);
        for index in 1..=8 {
            let mut handle = 0;
            check!(pthread_create(&mut handle, attrs.as_ptr(), detached, null_mut()) == 0);
            let expected = WORKERS as i32 + index;
            for _ in 0..100 {
                if DETACHED.load(SeqCst) == index && DESTRUCTORS.load(SeqCst) == expected {
                    break;
                }
                delay(10_000_000);
            }
            check!(DETACHED.load(SeqCst) == index && DESTRUCTORS.load(SeqCst) == expected);
            delay(10_000_000);
        }
        check!(pthread_attr_destroy(attrs.as_mut_ptr()) == 0);
        check!(pthread_key_delete(KEY.load(SeqCst)) == 0);
    }
}

pub fn run() {
    lifecycle::run();
    // SAFETY: this single caller owns all pthread resources. Each input is
    // immutable except for atomic or mutex-protected fields. A failed check
    // terminates the process before any live thread could outlast its job.
    unsafe {
        let main_pid = getpid();
        check!(syscall(SYS_gettid) == i64::from(main_pid));
        let mut saved = MaybeUninit::<sigset_t>::uninit();
        check!(pthread_sigmask(SIG_BLOCK, &user_signal(), saved.as_mut_ptr()) == 0);
        let mut key = 0;
        check!(pthread_key_create(&mut key, Some(destroy_value)) == 0);
        KEY.store(key, SeqCst);
        let fd = open(files::DATA, O_RDONLY);
        check!(fd >= 3);
        let plugin = Plugin::load();
        let run = Run {
            main_pid,
            fd,
            compute: plugin.compute,
            mutex: UnsafeCell::new(PTHREAD_MUTEX_INITIALIZER),
            barrier: UnsafeCell::new(MaybeUninit::uninit()),
            counter: UnsafeCell::new(0),
        };
        check!(pthread_barrier_init(run.barrier.get().cast(), null(), WORKERS as u32 + 1) == 0);
        let jobs: [Job<'_>; WORKERS] = core::array::from_fn(|i| Job {
            run: &run,
            index: i as i32,
            tid: AtomicI32::new(0),
        });
        let mut handles = [0; WORKERS];
        for (handle, job) in handles.iter_mut().zip(&jobs) {
            let error = pthread_create(
                handle,
                null(),
                worker,
                core::ptr::from_ref(job).cast_mut().cast(),
            );
            if error != 0 {
                dprintf(2, c"THREAD_CREATE_ERROR error=%d\n".as_ptr(), error);
            }
            check!(error == 0);
        }
        run.barrier();
        for ((index, job), handle) in jobs.iter().enumerate().zip(handles) {
            let mut returned = null_mut();
            check!(pthread_join(handle, &mut returned) == 0 && returned as usize == index + 30);
            for previous in jobs.iter().take(index) {
                check!(previous.tid.load(SeqCst) != job.tid.load(SeqCst));
            }
        }
        check!(
            *run.counter.get() == WORKERS as i32 * 300
                && DESTRUCTORS.load(SeqCst) == WORKERS as i32
                && worker_tls().read_volatile() == 19
        );
        check!(lseek(fd, 0, SEEK_CUR) == WORKERS as i64 * 4 && close(fd) == 0);
        check_blocked();
        check!(pthread_sigmask(SIG_SETMASK, saved.as_ptr(), null_mut()) == 0);
        check!(pthread_barrier_destroy(run.barrier.get().cast()) == 0);
        plugin.unload();
        recycle();
        waits::run(run.mutex.get());
        check!(pthread_mutex_destroy(run.mutex.get()) == 0);
        say(c"DYNAMIC_THREADS_OK threads=12 tls=1 mutex=1 barrier=1 join=1 detached=1 timed_wait=1 shared_files=1 destructors=1");
    }
}
