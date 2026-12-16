//! pipe2 and socketpair use the same scheduler wait path as eventfd. User
//! data is never accessed by wakeup scans or while holding the poll lock.
use super::*;
mod message;
use message::Message;
use poll::{LOCAL_CAPACITY, LocalKind};

const MSG_PEEK: u64 = 2;
const MSG_CTRUNC: u64 = 8;
const MSG_TRUNC: u64 = 0x20;
const MSG_DONTWAIT: u64 = 0x40;
const MSG_NOSIGNAL: u64 = 0x4000;

pub(super) fn pair(r: &[u64; 31]) -> Result<u64, i64> {
    let (kind, flags, address) = if r[8] == 59 {
        (LocalKind::Pipe, r[1], r[0])
    } else {
        if r[0] != 1 {
            return Err(97);
        }
        if r[2] != 0 {
            return Err(93);
        }
        let kind = match r[1] & 0xf {
            1 => LocalKind::Stream,
            2 => LocalKind::Datagram,
            5 => LocalKind::SeqPacket,
            _ => return Err(94),
        };
        (kind, r[1] & !0xf, r[3])
    };
    let pair = FileRef::try_local_pair(kind, u32::try_from(flags).map_err(|_| 22)?)?;
    if kind != LocalKind::Pipe {
        let ids = [pair[0].poll().ok_or(9)?.id, pair[1].poll().ok_or(9)?.id];
        let c = message::credentials()?;
        poll::with(|hub| hub.set_pair_credentials(ids, c))?;
    }
    let descriptors =
        crate::process::with_linux_files(|t| t.insert_pair(pair, flags & 0x80000 != 0))?;
    let mut bytes = [0; 8];
    for (at, fd) in descriptors.into_iter().enumerate() {
        bytes[4 * at..4 * at + 4].copy_from_slice(&(fd as u32).to_le_bytes());
    }
    if let Err(error) = output(address, &bytes) {
        crate::process::with_linux_files(|t| {
            for fd in descriptors {
                let _ = t.close(fd);
            }
        });
        return Err(error);
    }
    Ok(0)
}

pub(super) fn available(f: FileRef, address: u64) -> Result<u64, i64> {
    let id = f.poll().ok_or(25)?.id;
    let count = poll::with(|hub| hub.local_available(id))?;
    output(address, &(count as i32).to_le_bytes())?;
    Ok(0)
}

pub(super) struct Transfer {
    send: bool,
    packet: bool,
    flags: u64,
    #[cfg(feature = "apk-runtime")]
    source: Option<(u64, u64)>,
    unix: bool,
    message: Option<Message>,
    files: Vec<FileRef>,
    segments: Vec<Segment>,
    bytes: Vec<u8>,
}

impl Transfer {
    fn new(r: &[u64; 31], f: &FileRef, kind: LocalKind) -> Result<Self, i64> {
        let send = matches!(r[8], 64 | 66 | 206 | 211);
        let unix = matches!(
            kind,
            LocalKind::Stream | LocalKind::Datagram | LocalKind::SeqPacket
        );
        let message = if matches!(r[8], 211 | 212) {
            if !unix {
                return Err(95);
            }
            Some(Message::read(r[1], send)?)
        } else {
            None
        };
        let files = if let Some(m) = &message
            && send
        {
            m.capture(message::credentials()?)?
        } else {
            Vec::new()
        };
        if send && !f.writable() || !send && !f.readable() {
            return Err(9);
        }
        let packet = kind.packet();
        let mut flags = 0;
        if matches!(r[8], 206 | 207) {
            if kind == LocalKind::Pipe {
                return Err(88);
            }
            if r[4] != 0 || r[5] != 0 {
                #[cfg(feature = "apk-runtime")]
                if kind != LocalKind::Tcp || (send && r[4] != 0) {
                    return Err(95);
                }
                #[cfg(not(feature = "apk-runtime"))]
                return Err(95);
            }
            flags = r[3];
            let allowed = MSG_DONTWAIT
                | if send {
                    MSG_NOSIGNAL
                } else {
                    MSG_PEEK | MSG_TRUNC
                };
            if flags & !allowed != 0 {
                return Err(95);
            }
        }
        if message.is_some() {
            flags = r[2];
            let allowed = MSG_DONTWAIT
                | if send {
                    MSG_NOSIGNAL | 0x80
                } else {
                    // libbase ReceiveFileDescriptorVector requests CTRUNC
                    // and NOSIGNAL on Linux. Only deliver() sets output
                    // truncation flags, based on bytes and rights delivered.
                    MSG_PEEK | MSG_TRUNC | MSG_CTRUNC | MSG_NOSIGNAL | 0x4000_0000
                };
            if flags & !allowed != 0 {
                return Err(95);
            }
        }
        let vector = matches!(r[8], 65 | 66 | 211 | 212);
        let count = message
            .as_ref()
            .map_or(if vector { r[2] } else { 1 }, |m| m.count);
        let iov = message.as_ref().map_or(r[1], |m| m.iov);
        if count > 1024 {
            return Err(22);
        }
        let mut total = 0_u64;
        let mut segments = Vec::new();
        segments.try_reserve_exact(count as usize).map_err(|_| 12)?;
        for i in 0..count {
            let (address, length) = if vector {
                let mut entry = [0; 16];
                runtime::copy_in(iov.checked_add(i * 16).ok_or(14)?, &mut entry)?;
                (
                    u64::from_le_bytes(entry[..8].try_into().unwrap()),
                    u64::from_le_bytes(entry[8..].try_into().unwrap()),
                )
            } else {
                (r[1], r[2])
            };
            let room = (LOCAL_CAPACITY as u64).saturating_sub(total);
            total = total
                .checked_add(length)
                .filter(|n| *n <= i64::MAX as u64)
                .ok_or(22)?;
            if length != 0 && room != 0 {
                segments.push(Segment {
                    address,
                    length: length.min(room) as usize,
                });
            }
        }
        if send && packet && total > LOCAL_CAPACITY as u64 {
            return Err(90);
        }
        let size = total.min(LOCAL_CAPACITY as u64) as usize;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).map_err(|_| 12)?;
        bytes.resize(size, 0);
        if send {
            let mut offset = 0;
            for s in &segments {
                runtime::copy_in(s.address, &mut bytes[offset..offset + s.length])?;
                offset += s.length;
            }
        }
        Ok(Self {
            send,
            unix,
            message,
            files,
            packet,
            flags,
            #[cfg(feature = "apk-runtime")]
            source: (r[8] == 207 && r[4] != 0).then_some((r[4], r[5])),
            segments,
            bytes,
        })
    }

    pub(super) fn ready(&self, id: u64) -> Result<bool, i64> {
        poll::with(|h| {
            if self.send {
                h.local_write_ready(id, self.bytes.len())
            } else {
                h.local_read_ready(id)
            }
        })
    }

    pub(super) fn attempt(&mut self, id: u64, deadline: Option<u64>) -> Result<Option<u64>, i64> {
        if self.bytes.is_empty() && !self.packet {
            return Ok(Some(0));
        }
        let amount = if self.send {
            let result = if self.unix {
                let sender = message::credentials()?;
                poll::with(|hub| hub.write_message(id, &self.bytes, sender, &mut self.files))
            } else {
                poll::with(|hub| hub.write_local(id, &self.bytes))
            };
            match result {
                Err(32) if self.flags & MSG_NOSIGNAL == 0 => {
                    signals::broken_pipe();
                    return Err(32);
                }
                other => other?,
            }
        } else {
            self.read(id)?
        };
        if amount.is_none()
            && (self.flags & MSG_DONTWAIT != 0
                || deadline.is_some_and(|d| {
                    deadline_reached(crate::arch::aarch64::timer::counter_value(), d)
                }))
        {
            return Err(11);
        }
        Ok(amount.map(|n| n as u64))
    }

    fn read(&mut self, id: u64) -> Result<Option<usize>, i64> {
        let Some(size) = poll::with(|hub| hub.peek_local(id, &mut self.bytes))? else {
            return Ok(None);
        };
        #[cfg(feature = "apk-runtime")]
        if let Some((address, length)) = self.source {
            super::inet::write_name(id, true, address, length)?;
        }
        let amount = size.min(self.bytes.len());
        let mut offset = 0;
        for s in &self.segments {
            if offset == amount {
                break;
            }
            let end = (offset + s.length).min(amount);
            output(s.address, &self.bytes[offset..end])?;
            offset = end;
        }
        if let Some(message) = &self.message {
            message.deliver(id, self.flags, self.packet && size > amount)?;
        }
        if self.flags & MSG_PEEK == 0 {
            poll::with(|hub| hub.consume_local(id, amount))?;
        }
        Ok(Some(if self.packet && self.flags & MSG_TRUNC != 0 {
            size
        } else {
            amount
        }))
    }
}

#[cfg_attr(feature = "art-runtime", inline(never))]
pub(super) fn timeout(file: &FileRef, send: bool) -> Result<Option<u64>, i64> {
    let [sec, us] = file.socket_timeout(send)?;
    if sec == 0 && us == 0 {
        Ok(None)
    } else {
        linux_sync::deadline(
            sec,
            us * 1000,
            crate::arch::aarch64::timer::frequency_hz(),
            crate::arch::aarch64::timer::counter_value(),
            false,
        )
        .map(Some)
    }
}

pub(super) fn transfer(
    frame: *mut TrapFrame,
    r: &[u64; 31],
    file: FileRef,
    kind: LocalKind,
) -> *mut TrapFrame {
    let saved = signals::restart_deadline(frame, r);
    let result = (|| {
        let op = Transfer::new(r, &file, kind)?;
        let deadline = if let Some(previous) = saved {
            previous
        } else if kind == LocalKind::Pipe {
            None
        } else {
            timeout(&file, op.send)?
        };
        Ok(Call {
            file: Some(file),
            operation: Operation::Transfer(op),
            deadline,
            args: r[..6].try_into().unwrap(),
            owner: owner(current_running_context()),
            tid: current_tid() as u32,
        })
    })();
    match result {
        Ok(call) => run(frame, call),
        Err(error) => runtime::complete(frame, errno(error)),
    }
}

#[cfg(feature = "apk-runtime")]
pub(super) fn named(f: &FileRef, r: &[u64; 31]) -> Result<Option<u64>, i64> {
    let id = f.poll().ok_or(9)?.id;
    match r[8] {
        200 | 203 => {
            if !(3..=110).contains(&r[2]) {
                return Err(22);
            }
            let mut address = [0; 110];
            let bytes = &mut address[..r[2] as usize];
            runtime::copy_in(r[1], bytes)?;
            if bytes[..2] != [1, 0] {
                return Err(97);
            }
            if bytes[2] != 0 {
                return if r[8] == 203 { Ok(None) } else { Err(13) };
            }
            // sockaddr_un.sun_path[0] is the abstract namespace marker.
            // The rest is a byte string, including any trailing NULs.
            if r[8] == 200 {
                poll::with(|h| h.unix_bind(id, &bytes[2..]))?;
            } else {
                let c = message::credentials()?;
                poll::with(|h| h.unix_connect(id, &bytes[2..], c))?;
            }
        }
        201 => {
            let c = message::credentials()?;
            poll::with(|h| h.unix_listen(id, r[1] as i32, c))?;
        }
        204 | 205 => write_name(id, r[8] == 205, r[1], r[2])?,
        _ => return Err(22),
    }
    Ok(Some(0))
}

#[cfg(feature = "apk-runtime")]
pub(super) fn write_name(id: u64, peer: bool, address: u64, length: u64) -> Result<(), i64> {
    let (bytes, size) = poll::with(|h| h.unix_address(id, peer))?;
    super::inet::write_address(&bytes[..size], address, length)
}
