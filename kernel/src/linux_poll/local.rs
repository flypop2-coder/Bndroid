//! Pipes, AF_UNIX socket pairs and session-private TCP streams. Endpoints only store
//! numeric peer IDs. Last-close on a FileRef unlinks its endpoint without
//! creating a cycle or invalidating queued bytes on the opposite side.
use super::{ERR, HUP, Hub, IN, MAX_OBJECTS, OUT, Object};
use alloc::collections::VecDeque;
#[cfg(feature = "apk-tcp")]
pub mod bridge;
#[cfg(feature = "apk-runtime")]
pub mod inet;
#[cfg(feature = "apk-runtime")]
mod unix;
#[cfg(all(test, feature = "apk-runtime"))]
mod inet_tests;

pub const LOCAL_CAPACITY: usize = 16 * 1024;
const PIPE_BUF: usize = 4096;
const MAX_PACKETS: usize = 64;
pub mod messages;
pub const RDHUP: u32 = 0x2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum LocalKind {
    Pipe = 0,
    Stream = 1,
    Datagram = 2,
    SeqPacket = 5,
    #[cfg(feature = "apk-runtime")]
    Tcp = 6,
}

impl LocalKind {
    pub fn packet(self) -> bool {
        matches!(self, Self::Datagram | Self::SeqPacket)
    }
}

pub(super) struct Endpoint {
    peer: u64,
    kind: LocalKind,
    read_side: bool,
    shut_read: bool,
    shut_write: bool,
    bytes: VecDeque<u8>,
    sizes: VecDeque<u16>,
    pub(super) messages: messages::Queue,
    #[cfg(feature = "apk-runtime")]
    inet: Option<inet::State>,
    #[cfg(feature = "apk-runtime")]
    named: Option<unix::State>,
}

impl Endpoint {
    fn new(kind: LocalKind, first: bool) -> Result<Self, i64> {
        let mut bytes = VecDeque::new();
        if kind != LocalKind::Pipe || first {
            bytes.try_reserve_exact(LOCAL_CAPACITY).map_err(|_| 12)?;
        }
        let mut sizes = VecDeque::new();
        if kind.packet() {
            sizes.try_reserve_exact(MAX_PACKETS).map_err(|_| 12)?;
        }
        Ok(Self {
            peer: 0,
            kind,
            read_side: first,
            shut_read: false,
            shut_write: false,
            bytes,
            sizes,
            messages: messages::Queue::default(),
            #[cfg(feature = "apk-runtime")]
            inet: None,
            #[cfg(feature = "apk-runtime")]
            named: None,
        })
    }

    fn require_connected(&self) -> Result<(), i64> {
        #[cfg(feature = "apk-runtime")]
        if self.inet.as_ref().is_some_and(|s| !s.connected())
            || (self.named.is_some() && self.peer == 0)
        {
            return Err(107);
        }
        Ok(())
    }

    fn writable(&self) -> bool {
        self.kind != LocalKind::Pipe || !self.read_side
    }

    fn readable(&self) -> bool {
        self.kind != LocalKind::Pipe || self.read_side
    }

    fn room(&self) -> usize {
        LOCAL_CAPACITY - self.bytes.len()
    }

    fn first(&self) -> Option<usize> {
        if self.kind.packet() {
            self.sizes.front().map(|n| *n as usize)
        } else {
            (!self.bytes.is_empty()).then(|| self.messages.readable(self.bytes.len()))
        }
    }

    fn fits(&self, length: usize) -> bool {
        if self.kind.packet() {
            self.sizes.len() < MAX_PACKETS && length <= self.room()
        } else if self.kind == LocalKind::Pipe && length <= PIPE_BUF {
            self.room() >= length
        } else {
            self.room() != 0
        }
    }
}

impl Hub {
    pub fn local_pair(&mut self, kind: LocalKind) -> Result<[u64; 2], i64> {
        #[cfg(feature = "apk-runtime")]
        if kind == LocalKind::Tcp {
            return Err(95);
        }
        if self.entries.len() > MAX_OBJECTS - 2 {
            return Err(23);
        }
        let first = Endpoint::new(kind, true)?;
        let mut second = Endpoint::new(kind, false)?;
        self.entries.try_reserve(2).map_err(|_| 12)?;
        self.next.checked_add(2).ok_or(75)?;
        let index = self.entries.len();
        let a = self.create(Object::Local(first))?;
        second.peer = a;
        let b = self.create(Object::Local(second))?;
        let Object::Local(endpoint) = &mut self.entries[index].object else {
            unreachable!()
        };
        endpoint.peer = b;
        self.stats.local += 2;
        Ok([a, b])
    }

    fn local(&self, id: u64) -> Result<&Endpoint, i64> {
        match &self.entries[self.index(id)?].object {
            Object::Local(s) => Ok(s),
            _ => Err(22),
        }
    }

    fn local_mut(&mut self, id: u64) -> Result<&mut Endpoint, i64> {
        let index = self.index(id)?;
        match &mut self.entries[index].object {
            Object::Local(s) => Ok(s),
            _ => Err(22),
        }
    }

    pub(super) fn local_mask(&self, s: &Endpoint) -> u32 {
        #[cfg(feature = "apk-runtime")]
        if let Some(ref state) = s.named
            && s.peer == 0
        {
            return state.mask();
        }
        #[cfg(feature = "apk-runtime")]
        if let Some(ref socket) = s.inet
            && !socket.connected()
        {
            return socket.unconnected_mask();
        }
        #[cfg(feature = "apk-tcp")]
        if let Some(link) = s.link() {
            return self.bridge.mask(link, s);
        }
        let peer = self.local(s.peer).ok();
        let pipe = s.kind == LocalKind::Pipe;
        let eof = s.shut_read || peer.is_none_or(|p| p.shut_write);
        let broken = s.shut_write || peer.is_none_or(|p| p.shut_read);
        let mut mask = 0;
        if s.readable() {
            if s.first().is_some() || !pipe && eof {
                mask |= IN;
            }
            if eof {
                mask |= if pipe { HUP } else { RDHUP };
            }
        }
        if s.writable() {
            if broken || peer.is_some_and(|p| p.fits(1)) {
                mask |= OUT;
            }
            if broken && pipe {
                mask |= ERR;
            }
        }
        if !pipe && eof && broken {
            mask |= HUP;
        }
        mask
    }

    pub(super) fn local_closed(&mut self, endpoint: &Endpoint) {
        #[cfg(feature = "apk-runtime")]
        if let Some(ref state) = endpoint.named {
            // Unaccepted endpoints cannot receive descriptor rights. It is
            // safe to discard their plain bytes under this exclusive borrow.
            for &id in &state.pending {
                self.close(id);
            }
        }
        #[cfg(feature = "apk-runtime")]
        if let Some(ref state) = endpoint.inet {
            // Only listeners have pending children, with no nested listeners.
            for &id in &state.pending {
                self.close(id);
            }
        }
        if endpoint.peer != 0 {
            self.notify(endpoint.peer, IN | RDHUP | OUT | HUP | ERR);
        }
    }

    pub fn shutdown_local(&mut self, id: u64, how: u64) -> Result<u64, i64> {
        let s = self.local_mut(id)?;
        s.require_connected()?;
        if s.kind == LocalKind::Pipe {
            return Err(88);
        }
        if how > 2 {
            return Err(22);
        }
        if how != 1 {
            s.shut_read = true;
        }
        if how != 0 {
            s.shut_write = true;
        }
        let peer = s.peer;
        #[cfg(feature = "apk-tcp")]
        if let Some(link) = s.link() {
            self.bridge.shutdown(link, how);
        }
        self.notify(id, IN | RDHUP | OUT | HUP);
        self.notify(peer, IN | RDHUP | OUT | HUP);
        Ok(0)
    }

    pub fn local_available(&self, id: u64) -> Result<usize, i64> {
        let s = self.local(id)?;
        s.require_connected()?;
        if !s.readable() {
            return Ok(self.local(s.peer).map_or(0, |p| p.bytes.len()));
        }
        Ok(s.first().unwrap_or(0))
    }

    /// EOF is ready even with no bytes left.
    pub fn local_read_ready(&self, id: u64) -> Result<bool, i64> {
        let s = self.local(id)?;
        s.require_connected()?;
        if !s.readable() {
            return Err(9);
        }
        #[cfg(feature = "apk-tcp")]
        if let Some(link) = s.link() {
            return self.bridge.readable(link, s);
        }
        Ok(s.first().is_some()
            || s.shut_read
            || self.local(s.peer).ok().is_none_or(|p| p.shut_write))
    }

    /// Peek first. The syscall commits consumption after the checked user
    /// copy, without sleeping or switching contexts between these steps.
    pub fn peek_local(&self, id: u64, output: &mut [u8]) -> Result<Option<usize>, i64> {
        if !self.local_read_ready(id)? {
            return Ok(None);
        }
        let s = self.local(id)?;
        let size = s.first().unwrap_or(0);
        let count = size.min(output.len());
        let (a, b) = s.bytes.as_slices();
        let split = count.min(a.len());
        output[..split].copy_from_slice(&a[..split]);
        output[split..count].copy_from_slice(&b[..count - split]);
        Ok(Some(size))
    }

    /// Return removed references to the caller, who releases them outside
    /// the hub lock. FileRef::drop can close another poll object.
    pub fn consume_local(
        &mut self,
        id: u64,
        amount: usize,
    ) -> Result<alloc::vec::Vec<crate::linux_fd::FileRef>, i64> {
        let s = self.local_mut(id)?;
        if !s.readable() || amount > s.first().unwrap_or(0) {
            return Err(22);
        }
        if s.first().is_none() || amount == 0 && !s.kind.packet() {
            return Ok(alloc::vec::Vec::new());
        }
        let take = s.sizes.pop_front().map_or(amount, usize::from);
        let retired = s.messages.consume(if s.kind.packet() { 1 } else { take });
        s.bytes.drain(..take);
        let peer = s.peer;
        self.stats.reads += 1;
        self.stats.local_reads += 1;
        self.notify(peer, OUT);
        Ok(retired)
    }

    pub fn local_write_ready(&self, id: u64, length: usize) -> Result<bool, i64> {
        let s = self.local(id)?;
        s.require_connected()?;
        if !s.writable() {
            return Err(9);
        }
        if s.kind.packet() && length > LOCAL_CAPACITY {
            return Err(90);
        }
        #[cfg(feature = "apk-tcp")]
        if let Some(link) = s.link() {
            return self.bridge.writable(link);
        }
        let peer = self.local(s.peer).map_err(|_| 32)?;
        if peer.shut_read || s.shut_write {
            return Err(32);
        }
        Ok(peer.fits(length))
    }

    pub fn write_local(&mut self, id: u64, bytes: &[u8]) -> Result<Option<usize>, i64> {
        if !self.local_write_ready(id, bytes.len())? {
            return Ok(None);
        }
        #[cfg(feature = "apk-tcp")]
        if let Some(link) = self.local(id)?.link() {
            let count = self.bridge.write(link, bytes)?;
            self.stats.writes += 1;
            return Ok(Some(count));
        }
        let peer = self.local(id)?.peer;
        let dest = self.local_mut(peer)?;
        let count = bytes.len().min(dest.room());
        if dest.kind.packet() {
            dest.sizes.push_back(count as u16);
        }
        dest.bytes.extend(&bytes[..count]);
        self.stats.writes += 1;
        self.stats.local_writes += 1;
        self.notify(peer, IN);
        Ok(Some(count))
    }
}
