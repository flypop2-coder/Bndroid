//! Strong/weak translation, per-node work queues, nested synchronous
//! callbacks and peer death. No dependency on a running ServiceManager.
use super::{CLIENT, SERVER, events::Events};
use bndroid_abi_probes::{binder::*, report};
const ROOT_COOKIE: u64 = 0x1234_5678_9abc_def0;
pub fn local(ptr: u64, strong: bool) -> Object {
    Object {
        kind: if strong {
            TYPE_BINDER
        } else {
            TYPE_WEAK_BINDER
        },
        flags: ACCEPTS_FDS,
        value: ptr,
        cookie: ptr + 0x55,
    }
}
fn remote(handle: u32, strong: bool) -> Object {
    Object {
        kind: if strong {
            TYPE_HANDLE
        } else {
            TYPE_WEAK_HANDLE
        },
        flags: ACCEPTS_FDS,
        value: u64::from(handle),
        cookie: 0,
    }
}
pub fn objects(fd: i32, op: u32, target: u32, code: u32, flags: u32, objects: &[Object]) {
    assert!(objects.len() <= 4);
    let offsets = [0usize, 24, 48, 72];
    // Only the low 32 bits of target.handle have meaning on send.
    transaction(
        fd,
        op,
        Tx {
            target: 0xaabb_ccdd_0000_0000 | u64::from(target),
            code,
            flags,
            size: size_of_val(objects),
            offset_bytes: objects.len() * 8,
            buffer: if objects.is_empty() {
                0
            } else {
                objects.as_ptr() as usize
            },
            offsets: offsets.as_ptr() as usize,
            ..Default::default()
        },
    );
}
pub fn retain(fd: i32, object: Object, strong: bool) -> u32 {
    assert_eq!(
        object.kind,
        if strong {
            TYPE_HANDLE
        } else {
            TYPE_WEAK_HANDLE
        }
    );
    let id = u32::try_from(object.value).unwrap();
    assert!(id > 0 && object.cookie == 0);
    send(fd, INCREFS, &id.to_ne_bytes());
    if strong {
        send(fd, ACQUIRE, &id.to_ne_bytes());
    }
    id
}
pub fn relinquish(fd: i32, handle: u32) {
    send(fd, RELEASE, &handle.to_ne_bytes());
    send(fd, DECREFS, &handle.to_ne_bytes());
}
fn death(fd: i32, op: u32, handle: u32, cookie: u64) {
    let mut record = [0_u8; 12];
    record[..4].copy_from_slice(&handle.to_ne_bytes());
    record[4..].copy_from_slice(&cookie.to_ne_bytes());
    send(fd, op, &record);
}
pub fn watch_root(fd: i32) {
    send(fd, INCREFS, &0u32.to_ne_bytes());
    send(fd, ACQUIRE, &0u32.to_ne_bytes());
    death(fd, REQUEST_DEATH, 0, ROOT_COOKIE);
}
fn validate_local(obj: Object, ptr: u64, strong: bool) {
    let expected = local(ptr, strong);
    assert_eq!(
        (obj.kind, obj.value, obj.cookie),
        (expected.kind, ptr, expected.cookie)
    );
}
pub fn client(fd: i32, pool: &Pool, events: &mut Events) -> [u32; 2] {
    objects(
        fd,
        TRANSACTION,
        0,
        60,
        0,
        &[local(CLIENT, true), local(CLIENT + 0x100, false)],
    );
    let tx = events.answer(fd);
    let handles = [0, 1].map(|i| retain(fd, pool.object(tx, i, 4), true));
    for i in 0..2 {
        validate_local(pool.object(tx, i + 2, 4), CLIENT + i as u64 * 0x100, i == 0);
    }
    release(fd, tx);
    let [first, second] = handles;
    // A partial export followed by a rejected object must roll back.
    let mut bad = [
        local(CLIENT + 0x200, true),
        Object {
            kind: TYPE_FD,
            value: fd as u64,
            ..Default::default()
        },
    ];
    objects(fd, TRANSACTION, first, 61, 0, &bad);
    events.expect(fd, BR_FAILED_REPLY);
    bad[1] = local(CLIENT + 0x300, true);
    let offsets = [0usize, 4];
    transaction(
        fd,
        TRANSACTION,
        Tx {
            target: u64::from(first),
            size: size_of_val(&bad),
            offset_bytes: size_of_val(&offsets),
            buffer: bad.as_ptr() as usize,
            offsets: offsets.as_ptr() as usize,
            ..Default::default()
        },
    );
    events.expect(fd, BR_FAILED_REPLY);
    objects(fd, TRANSACTION, 0x7fff_ffff, 61, 0, &[]);
    events.expect(fd, BR_FAILED_REPLY);
    for (i, &handle) in handles.iter().enumerate() {
        death(fd, REQUEST_DEATH, handle, 0xcafe_0000 + i as u64);
    }
    objects(fd, TRANSACTION, first, 61, 0, &[remote(first, true)]);
    events.empty_answer(fd);
    for id in [first, first, second] {
        objects(fd, TRANSACTION, id, 62, ONE_WAY, &[]);
    }
    objects(fd, TRANSACTION, second, 63, 0, &[]);
    let callback = events.request(fd, 64);
    assert_eq!((callback.target, callback.cookie), (CLIENT, CLIENT + 0x55));
    // SAFETY: identity lookups take no pointers.
    let (pid, uid) = unsafe { (libc::getpid(), libc::getuid()) };
    assert!(callback.pid > 0 && callback.pid != pid);
    assert_eq!(callback.uid, uid);
    release(fd, callback);
    objects(fd, TRANSACTION, first, 65, 0, &[]);
    events.empty_answer(fd);
    objects(fd, REPLY, 0, 64, 0, &[]);
    events.empty_answer(fd);
    handles
}
pub fn deaths(fd: i32, handles: [u32; 2], events: &mut Events) {
    let mut seen = 0;
    for _ in 0..3 {
        let cookie = events.expect(fd, BR_DEAD_BINDER).cookie;
        let (bit, handle) = match cookie {
            ROOT_COOKIE => (1, 0),
            0xcafe_0000 => (2, handles[0]),
            0xcafe_0001 => (4, handles[1]),
            _ => panic!("unknown peer death"),
        };
        assert_eq!(seen & bit, 0);
        seen |= bit;
        death(fd, CLEAR_DEATH, handle, cookie);
        send(fd, DEAD_DONE, &cookie.to_ne_bytes());
        assert_eq!(events.expect(fd, BR_CLEAR_DONE).cookie, cookie);
    }
    assert_eq!(seen, 7);
    assert_eq!(events.refs, [2, 1, 1, 2]);
    for handle in handles {
        objects(fd, TRANSACTION, handle, 61, 0, &[]);
        events.expect(fd, BR_DEAD_REPLY);
        relinquish(fd, handle);
    }
    report("BINDER_OBJECT_CLIENT_OK export=2 handles=2 roundtrip=1 malformed=3 deaths=2 refs=1");
}
pub fn server(fd: i32, pool: &Pool, events: &mut Events, request: Tx) {
    let strong = retain(fd, pool.object(request, 0, 2), true);
    let weak = retain(fd, pool.object(request, 1, 2), false);
    release(fd, request);
    objects(
        fd,
        REPLY,
        0,
        60,
        0,
        &[
            local(SERVER, true),
            local(SERVER + 0x100, true),
            remote(strong, true),
            remote(weak, false),
        ],
    );
    let tx = events.request(fd, 61);
    assert_eq!((tx.target, tx.cookie), (SERVER, SERVER + 0x55));
    validate_local(pool.object(tx, 0, 1), SERVER, true);
    release(fd, tx);
    objects(fd, REPLY, 0, 61, 0, &[]);
    // Hold the first node's buffer while the other target makes progress.
    let first = events.request(fd, 62);
    let second = events.request(fd, 62);
    assert_eq!((first.target, first.pid), (SERVER, 0));
    assert_eq!((second.target, second.pid), (SERVER + 0x100, 0));
    release(fd, first);
    release(fd, second);
    let third = events.request(fd, 62);
    assert_eq!((third.target, third.pid), (SERVER, 0));
    release(fd, third);
    let next = events.request(fd, 63);
    assert_eq!(next.target, SERVER + 0x100);
    release(fd, next);
    objects(fd, TRANSACTION, strong, 64, 0, &[]);
    let nested = events.request(fd, 65);
    assert_eq!(nested.target, SERVER);
    release(fd, nested);
    objects(fd, REPLY, 0, 65, 0, &[]);
    events.empty_answer(fd);
    objects(fd, REPLY, 0, 63, 0, &[]);
    relinquish(fd, strong);
    send(fd, DECREFS, &weak.to_ne_bytes());
    assert_eq!(events.refs[..2], [2, 2]);
    report("BINDER_OBJECT_SERVER_OK export=2 callback=1 nested=2 per_node_oneway=1 refs=1");
}
