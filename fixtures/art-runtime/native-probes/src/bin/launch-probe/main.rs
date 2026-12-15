//! The same executable runs as system, app or a client of ServiceManager.
//! No application process receives management privileges from this code.
mod policy;
mod timers;
use bndroid_abi_probes::{Fd, binder::*, delay, rejected, report};
use libc::{
    AT_EGID, AT_EUID, AT_GID, AT_UID, EPERM, O_CLOEXEC, O_RDWR, getauxval, getegid, geteuid,
    getgid, getgroups, getpid, getresgid, getresuid, getuid, ioctl,
};
use std::ptr;

fn identity(expected: u32) {
    // SAFETY: all three outputs are writable and distinct. A zero capacity
    // group query does not write through its null second argument.
    unsafe {
        assert_eq!([getuid(), geteuid(), getgid(), getegid()], [expected; 4]);
        for attr in [AT_UID, AT_EUID, AT_GID, AT_EGID] {
            assert_eq!(getauxval(attr), u64::from(expected));
        }
        let (mut real, mut effective, mut saved) = (0, 0, 0);
        assert_eq!(getresuid(&mut real, &mut effective, &mut saved), 0);
        assert_eq!([real, effective, saved], [expected; 3]);
        assert_eq!(getresgid(&mut real, &mut effective, &mut saved), 0);
        assert_eq!([real, effective, saved], [expected; 3]);
        assert_eq!(getgroups(0, ptr::null_mut()), 0);
    }
}
fn read(fd: i32, pool: &Pool) -> (u32, Tx) {
    let mut buffer = [0u8; 256];
    loop {
        for (kind, body) in Messages(receive(fd, &mut buffer).unwrap()) {
            match kind {
                BR_NOOP | BR_COMPLETE => continue,
                BR_SECURED => {
                    let ptr = usize::from_ne_bytes(body[64..].try_into().unwrap());
                    let expected = c"u:r:bndroid_profile_1:s0".to_bytes_with_nul();
                    assert_eq!(pool.copy(ptr, expected.len()), expected);
                    return (kind, decode(body));
                }
                BR_REPLY => return (kind, decode(body)),
                BR_FAILED_REPLY | BR_DEAD_REPLY => return (kind, Tx::default()),
                _ => panic!("unexpected launch result {kind:x}"),
            }
        }
    }
}
fn send_word(fd: i32, op: u32, value: u32) {
    transaction(
        fd,
        op,
        Tx {
            code: 1,
            pid: -1,
            size: 4,
            buffer: (&raw const value) as usize,
            ..Default::default()
        },
    );
}
fn binder(system: bool, uid: u32) {
    let dev = Fd::open(c"/dev/binder", O_RDWR | O_CLOEXEC);
    let fd = dev.raw();
    let pool = Pool::new(&dev, 65536, 0);
    send(fd, ENTER, &[]);
    if system {
        let node = Object {
            kind: TYPE_BINDER,
            flags: SECURITY_CONTEXT,
            ..Default::default()
        };
        // SAFETY: SET_CONTEXT_EXT copies one initialized flat object.
        assert_eq!(unsafe { ioctl(fd, SET_CONTEXT_EXT, &node) }, 0);
        let (kind, tx) = read(fd, &pool);
        assert_eq!((kind, tx.uid), (BR_SECURED, 10000));
        // SAFETY: getpid has no preconditions.
        assert_ne!(tx.pid, unsafe { getpid() });
        assert_eq!(pool.data(tx), 0x1234_u32.to_ne_bytes());
        release(fd, tx);
        send_word(fd, REPLY, 0x5678);
    } else {
        // SAFETY: SET_CONTEXT expects a null argument for the legacy request.
        rejected!(unsafe { ioctl(fd, SET_CONTEXT, 0usize) }, EPERM);
        let mut tries = 0;
        let tx = loop {
            send_word(fd, TRANSACTION, 0x1234);
            let (kind, tx) = read(fd, &pool);
            if kind == BR_REPLY {
                break tx;
            }
            tries += 1;
            assert!(tries < 1000);
            delay(1);
        };
        assert_eq!(tx.uid, 1000);
        assert_eq!(pool.data(tx), 0x5678_u32.to_ne_bytes());
        release(fd, tx);
    }
    drop((pool, dev));
    let role = if system { "system" } else { "app" };
    report(&format!(
        "LAUNCH_IDENTITY_OK role={role} uid={uid} gid={uid} auxv=1 signals=1 binder=1 authority=1"
    ));
}
fn main() {
    let mut args = std::env::args().skip(1);
    let role = args.next().unwrap();
    assert!(args.next().is_none());
    let system = role == "system";
    let uid = if system { 1000 } else { 10000 };
    identity(uid);
    if role == "lookup" {
        policy::lookup();
        return;
    }
    assert!(system || role == "app");
    timers::check();
    policy::exercise(system);
    binder(system, uid);
}
