//! Transfer real memfd and eventfd objects between two Binder peers.
use super::{
    SERVER,
    events::{self, Events, Observer},
    objects,
};
use bndroid_abi_probes::{Fd, binder::*, memory::*, rejected, report};
use libc::{self as sys, MAP_PRIVATE, MAP_SHARED, PROT_READ};
const KEPT: &[u8; 15] = b"binder survives";
fn memory_file() -> Fd {
    file(c"binder-shared", sys::MFD_ALLOW_SEALING)
}
fn send_fds(fd: i32, op: u32, target: u32, code: u32, flags: u32, files: &[i32]) {
    assert!(files.len() <= 2);
    let mut flat = [Object::default(); 2];
    for (o, &n) in flat.iter_mut().zip(files) {
        *o = Object {
            kind: TYPE_FD,
            value: n as u64,
            cookie: 0xdead_beef,
            ..Default::default()
        };
    }
    objects::objects(fd, op, target, code, flags, &flat[..files.len()]);
}
fn incoming<const N: usize>(pool: &Pool, tx: Tx) -> [Fd; N] {
    std::array::from_fn(|i| {
        let obj = pool.object(tx, i, N);
        assert_eq!((obj.kind, obj.cookie), (TYPE_FD, 0xdead_beef));
        let fd = Fd::take(i32::try_from(obj.value).unwrap());
        assert_eq!(fd.flags(sys::F_GETFD), sys::FD_CLOEXEC);
        fd
    })
}
struct FullTable {
    occupied: Vec<Fd>,
    hole: i32,
}
impl FullTable {
    fn fill() -> Self {
        let mut occupied = Vec::with_capacity(600);
        loop {
            // SAFETY: The path is terminated and O_RDONLY needs no mode.
            let fd = unsafe { sys::open(c"/dev/null".as_ptr(), sys::O_RDONLY) };
            if fd < 0 {
                assert_eq!(bndroid_abi_probes::errno(), sys::EMFILE);
                break;
            }
            assert!(occupied.len() < 600);
            occupied.push(Fd::take(fd));
        }
        let hole = occupied.pop().unwrap().raw();
        Self { occupied, hole }
    }
    fn check(self) {
        let slot = Fd::open(c"/dev/null", sys::O_RDONLY);
        assert_eq!(slot.raw(), self.hole);
        // SAFETY: same read-only call as above.
        rejected!(
            unsafe { sys::open(c"/dev/null".as_ptr(), sys::O_RDONLY) },
            sys::EMFILE
        );
        drop(slot);
        drop(self.occupied);
    }
}
fn sealed(fd: &Fd) {
    // SAFETY: The pwrite buffer contains the requested byte.
    rejected!(
        unsafe { sys::pwrite(fd.raw(), b"x".as_ptr().cast(), 1, 0) },
        sys::EPERM
    );
}
fn seek(fd: &Fd, offset: i64, whence: i32) -> i64 {
    // SAFETY: no pointer arguments.
    unsafe { sys::lseek(fd.raw(), offset, whence) }
}
pub struct Survivor(Fd, Mapping);
impl Survivor {
    pub fn check(self) {
        assert_eq!(&read_at::<15>(&self.0, 0), KEPT);
        self.1.check(0, KEPT);
        drop((self.1, self.0));
    }
}

pub fn client(dev: &Fd, pool: &Pool, events: &mut Events) -> Survivor {
    let fd = dev.raw();
    events.observer = Some(Observer::new(dev));
    let original = memory_file();
    let trigger = Fd::event(0, sys::EFD_NONBLOCK);
    assert_eq!(original.flags(sys::F_GETFD), 0);
    resize(&original, 2 * PAGE);
    let shared = Mapping::new(&original, 2 * PAGE, RW, MAP_SHARED, 0);
    for (i, b) in 0x1122_3344_5566_7788_u64
        .to_ne_bytes()
        .into_iter()
        .enumerate()
    {
        shared.put(i, b);
    }
    shared.put(PAGE, 0xaa);
    let copy = Mapping::new(&original, 2 * PAGE, RW, MAP_PRIVATE, 0);
    assert_eq!((copy.byte(0), copy.byte(PAGE)), (0x88, 0xaa));
    copy.put(0, 0x77);
    copy.put(PAGE, 0xcc);
    assert_eq!((shared.byte(0), shared.byte(PAGE)), (0x88, 0xaa));
    assert_eq!(seek(&original, 7, sys::SEEK_SET), 7);
    let numbers = [original.raw(), trigger.raw()];
    send_fds(fd, TRANSACTION, 0, 70, ACCEPT_FDS, &numbers);
    drop((original, trigger));
    let reused = numbers.map(|n| {
        let replacement = Fd::open(c"/dev/null", sys::O_RDONLY);
        assert_eq!(replacement.raw(), n);
        replacement
    });
    events.observer.as_ref().unwrap().other_thread();
    let answer = events.answer(fd);
    let [memory, signal] = incoming(pool, answer);
    release(fd, answer);
    assert_ne!(memory.raw(), numbers[0]);
    assert_eq!(shared.byte(0), 0x99);
    assert_eq!(seek(&memory, 0, sys::SEEK_CUR), 8);
    assert_ne!(signal.flags(sys::F_GETFL) & sys::O_NONBLOCK, 0);
    assert_eq!(signal.read(), 9);
    assert_eq!(status(&memory).st_size, PAGE as i64);
    super::past_end(shared.at(PAGE), 1);
    assert_eq!(copy.byte(0), 0x77);
    super::past_end(copy.at(PAGE), 2);
    write_at(&memory, b"Z", 8207);
    assert_eq!((shared.byte(PAGE), copy.byte(PAGE)), (0, 0));
    shared.put(4099, 0x5a);
    assert_eq!(copy.byte(4099), 0x5a);
    copy.put(4099, 0xcc);
    assert_eq!(shared.byte(4099), 0x5a);
    drop((shared, reused));
    send_fds(fd, TRANSACTION, 0, 71, 0, &[]);
    let tx = events.answer(fd);
    let rejecting = objects::retain(fd, pool.object(tx, 0, 1), true);
    release(fd, tx);
    sealed(&memory);
    assert_eq!((copy.byte(0), copy.byte(4099)), (0x77, 0xcc));
    copy.discard(0, 2 * PAGE);
    assert_eq!((copy.byte(0), copy.byte(4099)), (0x99, 0x5a));
    drop(copy);
    rejected_map(memory.raw(), RW, MAP_SHARED, sys::EPERM);
    let files = [memory.raw(), signal.raw()];
    send_fds(fd, TRANSACTION, rejecting, 71, 0, &files[..1]);
    events.expect(fd, BR_FAILED_REPLY);
    send_fds(fd, TRANSACTION, 0, 71, 0, &[9999]);
    events.expect(fd, BR_FAILED_REPLY);
    objects::relinquish(fd, rejecting);
    send_fds(fd, TRANSACTION, 0, 72, 0, &[]);
    events.expect(fd, BR_FAILED_REPLY);
    send_fds(fd, TRANSACTION, 0, 73, ACCEPT_FDS, &[]);
    let full = FullTable::fill();
    events.expect(fd, BR_FAILED_REPLY);
    full.check();
    for code in [74, 76] {
        send_fds(fd, TRANSACTION, 0, code, 0, &[]);
        events.empty_answer(fd);
        send_fds(fd, TRANSACTION, 0, code + 1, 0, &files);
        events.expect(fd, BR_FAILED_REPLY);
    }
    send_fds(fd, TRANSACTION, 0, 78, ACCEPT_FDS, &[]);
    let answer = events.answer(fd);
    let [survivor] = incoming(pool, answer);
    release(fd, answer);
    let pages = Mapping::new(&survivor, PAGE, PROT_READ, MAP_SHARED, 0);
    Survivor(survivor, pages)
}

pub fn server(dev: &Fd, pool: &Pool, events: &mut Events, request: Tx) {
    let fd = dev.raw();
    let [memory, trigger] = incoming(pool, request);
    release(fd, request);
    events.observer = Some(Observer::new(dev));
    let files = [memory.raw(), trigger.raw()];
    assert_eq!(seek(&memory, 0, sys::SEEK_CUR), 7);
    let mut byte = 0u8;
    // SAFETY: the one-byte destination is initialized.
    assert_eq!(
        unsafe { sys::read(memory.raw(), (&raw mut byte).cast(), 1) },
        1
    );
    assert_eq!(byte, 0x11);
    let shared = Mapping::new(&memory, 2 * PAGE, RW, MAP_SHARED, 0);
    assert_eq!((shared.byte(0), shared.byte(PAGE)), (0x88, 0xaa));
    let local = Mapping::new(&memory, PAGE, RW, MAP_PRIVATE, 0);
    assert_eq!(local.byte(0), 0x88);
    shared.put(0, 0x99);
    assert_eq!(local.byte(0), 0x99);
    local.put(0, 0x22);
    assert_eq!(shared.byte(0), 0x99);
    drop(shared);
    // SAFETY: F_ADD_SEALS has one integer argument, no pointer.
    rejected!(
        unsafe { sys::fcntl(memory.raw(), sys::F_ADD_SEALS, sys::F_SEAL_WRITE) },
        sys::EBUSY
    );
    resize(&memory, PAGE);
    let reader = Mapping::new(&memory, 3 * PAGE, PROT_READ, MAP_SHARED, 0);
    trigger.write(9);
    send_fds(fd, REPLY, 0, 70, 0, &files);
    let next = events.request(fd, 71);
    assert_eq!((reader.byte(4099), reader.byte(8207)), (0x5a, b'Z'));
    drop(reader);
    // SAFETY: the remaining peer aliases are all private.
    assert_eq!(
        unsafe {
            sys::fcntl(
                memory.raw(),
                sys::F_ADD_SEALS,
                sys::F_SEAL_WRITE | sys::F_SEAL_SEAL,
            )
        },
        0
    );
    assert_eq!(local.byte(0), 0x22);
    drop(local);
    release(fd, next);
    let mut reject = objects::local(SERVER + 0x200, true);
    reject.flags = 0;
    objects::objects(fd, REPLY, 0, 71, 0, &[reject]);
    for code in [72, 73] {
        release(fd, events.request(fd, code));
        send_fds(fd, REPLY, 0, code, 0, &files[..(code - 71) as usize]);
    }
    release(fd, events.request(fd, 74));
    let full = FullTable::fill();
    events::flags(fd, 0);
    send_fds(fd, REPLY, 0, 74, 0, &[]);
    release(fd, events.request(fd, 76));
    full.check();
    send_fds(fd, REPLY, 0, 76, 0, &[]);
    events::invalid_destination(fd);
    events::flags(fd, sys::O_NONBLOCK);
    release(fd, events.request(fd, 78));
    let survivor = memory_file();
    write_at(&survivor, KEPT, 0);
    send_fds(fd, REPLY, 0, 78, 0, &[survivor.raw()]);
    drop((survivor, memory, trigger));
    assert!(events.watched());
    report(
        "BINDER_FD_SERVER_OK accept=1 capture=1 full=1 copy_fault=1 cross_process_maps=1 poll=1 cow=1",
    );
}
