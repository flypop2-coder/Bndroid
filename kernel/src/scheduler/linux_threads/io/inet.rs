//! AF_INET/AF_INET6 for a single application. Routing is opt-in at boot.
//! As with pipe2, calls hold an open description, never a borrowed descriptor.
use super::*;
use poll::inet::{Address, IPV4};

pub(super) fn socket(r: &[u64; 31]) -> Result<u64, i64> {
    if !crate::process::with_linux_files(|t| t.loopback == Some(true)) {
        return Err(13);
    }
    if r[1] & 0xf != 1 {
        return Err(94);
    }
    if !matches!(r[2], 0 | 6) {
        return Err(93);
    }
    let flags = u32::try_from(r[1] & !0xf).map_err(|_| 22)?;
    let socket = FileRef::try_tcp(owner(current_running_context()), r[0] as u16, flags)?;
    insert(socket, r[1])
}

fn endpoint(id: u64, r: &[u64; 31]) -> Result<(u16, [u8; 28]), i64> {
    let family = poll::with(|h| h.tcp_domain(id))?;
    let minimum = if family == IPV4 { 16 } else { 28 };
    if !(minimum..=128).contains(&r[2]) {
        return Err(22);
    }
    let mut bytes = [0; 28];
    runtime::copy_in(r[1], &mut bytes[..minimum as usize])?;
    Ok((family, bytes))
}

#[cfg(feature = "apk-tcp")]
pub(super) fn connect(frame: *mut TrapFrame, r: &[u64; 31], f: FileRef) -> *mut TrapFrame {
    let saved = signals::restart_deadline(frame, r);
    let result = (|| {
        let id = f.poll().ok_or(9)?.id;
        let (family, bytes) = endpoint(id, r)?;
        match Address::decode(&bytes, family) {
            Ok(dest) => {
                poll::with(|h| h.tcp_connect(id, dest))?;
                return Ok(None);
            }
            Err(101) => {}
            Err(e) => return Err(e),
        }
        let deadline = match saved {
            Some(value) => value,
            None => local::timeout(&f, true)?,
        };
        if saved.is_none() {
            let network = poll::with(|h| {
                h.bridge_connect(id, &bytes)?;
                h.tcp_option(id, 1, 36, None)
            })?;
            if network != 0 {
                crate::kprintln!("APK_NETWORK_CONNECT socket={} id={}", id, network);
            }
        }
        if f.flags() & 0x800 != 0 {
            return Err(115);
        }
        Ok(Some(Call {
            file: Some(f),
            operation: Operation::Connect,
            deadline,
            args: r[..6].try_into().unwrap(),
            owner: owner(current_running_context()),
            tid: current_tid() as u32,
        }))
    })();
    match result {
        Ok(Some(call)) => run(frame, call),
        result => {
            wake_ready(crate::arch::aarch64::timer::counter_value());
            runtime::complete(frame, result.map_or_else(errno, |_| 0))
        }
    }
}

pub(super) fn control(f: FileRef, r: &[u64; 31]) -> Result<u64, i64> {
    if !f.is_tcp() {
        return Err(88);
    }
    let id = f.poll().ok_or(9)?.id;
    match r[8] {
        200 | 203 => {
            let (family, bytes) = endpoint(id, r)?;
            let dest = Address::decode(&bytes, family)?;
            poll::with(|h| {
                if r[8] == 200 {
                    h.tcp_bind(id, dest)
                } else {
                    h.tcp_connect(id, dest)
                }
            })?;
        }
        201 => poll::with(|h| h.tcp_listen(id, r[1] as i32))?,
        204 | 205 => write_name(id, r[8] == 205, r[1], r[2])?,
        _ => return Err(22),
    }
    Ok(0)
}

pub(super) fn write_name(id: u64, peer: bool, addr: u64, addrlen: u64) -> Result<(), i64> {
    let (bytes, size) = poll::with(|h| h.tcp_address(id, peer))?;
    write_address(&bytes[..size], addr, addrlen)
}

pub(super) fn write_address(bytes: &[u8], addr: u64, addrlen: u64) -> Result<(), i64> {
    let size = bytes.len();
    let mut len = [0; 4];
    runtime::copy_in(addrlen, &mut len)?;
    let len = usize::try_from(i32::from_le_bytes(len))
        .map_err(|_| 22)?
        .min(size);
    if len > 0 {
        output(addr, &bytes[..len])?;
    }
    output(addrlen, &(size as u32).to_le_bytes())
}

pub(super) fn accept(frame: *mut TrapFrame, r: &[u64; 31], f: FileRef) -> *mut TrapFrame {
    let flags = if r[8] == 242 { r[3] } else { 0 };
    if flags & !(0x800 | 0x80000) != 0 {
        return runtime::complete(frame, errno(22));
    }
    let saved = signals::restart_deadline(frame, r);
    let deadline = match saved.map_or_else(|| local::timeout(&f, false), Ok) {
        Ok(value) => value,
        Err(e) => return runtime::complete(frame, errno(e)),
    };
    run(
        frame,
        Call {
            file: Some(f),
            operation: Operation::Accept { flags },
            args: r[..6].try_into().unwrap(),
            deadline,
            owner: owner(current_running_context()),
            tid: current_tid() as u32,
        },
    )
}

pub(super) fn pending(listener: &FileRef) -> Result<Option<u64>, i64> {
    let id = listener.poll().ok_or(9)?.id;
    poll::with(|h| {
        if listener.uses_unix_hub() {
            h.unix_pending(id)
        } else {
            h.tcp_pending(id)
        }
    })
}

pub(super) fn accept_ready(
    listener: &FileRef,
    flags: u64,
    addr: u64,
    addrlen: u64,
    deadline: Option<u64>,
) -> Result<Option<u64>, i64> {
    let Some(pending) = pending(listener)? else {
        if deadline
            .is_some_and(|d| deadline_reached(crate::arch::aarch64::timer::counter_value(), d))
        {
            return Err(11);
        }
        return Ok(None);
    };
    // Single-CPU IRQ-masked syscall. Validate the destination and slot before
    // dequeuing. A failed userspace copy leaves the listener queue intact.
    crate::process::with_linux_files(|table| table.require_free_slot())?;
    if addr != 0 {
        if listener.uses_unix_hub() {
            local::write_name(pending, true, addr, addrlen)?;
        } else {
            write_name(pending, true, addr, addrlen)?;
        }
    }
    let client = if listener.uses_unix_hub() {
        listener.accept_unix(flags as u32)?
    } else {
        listener.accept_tcp(flags as u32)?
    }
    .ok_or(11)?;
    insert(client, flags).map(Some)
}
