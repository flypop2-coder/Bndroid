//! AArch64 msghdr and cmsghdr on connected AF_UNIX pairs. No user
//! pointers enter the hub. A failed control copy rolls back new descriptors.
use super::*;
use poll::messages::{self, Control, Credentials, MAX_RIGHTS};

const HEADER: usize = 16;
const MAX: usize = HEADER + MAX_RIGHTS * 4 + 32;
const CMSG_CLOEXEC: u64 = 0x4000_0000;
const CTRUNC: u32 = MSG_CTRUNC as u32;
const RIGHTS: u32 = 1;
const CREDENTIALS: u32 = 2;
const SOL_SOCKET: u32 = 1;

pub(super) fn credentials() -> Result<Credentials, i64> {
    let pid = crate::process::current_live_user_process_id().ok_or(3)? as u32;
    let c = crate::process::linux_current_credentials();
    Ok(Credentials {
        pid,
        uid: c.uid,
        gid: c.gid,
    })
}
fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn long(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn aligned(n: usize) -> usize {
    (n + 7) & !7
}

pub(super) struct Message {
    header: u64,
    control: u64,
    capacity: usize,
    pub iov: u64,
    pub count: u64,
}
impl Message {
    pub fn read(address: u64, send: bool) -> Result<Self, i64> {
        let mut header = [0; 56];
        runtime::copy_in(address, &mut header)?;
        if send && long(&header, 0) != 0 && word(&header, 8) != 0 {
            return Err(106);
        }
        let capacity = long(&header, 40) as usize;
        if send && capacity > MAX {
            return Err(90);
        }
        Ok(Self {
            header: address,
            control: long(&header, 32),
            capacity: capacity.min(MAX),
            iov: long(&header, 16),
            count: long(&header, 24),
        })
    }

    pub fn capture(&self, sender: Credentials) -> Result<Vec<FileRef>, i64> {
        let mut files = Vec::new();
        if self.capacity == 0 {
            return Ok(files);
        }
        let mut buf = [0; MAX];
        let mut bytes = &mut buf[..self.capacity];
        runtime::copy_in(self.control, bytes)?;
        while bytes.len() >= HEADER {
            let size = long(bytes, 0) as usize;
            if !(HEADER..=bytes.len()).contains(&size) || word(bytes, 8) != SOL_SOCKET {
                return Err(22);
            }
            let data = &bytes[HEADER..size];
            match word(bytes, 12) {
                CREDENTIALS => {
                    if data.len() != 12
                        || [word(data, 0), word(data, 4), word(data, 8)]
                            != [sender.pid, sender.uid, sender.gid]
                    {
                        return Err(1);
                    }
                }
                RIGHTS => {
                    if !data.len().is_multiple_of(4) || data.len() / 4 > MAX_RIGHTS - files.len() {
                        return Err(22);
                    }
                    files.try_reserve_exact(data.len() / 4).map_err(|_| 12)?;
                    for fd in data.chunks_exact(4) {
                        let f = file(u64::from(word(fd, 0)))?;
                        #[cfg(feature = "apk-webview")]
                        let f = if matches!(f.target(), Target::Private { .. }) {
                            crate::process::with_linux_files(|t| t.volume().scratch_view(&f))?
                        } else {
                            f
                        };
                        if !messages::transferable(&f) {
                            return Err(95);
                        }
                        files.push(f);
                    }
                }
                _ => return Err(22),
            }
            let skip = aligned(size).min(bytes.len());
            bytes = &mut bytes[skip..];
        }
        Ok(files)
    }

    pub fn deliver(&self, id: u64, flags: u64, truncated: bool) -> Result<(), i64> {
        let Control { sender, files } = poll::with(|hub| hub.peek_message(id))?;
        let mut buf = [0; MAX];
        let mut used = 0;
        let mut result = if truncated { MSG_TRUNC as u32 } else { 0 };
        if let Some(c) = sender {
            let size = HEADER + 12;
            let len = self.capacity.min(size);
            if len < size {
                result |= CTRUNC;
            }
            if len >= HEADER {
                control_header(&mut buf, len, CREDENTIALS);
                for (i, v) in [c.pid, c.uid, c.gid].into_iter().enumerate() {
                    buf[HEADER + i * 4..HEADER + i * 4 + 4].copy_from_slice(&v.to_le_bytes())
                }
                used = self.capacity.min(aligned(size));
            }
        }
        let available = self.capacity.saturating_sub(used + HEADER) / 4;
        let mut numbers = Vec::new();
        numbers
            .try_reserve_exact(available.min(files.len()))
            .map_err(|_| 12)?;
        let write = (|| -> Result<(), i64> {
            for f in files.iter().take(available) {
                match crate::process::with_linux_files(|t| {
                    t.insert(f.clone(), 0, flags & CMSG_CLOEXEC != 0)
                }) {
                    Ok(n) => numbers.push(n as u32),
                    Err(24) => break,
                    Err(e) => return Err(e),
                }
            }
            if numbers.len() < files.len() {
                result |= CTRUNC;
            }
            if !numbers.is_empty() {
                let size = HEADER + numbers.len() * 4;
                control_header(&mut buf[used..], size, RIGHTS);
                for (i, fd) in numbers.iter().enumerate() {
                    let offset = used + HEADER + i * 4;
                    buf[offset..offset + 4].copy_from_slice(&fd.to_le_bytes());
                }
                used = self.capacity.min(used + aligned(size));
            }
            if used != 0 {
                output(self.control, &buf[..used])?;
            }
            let field = |offset: u64| self.header.checked_add(offset).ok_or(14);
            output(field(8)?, &0u32.to_le_bytes())?;
            output(field(40)?, &(used as u64).to_le_bytes())?;
            output(field(48)?, &result.to_le_bytes())
        })();
        if write.is_err() {
            crate::process::with_linux_files(|t| {
                for n in numbers {
                    let _ = t.close(n as u64);
                }
            });
        }
        write
    }
}
fn control_header(buf: &mut [u8], len: usize, kind: u32) {
    buf[..8].copy_from_slice(&(len as u64).to_le_bytes());
    buf[8..12].copy_from_slice(&SOL_SOCKET.to_le_bytes());
    buf[12..16].copy_from_slice(&kind.to_le_bytes());
}
