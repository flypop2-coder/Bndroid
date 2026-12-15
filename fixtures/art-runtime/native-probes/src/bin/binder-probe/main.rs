//! Two concurrent Android Bionic processes exercise the real Binder device.
#![deny(unsafe_op_in_unsafe_fn)]
mod events;
mod files;
mod objects;
use bndroid_abi_probes::{
    Fd,
    binder::*,
    delay, errno,
    memory::{self, PAGE, RW, RX, UContext},
    rejected, report,
};
use events::{Events, INVALID};
use libc::{self as sys, c_void, ioctl};
use std::{
    os::unix::thread::JoinHandleExt,
    sync::atomic::{AtomicU32, AtomicUsize, Ordering::SeqCst},
    thread,
};
const CLIENT: u64 = 0x123400;
const SERVER: u64 = 0x567800;
const SEGV_ACCERR: i32 = 2;
const MAGIC: u64 = 0x1122_3344_5566_7788;
static FAULTS: AtomicU32 = AtomicU32::new(0);
static BUS: AtomicU32 = AtomicU32::new(0);
static SIGNALS: AtomicU32 = AtomicU32::new(0);
static ADDRESS: AtomicUsize = AtomicUsize::new(0);
static PHASE: AtomicU32 = AtomicU32::new(0);

extern "C" fn handler(signal: i32, info: *mut sys::siginfo_t, context: *mut c_void) {
    if signal == sys::SIGUSR1 {
        SIGNALS.fetch_add(1, SeqCst);
        return;
    }
    // SAFETY: Bionic's SA_SIGINFO action supplies an arm64 ucontext.
    // Resume only the one-instruction negative accesses below.
    unsafe {
        if info.is_null() || context.is_null() || (*info).si_addr() as usize != ADDRESS.load(SeqCst)
        {
            sys::_exit(92);
        }
        match (signal, (*info).si_code) {
            (sys::SIGBUS, sys::BUS_ADRERR) => {
                BUS.fetch_add(1, SeqCst);
            }
            (sys::SIGSEGV, SEGV_ACCERR) => {
                FAULTS.fetch_add(1, SeqCst);
            }
            _ => sys::_exit(92),
        }
        (*context.cast::<UContext>()).machine.pc += 4;
    }
}
fn past_end(address: *mut u8, expected: u32) {
    ADDRESS.store(address as usize, SeqCst);
    // SAFETY: The kernel should signal SIGBUS for the truncated page.
    // The handler validates the exact address before resuming.
    unsafe {
        core::arch::asm!("ldrb wzr, [{p}]",p=in(reg)address,options(nostack,preserves_flags));
    }
    assert_eq!(BUS.load(SeqCst), expected);
}

fn pid() -> u32 {
    // SAFETY: identity queries have no pointer inputs.
    unsafe { sys::getpid() as u32 }
}
fn uid() -> u32 {
    // SAFETY: as above.
    unsafe { sys::getuid() }
}
fn message(serial: u32, value: u64) -> [u8; 16] {
    let mut out = [0; 16];
    out[..4].copy_from_slice(&pid().to_ne_bytes());
    out[4..8].copy_from_slice(&serial.to_ne_bytes());
    out[8..].copy_from_slice(&value.to_ne_bytes());
    out
}
fn payload(buf: &[u8]) -> (u32, u32, u64) {
    assert_eq!(buf.len(), 16);
    (
        u32::from_ne_bytes(buf[0..4].try_into().unwrap()),
        u32::from_ne_bytes(buf[4..8].try_into().unwrap()),
        u64::from_ne_bytes(buf[8..].try_into().unwrap()),
    )
}
fn worker_exit(fd: i32) {
    // SAFETY: the thread-exit request takes no payload.
    assert_eq!(unsafe { ioctl(fd, THREAD_EXIT, 0usize) }, 0);
}
fn waiting() {
    while PHASE.load(SeqCst) == 0 {
        delay(1);
    }
    delay(50);
}
fn concurrent(first: Fd, control: &Fd, pool: &Pool) {
    let (request, fd) = (first.raw(), control.raw());
    events::flags(fd, sys::O_NONBLOCK);
    assert_eq!(receive(fd, &mut [0; 256]).unwrap_err(), sys::EAGAIN);
    events::flags(fd, 0);
    // The worker receives the caller's flush then continues on the
    // duplicate. The owner joins it before returning its pool buffer.
    let worker = thread::spawn(move || {
        transmit(request, TRANSACTION, 10, 0, &message(1, MAGIC));
        PHASE.store(1, SeqCst);
        let mut events = Events::default();
        let event = events.next(request, fd);
        assert!(events.flushed);
        assert_eq!(event.kind, BR_REPLY);
        assert_eq!((event.tx.pid, event.tx.uid), (0, uid()));
        worker_exit(fd);
        event.tx
    });
    waiting();
    drop(first);
    let reused = Fd::open(c"/dev/null", sys::O_RDONLY);
    assert_eq!(reused.raw(), request);
    let tx = worker.join().unwrap();
    assert_eq!(payload(&pool.data(tx)), (pid(), 1, !MAGIC));
    release(fd, tx);
    drop(reused);
    PHASE.store(0, SeqCst);
    let worker = thread::spawn(move || {
        let mut bytes = [0; 256];
        PHASE.store(1, SeqCst);
        assert_eq!(receive(fd, &mut bytes).unwrap_err(), sys::EINTR);
        worker_exit(fd);
    });
    waiting();
    // SAFETY: the joinable worker is still live.
    assert_eq!(
        unsafe { sys::pthread_kill(worker.as_pthread_t() as sys::pthread_t, sys::SIGUSR1) },
        0
    );
    worker.join().unwrap();
    assert_eq!(SIGNALS.load(SeqCst), 1);
}
fn client(first: Fd, pool: Pool) {
    let control = first.duplicate();
    let fd = control.raw();
    objects::watch_root(first.raw());
    concurrent(first, &control, &pool);
    let mut events = Events::default();
    for i in 1..=3 {
        transmit(
            fd,
            TRANSACTION,
            20,
            ONE_WAY,
            &message(i, 0xabc0_0000 + u64::from(i)),
        );
    }
    transaction(
        fd,
        TRANSACTION,
        Tx {
            code: 30,
            pid: 0x7788,
            buffer: INVALID,
            size: 16,
            ..Default::default()
        },
    );
    events.expect(fd, BR_FAILED_REPLY);
    transaction(
        fd,
        TRANSACTION,
        Tx {
            offset_bytes: 8,
            ..Default::default()
        },
    );
    events.expect(fd, BR_FAILED_REPLY);
    let large: [u8; 8201] = std::array::from_fn(|i| i as u8 ^ 0x5a);
    transmit(fd, TRANSACTION, 40, 0, &large);
    let reply = events.answer(fd);
    assert_eq!(pool.data(reply), large.map(|v| !v));
    release(fd, reply);
    transmit(fd, TRANSACTION, 50, 0, &message(50, 0x1234));
    events.expect(fd, BR_FAILED_REPLY);
    let finish = message(99, 0x5555);
    transmit(fd, TRANSACTION, 99, 0, &finish);
    events.empty_answer(fd);
    let handles = objects::client(fd, &pool, &mut events);
    let live = files::client(&control, &pool, &mut events);
    transmit(fd, TRANSACTION, 100, 0, &finish);
    events.expect(fd, BR_DEAD_REPLY);
    objects::deaths(fd, handles, &mut events);
    transmit(fd, TRANSACTION, 101, 0, &finish);
    events.expect(fd, BR_DEAD_REPLY);
    objects::relinquish(fd, 0);
    live.check();
    assert_eq!(BUS.load(SeqCst), 2);
    assert!(events.watched());
    drop((pool, control, events));
    report(
        "BINDER_FD_CLIENT_OK shared=1 offset=1 cloexec=1 truncate=1 regrow=1 seals=1 full=1 peer_exit=1 poll=1 cow=1",
    );
    report(
        "BINDER_CLIENT_OK identity=1 reply=1 oneway=3 death=1 interrupted=1 fd_reuse=1 readonly=1",
    );
}

fn domains() {
    let hardware = Fd::open(c"/dev/hwbinder", sys::O_RDWR | sys::O_CLOEXEC);
    let vendor = Fd::open(c"/dev/vndbinder", sys::O_RDWR | sys::O_CLOEXEC);
    // SAFETY: legacy context registrations take no pointer.
    unsafe {
        assert_eq!(ioctl(hardware.raw(), SET_CONTEXT, 0usize), 0);
        assert_eq!(ioctl(vendor.raw(), SET_CONTEXT, 0usize), 0);
        let collision = Fd::open(c"/dev/hwbinder", sys::O_RDWR | sys::O_CLOEXEC);
        rejected!(ioctl(collision.raw(), SET_CONTEXT, 0usize), sys::EBUSY);
    }
}
fn server(dev: Fd, pool: Pool) {
    domains();
    let fd = dev.raw();
    send(fd, ENTER, &[]);
    let mut events = Events::default();
    let (mut oneway, mut sender) = (0, 0);
    loop {
        let tx = events.expect(fd, BR_TRANSACTION).tx;
        assert_eq!(tx.uid, uid());
        match tx.code {
            60 => {
                objects::server(fd, &pool, &mut events, tx);
                continue;
            }
            70 => {
                files::server(&dev, &pool, &mut events, tx);
                continue;
            }
            40 => {
                assert_eq!((oneway, tx.pid, tx.size), (3, sender as i32, 8201));
                let mut response = pool.data(tx);
                for (i, byte) in response.iter_mut().enumerate() {
                    assert_eq!(*byte, i as u8 ^ 0x5a);
                    *byte = !*byte;
                }
                release(fd, tx);
                transmit(fd, REPLY, 40, 0, &response);
                events::invalid_destination(fd);
                continue;
            }
            _ => {}
        }
        let mut data = pool.data(tx);
        let (source, serial, value) = payload(&data);
        assert_ne!(source, pid());
        if tx.code == 20 {
            oneway += 1;
            assert_eq!(
                (tx.pid, serial, value),
                (0, oneway, 0xabc0_0000 + u64::from(oneway))
            );
            release(fd, tx);
            continue;
        }
        assert_eq!(tx.pid, source as i32);
        if tx.code == 10 {
            sender = source;
            delay(300);
            assert_eq!((serial, value), (1, MAGIC));
        } else {
            assert!(matches!(tx.code, 99 | 100));
            assert_eq!((oneway, source), (3, sender));
        }
        release(fd, tx);
        if tx.code == 100 {
            break;
        }
        data[8..].copy_from_slice(&(!value).to_ne_bytes());
        transmit(fd, REPLY, tx.code, 0, &data);
    }
    // Close before unmapping so the waiting client observes peer death.
    drop((dev, pool, events));
    report("BINDER_SERVER_OK identity=1 reply=1 oneway=3 receive_pool=1 readonly=1 domains=3");
}

fn main() {
    let device = Fd::open(c"/dev/binder", sys::O_RDWR | sys::O_CLOEXEC);
    let fd = device.raw();
    let version_request = driver(9, 4, true);
    let mut version = 0i32;
    let max = 0u32;
    // SAFETY: Each ioctl argument has the specified width. For the
    // EFAULT case only the guest kernel sees the unmapped address.
    unsafe {
        assert_eq!(ioctl(fd, version_request, &mut version), 0);
        assert_eq!(version, 8);
        rejected!(ioctl(fd, version_request, INVALID), sys::EFAULT);
        rejected!(ioctl(fd, 0, 0usize), sys::EINVAL);
        assert_eq!(memory::status(&device).st_mode & sys::S_IFMT, sys::S_IFCHR);
        rejected!(sys::ftruncate(fd, PAGE as i64), sys::EINVAL);
        rejected!(ioctl(fd, driver(16, 4, false), &version), sys::EINVAL);
        assert_eq!(ioctl(fd, driver(5, 4, false), &max), 0);
    }
    let pool = Pool::new(&device, 128 * 1024, sys::MAP_NORESERVE);
    memory::rejected_map(fd, sys::PROT_READ, sys::MAP_PRIVATE, sys::EBUSY);
    let at = pool.address();
    memory::install(&[sys::SIGSEGV, sys::SIGUSR1, sys::SIGBUS], handler);
    ADDRESS.store(at, SeqCst);
    // SAFETY: the first page belongs to the receive pool. The explicit
    // store is followed by a checked SIGSEGV resume in the test process.
    unsafe {
        for mode in [RW, RX] {
            rejected!(sys::mprotect(at as *mut c_void, PAGE, mode), sys::EACCES);
        }
        core::arch::asm!("strb {v:w}, [{ptr}]",ptr=in(reg)at,v=in(reg)255_u32,options(nostack,preserves_flags));
    }
    assert_eq!(FAULTS.load(SeqCst), 1);
    assert_eq!(pool.copy(at, 1), [0]);
    let mut invalid = WriteRead {
        write_size: 4,
        written: 5,
        ..Default::default()
    };
    let context = Object {
        flags: ACCEPTS_FDS,
        ..Default::default()
    };
    // SAFETY: both C records are live and initialized for their ioctl.
    rejected!(unsafe { ioctl(fd, WRITE_READ, &mut invalid) }, sys::EINVAL);
    // SAFETY: the driver copies the flat context object during this call.
    let manager = unsafe { ioctl(fd, SET_CONTEXT_EXT, &context) };
    if manager == 0 {
        server(device, pool);
    } else {
        assert_eq!(errno(), sys::EBUSY);
        client(device, pool);
    }
}
