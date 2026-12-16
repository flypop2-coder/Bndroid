//! AF_UNIX control data follows the first byte of a stream send, or its
//! packet position for datagrams (which may have zero bytes).
//! It is removed only after recvmsg has completed all user copies.  A plain
//! read crossing the same boundary discards the ancillary data.
use super::{Endpoint, Hub, LocalKind};
use crate::linux_fd::{FileRef, Target};
use alloc::{collections::VecDeque, vec::Vec};

pub const MAX_RIGHTS: usize = 64;
const MAX_RECORDS: usize = 128;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Credentials {
    pub pid: u32,
    pub uid: u32,
    pub gid: u32,
}

#[derive(Default)]
pub struct Control {
    pub sender: Option<Credentials>,
    pub files: Vec<FileRef>,
}

struct Record {
    offset: usize,
    length: usize,
    data: Control,
}

#[derive(Default)]
pub struct Queue {
    records: VecDeque<Record>,
    pub(super) pass: bool,
    pub(super) peer: Credentials,
    files: usize,
}

impl Queue {
    pub(super) fn readable(&self, length: usize) -> usize {
        match self.records.front() {
            Some(record) if record.offset == 0 => length.min(record.length),
            Some(record) => length.min(record.offset),
            None => length,
        }
    }
    pub(super) fn consume(&mut self, amount: usize) -> Vec<FileRef> {
        let mut retired = Vec::new();
        // peek_local never crosses a control boundary. Any partial read
        // takes the rights once, preserving credentials for later reads.
        if let Some(first) = self.records.front_mut()
            && first.offset == 0
        {
            self.files -= first.data.files.len();
            retired = core::mem::take(&mut first.data.files);
            if amount >= first.length || first.data.sender.is_none() {
                self.records.pop_front();
            } else {
                first.length -= amount;
            }
        }
        for record in &mut self.records {
            record.offset = record.offset.saturating_sub(amount);
        }
        retired
    }
    fn reserve(&mut self, count: usize) -> Result<(), i64> {
        if self.records.len() >= MAX_RECORDS || count > MAX_RIGHTS - self.files {
            return Err(105);
        }
        self.records.try_reserve(1).map_err(|_| 12)
    }
    fn push(&mut self, offset: usize, length: usize, data: Control) {
        self.files += data.files.len();
        self.records.push_back(Record {
            offset,
            length,
            data,
        });
    }
    fn peek(&self) -> Result<Control, i64> {
        let Some(record) = self.records.front().filter(|r| r.offset == 0) else {
            return Ok(Control::default());
        };
        let mut files = Vec::new();
        files
            .try_reserve_exact(record.data.files.len())
            .map_err(|_| 12)?;
        files.extend(record.data.files.iter().cloned());
        Ok(Control {
            sender: record.data.sender.filter(|_| self.pass),
            files,
        })
    }
}
impl Endpoint {
    fn unix(&self) -> Result<(), i64> {
        if matches!(
            self.kind,
            LocalKind::Stream | LocalKind::SeqPacket | LocalKind::Datagram
        ) {
            Ok(())
        } else {
            Err(88)
        }
    }
}
pub fn transferable(file: &FileRef) -> bool {
    #[cfg(feature = "apk-runtime")]
    if file.is_named_stream() {
        return false;
    }
    // Keep handles to private files, devices, Binder connections,
    // loopback and host transports outside a Unix message.
    match file.target() {
        Target::Null | Target::Memory { .. } => file.poll().is_none() && file.binder().is_none(),
        Target::Local {
            kind: LocalKind::Stream | LocalKind::Datagram | LocalKind::SeqPacket | LocalKind::Pipe,
            ..
        }
        | Target::EventFd
        | Target::TimerFd => file.poll().is_some(),
        _ => false,
    }
}
impl Hub {
    /// Each queued descriptor holds an open description. Bound the
    /// ownership graph so shutdown is acyclic, with bounded stack depth.
    fn ownership_depth(
        &self,
        id: u64,
        depths: &mut [u8; crate::linux_poll::MAX_OBJECTS],
        level: u8,
    ) -> Result<u8, i64> {
        if level > 4 {
            return Err(40);
        }
        let index = self.index(id)?;
        if depths[index] == u8::MAX {
            return Err(40);
        }
        if depths[index] != 0 {
            return Ok(depths[index] - 1);
        }
        depths[index] = u8::MAX;
        let mut depth = 0;
        if let Ok(e) = self.local(id) {
            for child in e
                .messages
                .records
                .iter()
                .flat_map(|r| &r.data.files)
                .filter_map(|f| f.poll())
            {
                depth = depth.max(1 + self.ownership_depth(child.id, depths, level + 1)?);
                if depth > 4 {
                    return Err(40);
                }
            }
        }
        depths[index] = depth + 1;
        Ok(depth)
    }
    fn validate_edges(&self) -> Result<(), i64> {
        let mut depths = [0; crate::linux_poll::MAX_OBJECTS];
        for e in &self.entries {
            self.ownership_depth(e.id, &mut depths, 0)?;
        }
        Ok(())
    }
    pub fn set_pair_credentials(&mut self, ids: [u64; 2], c: Credentials) -> Result<(), i64> {
        for id in ids {
            let e = self.local_mut(id)?;
            e.unix()?;
            e.messages.peer = c;
        }
        Ok(())
    }
    pub fn peer_credentials(&self, id: u64) -> Result<Credentials, i64> {
        let e = self.local(id)?;
        e.unix()?;
        Ok(e.messages.peer)
    }
    pub fn pass_credentials(&mut self, id: u64, change: Option<bool>) -> Result<bool, i64> {
        let e = self.local_mut(id)?;
        e.unix()?;
        if let Some(value) = change {
            e.messages.pass = value;
        }
        Ok(e.messages.pass)
    }
    pub fn peek_message(&self, id: u64) -> Result<Control, i64> {
        let e = self.local(id)?;
        e.unix()?;
        e.messages.peek()
    }
    pub fn write_message(
        &mut self,
        id: u64,
        bytes: &[u8],
        sender: Credentials,
        files: &mut Vec<FileRef>,
    ) -> Result<Option<usize>, i64> {
        let e = self.local(id)?;
        e.unix()?;
        if files.len() > MAX_RIGHTS || files.iter().any(|f| !transferable(f)) {
            return Err(95);
        }
        if !self.local_write_ready(id, bytes.len())? {
            return Ok(None);
        }
        let peer = e.peer;
        let dest = self.local_mut(peer)?;
        // Pending, unaccepted streams are owned by a listener queue.
        // Do not retain any FileRef until accept has transferred ownership.
        #[cfg(feature = "apk-runtime")]
        if !files.is_empty() && dest.named.as_ref().is_some_and(|s| s.queued) {
            return Err(95);
        }
        let pass = dest.messages.pass;
        let packet = dest.kind.packet();
        let offset = if packet {
            dest.sizes.len()
        } else {
            dest.bytes.len()
        };
        if !pass && files.is_empty() {
            return self.write_local(id, bytes);
        }
        if dest.kind == LocalKind::Stream && bytes.is_empty() {
            return Ok(Some(0));
        }
        dest.messages.reserve(files.len())?;
        let edges = files.iter().any(|f| f.poll().is_some());
        let length = bytes.len().min(dest.room());
        dest.messages.push(
            offset,
            if packet { 1 } else { length },
            Control {
                sender: pass.then_some(sender),
                files: core::mem::take(files),
            },
        );
        if edges && self.validate_edges().is_err() {
            let queue = &mut self.local_mut(peer)?.messages;
            let rejected = queue.records.pop_back().unwrap();
            queue.files -= rejected.data.files.len();
            *files = rejected.data.files;
            return Err(40);
        }
        // No operation can change capacity before this write while the
        // same hub is exclusively borrowed.
        let sent = self.write_local(id, bytes)?;
        debug_assert_eq!(sent, Some(length));
        Ok(sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    #[test]
    fn zero_length_packets_do_not_steal_the_next_packets_rights() {
        let mut h = Hub::new();
        let [a, b] = h.local_pair(LocalKind::SeqPacket).unwrap();
        h.write_local(a, b"").unwrap();
        let mut rights = vec![FileRef::try_memory(b"plane", 0).unwrap()];
        h.write_message(a, b"", Credentials::default(), &mut rights)
            .unwrap();
        assert!(h.peek_message(b).unwrap().files.is_empty());
        assert!(h.consume_local(b, 0).unwrap().is_empty());
        assert_eq!(h.peek_message(b).unwrap().files.len(), 1);
        assert_eq!(h.consume_local(b, 0).unwrap().len(), 1);
        assert_eq!(h.local_read_ready(b), Ok(false));
    }
    #[test]
    fn socket_reference_cycles_are_rejected_before_data_is_queued() {
        use crate::linux_poll::with;
        let [a, b] = FileRef::try_local_pair(LocalKind::Stream, 0).unwrap();
        let send = |from: &FileRef, handle: &FileRef| {
            let id = from.poll().unwrap().id;
            let mut files = vec![handle.clone()];
            let sent = with(|h| h.write_message(id, b"x", Credentials::default(), &mut files));
            (sent, files.len())
        };
        // Destination b would directly own itself.
        assert_eq!(send(&a, &b), (Err(40), 1));
        let [c, d] = FileRef::try_local_pair(LocalKind::Stream, 0).unwrap();
        assert_eq!(send(&a, &d), (Ok(Some(1)), 0));
        // b now owns d. A message to d may not also own b.
        assert_eq!(send(&c, &b), (Err(40), 1));
        assert_eq!(
            with(|h| h.local_read_ready(d.poll().unwrap().id)),
            Ok(false)
        );
        let id = b.poll().unwrap().id;
        let retired = with(|h| h.consume_local(id, 1)).unwrap();
        assert_eq!(retired.len(), 1);
        assert!(retired[0].same_description(&d));
        assert_eq!(send(&c, &b), (Ok(Some(1)), 0));
    }
    #[test]
    fn control_belongs_to_its_byte_and_rights_are_delivered_once() {
        let mut h = Hub::new();
        let [a, b] = h.local_pair(LocalKind::Stream).unwrap();
        let sender = Credentials {
            pid: 5,
            uid: 12345,
            gid: 12345,
        };
        h.set_pair_credentials([a, b], sender).unwrap();
        assert_eq!(h.peer_credentials(a).unwrap(), sender);
        h.write_local(a, b"pre").unwrap();
        h.pass_credentials(b, Some(true)).unwrap();
        let file = FileRef::try_memory(b"frame", 0).unwrap();
        let mut rights = vec![file.clone()];
        h.write_message(a, b"body", sender, &mut rights).unwrap();
        assert!(rights.is_empty());
        let mut buf = [0; 8];
        assert!(h.peek_message(b).unwrap().files.is_empty());
        assert_eq!(h.peek_local(b, &mut buf), Ok(Some(3)));
        h.consume_local(b, 3).unwrap();
        for _ in 0..2 {
            let c = h.peek_message(b).unwrap();
            assert_eq!(c.sender, Some(sender));
            assert!(c.files[0].same_description(&file));
        }
        h.consume_local(b, 1).unwrap();
        let rest = h.peek_message(b).unwrap();
        assert!(rest.files.is_empty());
        assert_eq!(rest.sender, Some(sender));
        h.consume_local(b, 3).unwrap();
        assert_eq!(h.peek_message(b).unwrap().sender, None);
    }
}
