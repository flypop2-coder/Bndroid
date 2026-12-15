//! Driver stream, nested epoll readiness, and reference receipts.
use super::{CLIENT, SERVER};
use bndroid_abi_probes::{Fd, binder::*, errno};
use libc::{self as sys, EPOLL_CLOEXEC, EPOLL_CTL_ADD, EPOLLET, EPOLLIN};
pub const INVALID: usize = 0x4008_0000;

pub fn flags(fd: i32, flags: i32) {
    // SAFETY: F_SETFL takes one scalar mask.
    assert_eq!(unsafe { sys::fcntl(fd, sys::F_SETFL, flags) }, 0);
}

pub struct Observer {
    inner: Fd,
    outer: Fd,
    watched: i32,
    wakes: u32,
}
impl Observer {
    pub fn new(fd: &Fd) -> Self {
        let (inner, outer) = (Fd::epoll(EPOLL_CLOEXEC), Fd::epoll(EPOLL_CLOEXEC));
        flags(fd.raw(), sys::O_NONBLOCK);
        inner.watch(EPOLL_CTL_ADD, fd, EPOLLIN | EPOLLET, 0xb1);
        outer.watch(EPOLL_CTL_ADD, &inner, EPOLLIN | EPOLLET, 0xb2);
        Self {
            inner,
            outer,
            watched: fd.raw(),
            wakes: 0,
        }
    }
    fn wait(&mut self, fd: i32) {
        assert_eq!(fd, self.watched);
        for (ep, ms, tag) in [(&self.outer, 5000, 0xb2), (&self.inner, 0, 0xb1)] {
            let event = ep.wait(ms).expect("missing binder wake");
            assert_ne!(event.events & EPOLLIN as u32, 0);
            assert_eq!(event.u64, tag);
        }
        self.wakes += 1;
    }
    pub fn other_thread(&self) {
        std::thread::scope(|scope| {
            scope
                .spawn(|| assert!(self.outer.wait(0).is_none()))
                .join()
                .unwrap();
        });
    }
}
#[derive(Default)]
pub struct Event {
    pub kind: u32,
    pub tx: Tx,
    pub cookie: u64,
}
#[derive(Default)]
pub struct Events {
    pub refs: [u32; 4],
    pub observer: Option<Observer>,
    pub flushed: bool,
}
impl Events {
    pub fn watched(&self) -> bool {
        self.observer.as_ref().is_some_and(|p| p.wakes > 0)
    }
    fn reference(&mut self, fd: i32, kind: u32, body: &[u8]) {
        let pointer = u64::from_ne_bytes(body[..8].try_into().unwrap());
        let cookie = u64::from_ne_bytes(body[8..].try_into().unwrap());
        assert!(
            [
                CLIENT,
                CLIENT + 0x100,
                SERVER,
                SERVER + 0x100,
                SERVER + 0x200
            ]
            .contains(&pointer)
        );
        assert_eq!(cookie, pointer + 0x55);
        let index = match kind {
            BR_INCREFS => {
                send(fd, INCREFS_DONE, body);
                0
            }
            BR_ACQUIRE => {
                send(fd, ACQUIRE_DONE, body);
                1
            }
            BR_RELEASE => 2,
            BR_DECREFS => 3,
            _ => unreachable!(),
        };
        self.refs[index] += 1;
    }
    pub fn next(&mut self, mut fd: i32, fallback: i32) -> Event {
        let mut bytes = [0u8; 256];
        loop {
            let stream = match receive(fd, &mut bytes) {
                Ok(s) => s,
                Err(sys::EAGAIN) if self.observer.is_some() => {
                    self.observer.as_mut().unwrap().wait(fd);
                    continue;
                }
                Err(err) => panic!("read on {fd} returned errno {err}"),
            };
            let mut result = Event::default();
            for (kind, body) in Messages(stream) {
                match kind {
                    BR_NOOP | BR_COMPLETE => continue,
                    BR_INCREFS | BR_ACQUIRE | BR_RELEASE | BR_DECREFS => {
                        self.reference(fd, kind, body);
                        continue;
                    }
                    BR_TRANSACTION | BR_REPLY => result.tx = decode(body),
                    BR_DEAD_BINDER | BR_CLEAR_DONE => {
                        result.cookie = u64::from_ne_bytes(body.try_into().unwrap())
                    }
                    BR_DEAD_REPLY | BR_FAILED_REPLY => {}
                    _ => panic!("unexpected Binder event {kind:x}"),
                }
                assert_eq!(result.kind, 0);
                result.kind = kind;
            }
            if result.kind != 0 {
                return result;
            }
            if stream.len() == 4 && fd != fallback {
                fd = fallback;
                self.flushed = true;
            }
        }
    }
    #[track_caller]
    pub fn expect(&mut self, fd: i32, kind: u32) -> Event {
        let event = self.next(fd, fd);
        assert_eq!(event.kind, kind);
        event
    }
    #[track_caller]
    pub fn request(&mut self, fd: i32, code: u32) -> Tx {
        let tx = self.expect(fd, BR_TRANSACTION).tx;
        assert_eq!(tx.code, code);
        tx
    }
    pub fn answer(&mut self, fd: i32) -> Tx {
        self.expect(fd, BR_REPLY).tx
    }
    pub fn empty_answer(&mut self, fd: i32) {
        release(fd, self.answer(fd));
    }
}

/// A failed receive copy must leave the next command undelivered.
pub fn invalid_destination(fd: i32) {
    let mut bytes = [0u8; 256];
    let completion = receive(fd, &mut bytes).unwrap();
    assert_eq!(completion.len(), 8);
    assert_eq!(
        u32::from_ne_bytes(completion[4..].try_into().unwrap()),
        BR_COMPLETE
    );
    let mut invalid = WriteRead {
        read_size: 256,
        incoming: INVALID,
        ..Default::default()
    };
    // SAFETY: ioctl receives a live header. The kernel must reject the
    // unmapped output address without writing a Rust object there.
    assert_eq!(unsafe { sys::ioctl(fd, WRITE_READ, &mut invalid) }, -1);
    assert_eq!(errno(), sys::EFAULT);
    assert_eq!(invalid.read, 0);
}
