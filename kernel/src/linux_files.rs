//! Immutable runtime files, bounded anonymous memory files and POSIX descriptors
//! for dynamic Bionic. Every pointer is checked against the calling address space.
use crate::{linux_runtime as runtime, process};
use bndroid_kernel::{
    linux_abi::errno,
    linux_fd::{FileRef, Target},
    linux_fs::{Kind, Node, PATH_MAX, Path},
};

#[cfg(feature = "apk-runtime")]
mod private;
#[cfg(feature = "apk-display")]
mod repeats;

const EBADF: i64 = 9;
const EINVAL: i64 = 22;
const AT_FDCWD: u32 = (-100_i32) as u32;
// AArch64 overrides these three asm-generic fcntl bits.
const O_DIRECTORY: u32 = 0x4000;
const O_NOFOLLOW: u32 = 0x8000;
const O_LARGEFILE: u32 = 0x20000;
const O_PATH: u32 = 0x200000;

#[cfg(feature = "art-runtime")]
fn unix_socket(domain: u64, kind: u64, protocol: u64) -> Result<u64, i64> {
    if domain != 1 {
        return Err(97);
    }
    let socket_kind = kind & !(0x80000 | 0x800);
    if socket_kind != 2 && !(cfg!(feature = "linux-launch-runtime") && socket_kind == 1) {
        return Err(94);
    }
    if protocol != 0 {
        return Err(93);
    }
    #[cfg(feature = "apk-runtime")]
    if socket_kind == 1 {
        let owner = process::current_live_user_process_id().ok_or(3)?;
        let socket = FileRef::try_unix_stream(owner, kind as u32 & !0xf)?;
        return process::with_linux_files(|table| table.insert(socket, 0, kind & 0x80000 != 0));
    }
    let target = if socket_kind == 1 {
        Target::Control(bndroid_kernel::linux_control::Kind::Property)
    } else {
        Target::UnixDatagram
    };
    let socket = FileRef::try_new(target, 2 | (kind as u32 & 0x800))?;
    process::with_linux_files(|table| table.insert(socket, 0, kind & 0x80000 != 0))
}
#[cfg(feature = "art-runtime")]
fn unix_connect(fd: u64, address: u64, length: u64) -> Result<u64, i64> {
    let socket = file(fd)?;
    #[cfg(feature = "apk-runtime")]
    let stream = socket.is_named_stream();
    #[cfg(not(feature = "apk-runtime"))]
    let stream = matches!(
        socket.target(),
        Target::Control(bndroid_kernel::linux_control::Kind::Property)
    );
    if !stream && !matches!(socket.target(), Target::UnixDatagram) {
        return Err(88);
    }
    if !(3..=110).contains(&length) {
        return Err(EINVAL);
    }
    let mut bytes = [0; 110];
    input(address, &mut bytes[..length as usize])?;
    if u16::from_le_bytes(bytes[..2].try_into().unwrap()) != 1 {
        return Err(97);
    }
    let path = &bytes[2..length as usize];
    let end = path
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(path.len());
    #[cfg(feature = "linux-launch-runtime")]
    if stream {
        use bndroid_kernel::linux_control::Stream;
        let stream = match &path[..end] {
            b"/dev/socket/property_service" => Stream::Property,
            #[cfg(feature = "apk-tcp")]
            name @ (b"/dev/socket/dnsproxyd" | b"/dev/socket/fwmarkd") => {
                if !process::with_linux_files(|t| t.loopback == Some(true)) {
                    return Err(13);
                }
                if name == b"/dev/socket/fwmarkd" {
                    Stream::Fwmark
                } else {
                    Stream::Resolver
                }
            }
            _ => return Err(2),
        };
        #[cfg(feature = "apk-runtime")]
        return socket.connect_service(stream);
        #[cfg(not(feature = "apk-runtime"))]
        return socket.control().with(|s| {
            if s.stream.is_some() {
                return Err(106);
            }
            s.stream = Some(stream);
            Ok(0)
        });
    }
    // A registered Bndroid log endpoint. Other Unix endpoints remain absent;
    // this is not an implementation of arbitrary Unix-domain IPC/networking.
    if &path[..end] != b"/dev/socket/logdw" {
        return Err(2);
    }
    socket.connect_log()?;
    Ok(0)
}
#[cfg(feature = "apk-tcp")]
#[inline(never)]
fn fwmark(fd: u64, address: u64, flags: u64) -> Result<u64, i64> {
    use bndroid_kernel::linux_control::{Kind, Stream};
    use bndroid_kernel::{linux_fwmark, linux_poll};
    let service = file(fd)?;
    if !matches!(service.target(), Target::Control(Kind::Property)) || flags != 0 {
        return Err(95);
    }
    if !process::with_linux_files(|t| t.loopback == Some(true)) {
        return Err(13);
    }
    service.control().with(|state| {
        if state.stream != Some(Stream::Fwmark) {
            return Err(95);
        }
        if state.response.is_some() || service.socket_write_closed() {
            return Err(32);
        }
        let (request, length) = linux_fwmark::receive(address, input)?;
        let socket = file(request.fd)?;
        if !socket.is_tcp() {
            return Err(88);
        }
        let id = socket.poll().ok_or(EBADF)?.id;
        let mut response = alloc::vec::Vec::new();
        response.try_reserve_exact(4).map_err(|_| 12)?;
        let status = linux_poll::with(|h| request.apply(h, id));
        if status.is_ok() && request.command == 2 {
            crate::kprintln!("APK_SOCKET_NETWORK socket={} id={}", id, request.network);
        }
        let result = status.map_or_else(|err| -(err as i32), |_| 0i32);
        response.extend_from_slice(&result.to_le_bytes());
        state.response = Some(response);
        Ok(length)
    })
}

#[cfg(feature = "art-runtime")]
fn socket_option(r: &[u64; 31]) -> Result<u64, i64> {
    let socket = file(r[0])?;
    let kind = socket.socket_type()?;
    let mut bytes = [0; 16];
    let unix = r[1] == 1
        && matches!(
            socket.target(),
            Target::Local {
                kind: bndroid_kernel::linux_poll::LocalKind::Stream
                    | bndroid_kernel::linux_poll::LocalKind::Datagram
                    | bndroid_kernel::linux_poll::LocalKind::SeqPacket,
                ..
            }
        );
    let unix_id = || socket.poll().map(|f| f.id).ok_or(EBADF);
    let timeout = r[1] == 1 && matches!(r[2], 20 | 21);
    if r[8] == 208 {
        if unix && r[2] == 16 {
            if r[4] < 4 {
                return Err(EINVAL);
            }
            let id = unix_id()?;
            let mut value = [0; 4];
            input(r[3], &mut value)?;
            bndroid_kernel::linux_poll::with(|h| {
                h.pass_credentials(id, Some(i32::from_le_bytes(value) != 0))
            })?;
            return Ok(0);
        }
        #[cfg(feature = "apk-runtime")]
        if socket.is_tcp() && !timeout {
            if r[4] < 4 {
                return Err(22);
            }
            let mut raw = [0; 4];
            input(r[3], &mut raw)?;
            let value = i32::from_le_bytes(raw);
            let id = socket.poll().ok_or(EBADF)?.id;
            bndroid_kernel::linux_poll::with(|h| h.tcp_option(id, r[1], r[2], Some(value)))?;
            return Ok(0);
        }
        if !timeout {
            return Err(92);
        }
        if r[4] < 16 {
            return Err(EINVAL);
        }
        input(r[3], &mut bytes)?;
        return socket.set_socket_timeout(
            r[2] == 21,
            i64::from_le_bytes(bytes[..8].try_into().unwrap()),
            i64::from_le_bytes(bytes[8..].try_into().unwrap()),
        );
    }
    #[cfg(feature = "apk-runtime")]
    let tcp = socket.is_tcp();
    #[cfg(not(feature = "apk-runtime"))]
    let tcp = false;
    let width = if unix && r[2] == 17 {
        let id = unix_id()?;
        let c = bndroid_kernel::linux_poll::with(|h| h.peer_credentials(id))?;
        for (i, v) in [c.pid, c.uid, c.gid].into_iter().enumerate() {
            bytes[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        12
    } else if unix && r[2] == 16 {
        let id = unix_id()?;
        let pass = bndroid_kernel::linux_poll::with(|h| h.pass_credentials(id, None))?;
        bytes[..4].copy_from_slice(&u32::from(pass).to_le_bytes());
        4
    } else if timeout {
        let [seconds, micros] = socket.socket_timeout(r[2] == 21)?;
        bytes[..8].copy_from_slice(&seconds.to_le_bytes());
        bytes[8..].copy_from_slice(&micros.to_le_bytes());
        16
    } else if tcp && r[1] == 1 && r[2] == 13 {
        8 // SO_LINGER is disabled.
    } else {
        let value: u32 = match (r[1], r[2]) {
            #[cfg(feature = "apk-runtime")]
            (level, option) if tcp => {
                let id = socket.poll().ok_or(EBADF)?.id;
                bndroid_kernel::linux_poll::with(|h| h.tcp_option(id, level, option, None))? as u32
            }
            // The AF_UNIX ring bounds both send and receive queues.
            (1, 7 | 8) if unix => bndroid_kernel::linux_poll::LOCAL_CAPACITY as u32,
            (1, 3) => kind, // SO_TYPE
            (1, 4) => 0,    // SO_ERROR, no asynchronous transport errors
            #[cfg(feature = "apk-runtime")]
            (1, 30) if socket.uses_unix_hub() => {
                let id = unix_id()?;
                u32::from(bndroid_kernel::linux_poll::with(|h| h.unix_listening(id))?)
            }
            (1, 30) => 0, // SO_ACCEPTCONN
            (1, 38) => 0, // SO_PROTOCOL
            (1, 39) => 1, // SO_DOMAIN (AF_UNIX)
            _ => return Err(92),
        };
        bytes[..4].copy_from_slice(&value.to_le_bytes());
        4
    };
    let mut size = [0; 4];
    input(r[4], &mut size)?;
    let length = i32::from_le_bytes(size).min(width);
    if length < 0 {
        return Err(EINVAL);
    }
    if length != 0 {
        out(r[3], &bytes[..length as usize])?;
    }
    out(r[4], &length.to_le_bytes())?;
    Ok(0)
}

#[cfg(feature = "art-runtime")]
fn log_datagram(bytes: &[u8]) -> Result<u64, i64> {
    // android_log_header_t is packed: id/u16 tid/u32 seconds/u32 nanoseconds.
    // Attribute records to the authenticated process, not user-supplied IDs.
    if bytes.len() < 11 {
        return Err(EINVAL);
    }
    let pid = process::current_live_user_process_id().unwrap();
    let id = bytes[0];
    if matches!(id, 0 | 1 | 3 | 4 | 7) && bytes.len() > 12 {
        let priority = bytes[11];
        let payload = &bytes[12..];
        let tag_end = payload.iter().position(|byte| *byte == 0).ok_or(EINVAL)?;
        let message = &payload[tag_end + 1..];
        #[cfg(feature = "apk-display")]
        if repeats::skip(pid, id, &bytes[11..], &payload[..tag_end]) {
            return Ok(bytes.len() as u64);
        }
        crate::kprint!(
            "ANDROID_LOG pid={} buffer={} priority={} tag=",
            pid,
            id,
            priority
        );
        for part in [&payload[..tag_end], b" message=", message] {
            for &byte in part {
                if byte == 0 {
                    break;
                }
                // Preserve message text while preventing forged proof lines.
                crate::uart::Uart.write_bytes(&[if matches!(byte, b'\n' | b'\r') {
                    b' '
                } else {
                    byte
                }]);
            }
        }
        crate::kprintln!();
    } else {
        crate::kprintln!(
            "ANDROID_LOG_BINARY pid={} buffer={} bytes={}",
            pid,
            id,
            bytes.len() - 11
        );
    }
    Ok(bytes.len() as u64)
}

// Keep packet buffers out of console write/writev frames: ART's error path
// uses writev, whose per-vector write must not stack two 4 KiB log buffers.
#[cfg(feature = "art-runtime")]
#[inline(never)]
fn write_log_packet(file: &FileRef, address: u64, count: u64) -> Result<u64, i64> {
    if file.socket_write_closed() {
        return Err(32);
    }
    if !file.log_connected() {
        return Err(107);
    }
    if count > 4096 {
        return Err(90);
    }
    let mut bytes = [0; 4096];
    input(address, &mut bytes[..count as usize])?;
    log_datagram(&bytes[..count as usize])
}

#[cfg(feature = "art-runtime")]
#[inline(never)]
fn writev_log_packet(fd: u64, address: u64, count: u64) -> Result<u64, i64> {
    let socket = file(fd)?;
    if socket.socket_write_closed() {
        return Err(32);
    }
    if !socket.log_connected() {
        return Err(107);
    }
    if count > 64 {
        return Err(EINVAL);
    }
    let mut packet = [0; 4096];
    let mut length = 0usize;
    for index in 0..count {
        let mut vector = [0; 16];
        input(address.checked_add(index * 16).ok_or(14)?, &mut vector)?;
        let base = u64::from_le_bytes(vector[..8].try_into().unwrap());
        let requested = u64::from_le_bytes(vector[8..].try_into().unwrap());
        if requested > (packet.len() - length) as u64 {
            return Err(90);
        }
        let end = length + requested as usize;
        input(base, &mut packet[length..end])?;
        length = end;
    }
    log_datagram(&packet[..length])
}

// File I/O's bounded gather buffer must not remain live beneath signal frames.
#[cfg_attr(feature = "art-runtime", inline(never))]
pub fn dispatch(r: &[u64; 31]) -> Option<u64> {
    let result = match r[8] {
        17 => {
            // getcwd; this initial profile starts at the immutable root.
            if r[1] < 2 {
                Err(34)
            } else {
                out(r[0], b"/\0").map(|_| 2)
            }
        }
        23 => process::with_linux_files(|t| t.duplicate(r[0], 0, false)),
        24 => {
            if r[2] as u32 & !0x80000 != 0 {
                Err(EINVAL)
            } else {
                process::with_linux_files(|t| t.duplicate_to(r[0], r[1], r[2] as u32 != 0))
            }
        }
        25 => fcntl(r[0], r[1] as u32 as u64, r[2]),
        #[cfg(feature = "apk-runtime")]
        26..=28 => private::watch(r),
        // Android's ashmem compatibility path uses these ioctls when the
        // caller cannot inspect procfs. Never grant write or execute rights.
        #[cfg(feature = "art-runtime")]
        29 if matches!(r[1], 0x7704 | 0x7706 | 0x4008_7705) => file(r[0]).and_then(|f| {
            if !matches!(f.target(), Target::Memory { .. }) {
                return Err(25);
            }
            let memory = f.memory().ok_or(25)?;
            memory.ashmem_ioctl(r[1], r[2])
        }),
        #[cfg(feature = "apk-display")]
        29 if matches!(
            r[1],
            bndr_abi::android::display::PRESENT..=bndr_abi::android::display::TASK
        ) =>
        {
            file(r[0]).and_then(|file| crate::linux_display::ioctl(&file, r[1], r[2]))
        }
        29 => file(r[0]).and(Err(25)), // ENOTTY; no terminal ioctls.
        #[cfg(feature = "apk-runtime")]
        34..=38 | 45 | 47 | 52 | 53 | 54 | 55 | 82 | 83 | 276 => private::modify(r),
        166 => Ok(process::with_linux_files(|table| table.set_umask(r[0] as u32)) as u64),
        43 => statfs_path(r[0], r[1]),
        44 => file_statfs(r[0], r[1]),
        #[cfg(feature = "art-runtime")]
        46 => truncate(r[0], r[1]),
        48 => access(r[0], r[1], r[2], 0),
        56 => open(r[0], r[1], r[2], r[3] as u32),
        57 => process::with_linux_files(|t| t.close(r[0])).map(|_| 0),
        #[cfg(feature = "linux-launch-runtime")]
        61 => file(r[0]).and_then(|f| {
            #[cfg(feature = "apk-runtime")]
            if let Target::Private { inode, .. } = f.target() {
                return private::directory(&f, inode, r[1], r[2]);
            }
            crate::linux_security::directory(&f, r[1], r[2])
        }),
        62 => file(r[0]).and_then(|f| f.seek(r[1] as i64, r[2])),
        63 => read(r[0], r[1], r[2], None),
        64 => write(r[0], r[1], r[2]),
        #[cfg(feature = "art-runtime")]
        65 => readv(r[0], r[1], r[2]),
        66 => writev(r[0], r[1], r[2]),
        67 => read(r[0], r[1], r[2], Some(r[3])),
        #[cfg(feature = "art-runtime")]
        68 => file(r[0]).and_then(|f| write_memory(&f, r[1], r[2], Some(r[3]))),
        78 => readlink(r[0], r[1], r[2], r[3]),
        79 => statat(r[0], r[1], r[2], r[3]),
        80 => file(r[0]).and_then(|f| stat(f.target(), r[1])),
        #[cfg(feature = "art-runtime")]
        198 => unix_socket(r[0], r[1], r[2]),
        #[cfg(feature = "art-runtime")]
        203 => unix_connect(r[0], r[1], r[2]),
        #[cfg(feature = "linux-launch-runtime")]
        207 => file(r[0]).and_then(|f| {
            if !matches!(
                f.target(),
                Target::Control(bndroid_kernel::linux_control::Kind::Property)
            ) {
                return Err(88);
            }
            if r[4] != 0 || r[5] != 0 {
                return Err(95);
            }
            crate::linux_property_service::recv(&f, r[1], r[2], r[3])
        }),
        #[cfg(feature = "art-runtime")]
        208 | 209 => socket_option(r),
        #[cfg(feature = "art-runtime")]
        210 => file(r[0]).and_then(|socket| socket.shutdown(r[1])),
        #[cfg(feature = "apk-tcp")]
        211 => fwmark(r[0], r[1], r[2]),
        222 if r[3] & 0x20 == 0 => mmap_file(r[..6].try_into().unwrap()),
        #[cfg(feature = "apk-runtime")]
        223 => file(r[0]).and_then(|opened| {
            // fadvise64 is advisory. The initrd and the app volume are
            // memory-backed and have no disk cache to read or evict.
            if opened.flags() & O_PATH != 0 {
                return Err(EBADF);
            }
            if !matches!(
                opened.target(),
                Target::Node(_)
                    | Target::Private { .. }
                    | Target::Memory { .. }
                    | Target::Snapshot { .. }
            ) {
                return Err(29);
            }
            if (r[2] as i64) < 0 || r[3] > 5 {
                return Err(EINVAL);
            }
            Ok(0)
        }),
        #[cfg(feature = "art-runtime")]
        232 => mincore(r[0], r[1], r[2]),
        233 => {
            process::with_current_linux_address_space(|space| space.linux_madvise(r[0], r[1], r[2]))
        }
        #[cfg(feature = "art-runtime")]
        279 => memfd_create(r[0], r[1]),
        439 => access(r[0], r[1], r[2], r[3]),
        _ => return None,
    };
    Some(result.unwrap_or_else(errno))
}

fn file(fd: u64) -> Result<FileRef, i64> {
    process::with_linux_files(|table| table.file(fd))
}
#[cfg(feature = "art-runtime")]
fn memfd_create(address: u64, flags: u64) -> Result<u64, i64> {
    if flags & !3 != 0 {
        return Err(EINVAL);
    }
    let mut name = [0; 250];
    for index in 0..name.len() {
        input(
            address.checked_add(index as u64).ok_or(14)?,
            &mut name[index..index + 1],
        )?;
        if name[index] == 0 {
            let file = FileRef::try_memory(&name[..index], flags as u32)?;
            return process::with_linux_files(|t| t.insert(file, 0, flags & 1 != 0));
        }
    }
    Err(EINVAL)
}
#[cfg(feature = "art-runtime")]
#[inline(never)]
fn mincore(start: u64, length: u64, output: u64) -> Result<u64, i64> {
    use bndroid_kernel::linux_vm::{ARENA_END, ENOMEM, PAGE};
    let start = runtime::user_address(start);
    if !start.is_multiple_of(PAGE) {
        return Err(EINVAL);
    }
    if start.checked_add(length).is_none_or(|end| end > ARENA_END) {
        return Err(ENOMEM);
    }
    let mut vector = [0; 1024];
    let mut offset = 0;
    while offset < length {
        let size = (length - offset).min(PAGE * vector.len() as u64);
        let part = &mut vector[..size.div_ceil(PAGE) as usize];
        process::with_current_linux_address_space(|s| {
            s.linux_residency(start + offset, size, part)
        })?;
        out(output.checked_add(offset / PAGE).ok_or(14)?, part)?;
        offset += size;
    }
    Ok(0)
}

#[cfg(feature = "art-runtime")]
fn truncate(fd: u64, length: u64) -> Result<u64, i64> {
    let opened = file(fd)?;
    if !opened.writable() {
        return Err(EINVAL);
    }
    #[cfg(feature = "apk-runtime")]
    if let Target::Private { inode, .. } = opened.target() {
        return private::resize(inode, length);
    }
    #[cfg(feature = "apk-webview")]
    if let Some(inode) = opened.scratch_inode() {
        return process::resize_app_file(inode, length, private::now());
    }
    let memory = opened.memory().ok_or(EINVAL)?;
    process::linux_memfd_resize(memory, length)
}
#[cfg(feature = "art-runtime")]
#[inline(never)]
fn read_memory(file: &FileRef, address: u64, count: u64, offset: Option<u64>) -> Result<u64, i64> {
    let memory = file.memory().ok_or(EINVAL)?;
    let position = offset.unwrap_or_else(|| file.position());
    if position > i64::MAX as u64 {
        return Err(EINVAL);
    }
    let count = count
        .min(0x7ffff000)
        .min(memory.len().saturating_sub(position));
    let mut bytes = [0; 4096];
    let mut total = 0;
    while total < count {
        let length = memory.read(
            position + total,
            &mut bytes[..(count - total).min(4096) as usize],
        );
        if let Err(error) = address
            .checked_add(total)
            .ok_or(14)
            .and_then(|p| out(p, &bytes[..length]))
        {
            if total == 0 {
                return Err(error);
            }
            break;
        }
        total += length as u64;
    }
    if offset.is_none() {
        file.set_position(position + total);
    }
    #[cfg(feature = "apk-runtime")]
    if total != 0
        && let Target::Private { inode, .. } = file.target()
    {
        process::with_linux_files(|t| t.volume().accessed(inode));
    }
    Ok(total)
}
#[cfg(feature = "art-runtime")]
#[inline(never)]
fn write_memory(file: &FileRef, address: u64, count: u64, offset: Option<u64>) -> Result<u64, i64> {
    if !file.writable() {
        return Err(EBADF);
    }
    let memory = file.memory().ok_or(29)?;
    let position = if file.flags() & 0x400 != 0 {
        memory.len()
    } else {
        offset.unwrap_or_else(|| file.position())
    };
    if position > i64::MAX as u64 {
        return Err(EINVAL);
    }
    let count = count.min(0x7ffff000);
    if count == 0 {
        return Ok(0);
    }
    if !memory.may_write() {
        return Err(1);
    }
    if position
        .checked_add(count)
        .is_none_or(|end| end > bndroid_kernel::linux_memfd::MAX_BYTES)
    {
        return Err(27);
    }
    let mut bytes = [0; 4096];
    let mut total = 0;
    while total < count {
        let length = (count - total).min(4096) as usize;
        let result = address
            .checked_add(total)
            .ok_or(14)
            .and_then(|p| input(p, &mut bytes[..length]))
            .and_then(|_| {
                let end = position + total + length as u64;
                #[cfg(feature = "apk-runtime")]
                if let Target::Private { inode, .. } = file.target() {
                    private::resize(inode, end.max(memory.len()))?;
                    return memory.write(position + total, &bytes[..length]);
                }
                #[cfg(feature = "apk-webview")]
                if let Some(inode) = file.scratch_inode() {
                    if end > memory.len() {
                        process::resize_app_file(inode, end, private::now())?;
                    }
                    return memory.write(position + total, &bytes[..length]);
                }
                if end > memory.len() {
                    process::linux_memfd_resize(memory, end)?;
                }
                memory.write(position + total, &bytes[..length])
            });
        match result {
            Ok(written) => total += written as u64,
            Err(error) => {
                if total == 0 {
                    return Err(error);
                }
                break;
            }
        }
    }
    if offset.is_none() {
        file.set_position(position + total);
    }
    Ok(total)
}
fn statfs_path(pathname: u64, output: u64) -> Result<u64, i64> {
    let mut buffer = [0; PATH_MAX + 1];
    let name = name(pathname, &mut buffer)?;
    #[cfg(feature = "apk-runtime")]
    if let Some(path) = private::route(AT_FDCWD as u64, name)? {
        private::stat_path(&path)?;
        return private::statfs(output);
    }
    let node = node(AT_FDCWD as u64, name, true)?;
    #[cfg(feature = "linux-launch-runtime")]
    if node.path == "sys/fs/selinux" || node.path.starts_with("sys/fs/selinux/") {
        return security_statfs(output);
    }
    let _ = node;
    statfs(output)
}
fn file_statfs(fd: u64, output: u64) -> Result<u64, i64> {
    let opened = file(fd)?;
    #[cfg(feature = "apk-runtime")]
    if matches!(opened.target(), Target::Private { .. }) {
        return private::statfs(output);
    }
    #[cfg(feature = "linux-launch-runtime")]
    if matches!(
        opened.target(),
        Target::Control(
            bndroid_kernel::linux_control::Kind::Access
                | bndroid_kernel::linux_control::Kind::Context
        )
    ) || matches!(opened.target(), Target::Node(n) if n.path.starts_with("sys/fs/selinux"))
    {
        return security_statfs(output);
    }
    if opened.memory().is_none() {
        return statfs(output);
    }
    let mut bytes = [0; 120];
    let (live, _, _) = bndroid_kernel::linux_pages::snapshot();
    let capacity = bndroid_kernel::linux_pages::MAX_PAGES as u64;
    for (offset, value) in [
        (0, 0x0102_1994_u64),
        (8, 4096),
        (16, capacity),
        (24, capacity.saturating_sub(live)),
        (32, capacity.saturating_sub(live)),
        (40, bndroid_kernel::linux_fd::CAPACITY as u64),
        (56, 2),
        (64, 255),
        (72, 4096),
    ] {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }
    out(output, &bytes).map(|_| 0)
}
fn statfs(output: u64) -> Result<u64, i64> {
    let (length, files) = crate::linux_rootfs::usage();
    let mut bytes = [0; 120];
    // Own immutable filesystem magic, 4 KiB blocks, no writable capacity.
    for (offset, value) in [
        (0, 0x424e4452_u64),
        (8, 4096),
        (16, length.div_ceil(4096) as u64),
        (40, files as u64),
        (56, 1),
        (64, PATH_MAX as u64),
        (72, 4096),
        (80, 3),
    ] {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }
    out(output, &bytes).map(|_| 0)
}
#[cfg(feature = "linux-launch-runtime")]
fn security_statfs(output: u64) -> Result<u64, i64> {
    let mut bytes = [0; 120];
    for (offset, value) in [
        (0, 0xf97cff8c_u64),
        (8, 4096),
        (64, 255),
        (72, 4096),
        (80, 2),
    ] {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }
    out(output, &bytes).map(|_| 0)
}
fn out(address: u64, bytes: &[u8]) -> Result<(), i64> {
    let result = runtime::copy_out(address, bytes) as i64;
    if result < 0 { Err(-result) } else { Ok(()) }
}
fn input(address: u64, bytes: &mut [u8]) -> Result<(), i64> {
    runtime::copy_in(address, bytes)
}
fn name(address: u64, bytes: &mut [u8; PATH_MAX + 1]) -> Result<&str, i64> {
    for index in 0..=PATH_MAX {
        input(
            address.checked_add(index as u64).ok_or(14)?,
            &mut bytes[index..index + 1],
        )?;
        if bytes[index] == 0 {
            return core::str::from_utf8(&bytes[..index]).map_err(|_| EINVAL);
        }
    }
    Err(36)
}
fn path(dir: u64, name: &str) -> Result<Path, i64> {
    if name.starts_with('/') || dir as u32 == AT_FDCWD {
        return Path::normalize("", name);
    }
    let opened = file(dir)?;
    match opened.target() {
        Target::Node(node) if node.kind == Kind::Directory => {
            #[cfg(feature = "art-runtime")]
            if let Some(entry) = bndroid_kernel::linux_proc::task::Entry::decode(node.inode) {
                if !crate::scheduler::linux_threads::has_thread(entry.tid) {
                    return Err(2);
                }
                return Path::normalize(&entry.path()?, name);
            }
            Path::normalize(node.path, name)
        }
        #[cfg(feature = "apk-runtime")]
        Target::Private {
            inode,
            directory: true,
        } => process::with_linux_files(|t| t.volume().relative(inode, name)),
        _ => Err(20),
    }
}
fn node(dir: u64, name: &str, follow: bool) -> Result<Node<'static>, i64> {
    let path = path(dir, name)?;
    #[cfg(feature = "apk-runtime")]
    let path = bndroid_kernel::linux_private::album_path(&path)?.unwrap_or(path);
    #[cfg(feature = "apk-runtime")]
    let path = bndroid_kernel::linux_private::expansion_path(&path)?.unwrap_or(path);
    #[cfg(feature = "linux-launch-runtime")]
    if let Some(node) = crate::linux_security::proc_node(path.as_str())? {
        return Ok(node);
    }
    #[cfg(feature = "art-runtime")]
    let path = if let Some(suffix) = path.as_str().strip_prefix("proc/") {
        use crate::scheduler::linux_threads;
        let pid = process::current_live_user_process_id().ok_or(3)? as u32;
        if let Some(entry) = bndroid_kernel::linux_proc::task::Entry::lookup(
            path.as_str(),
            pid,
            linux_threads::current_tid() as u32,
        ) {
            if !linux_threads::has_thread(entry.tid) {
                return Err(2);
            }
            let node = entry.node();
            if path.requires_directory() && node.kind != Kind::Directory {
                return Err(20);
            }
            return Ok(node);
        }
        let (group, leaf) = suffix.split_once('/').unwrap_or((suffix, ""));
        if !group.starts_with('0')
            && group.as_bytes().first().is_some_and(u8::is_ascii_digit)
            && group.parse::<u32>() == Ok(pid)
            && matches!(
                leaf,
                "" | "cmdline"
                    | "maps"
                    | "smaps"
                    | "smaps_rollup"
                    | "stat"
                    | "status"
                    | "statm"
                    | "exe"
                    | "comm"
                    | "task"
            )
        {
            if path.requires_directory() && !matches!(leaf, "" | "task") {
                return Err(20);
            }
            if leaf.is_empty() {
                Path::normalize("proc", "self")?
            } else {
                Path::normalize("proc/self", leaf)?
            }
        } else {
            path
        }
    } else {
        path
    };
    // The kernel image for a direct linker invocation remains the interpreter.
    if path.as_str() == "proc/self/exe" {
        if follow {
            return crate::linux_rootfs::resolve(
                &Path::normalize("", "/apex/com.android.runtime/bin/linker64")?,
                true,
            );
        }
        return Ok(Node {
            path: "proc/self/exe",
            data: b"/apex/com.android.runtime/bin/linker64",
            kind: Kind::Symlink,
            mode: 0o777,
            inode: 5,
        });
    }
    crate::linux_rootfs::resolve(&path, follow)
}
fn target(node: Node<'static>) -> Target {
    match node.path {
        #[cfg(feature = "linux-launch-runtime")]
        "sys/fs/selinux/access" => Target::Control(bndroid_kernel::linux_control::Kind::Access),
        #[cfg(feature = "linux-launch-runtime")]
        "sys/fs/selinux/context" => Target::Control(bndroid_kernel::linux_control::Kind::Context),
        "dev/null" => Target::Null,
        "dev/urandom" => Target::Random,
        #[cfg(feature = "art-runtime")]
        "dev/binder" => Target::Binder(bndroid_kernel::linux_binder::Domain::Binder),
        #[cfg(feature = "art-runtime")]
        "dev/hwbinder" => Target::Binder(bndroid_kernel::linux_binder::Domain::Hardware),
        #[cfg(feature = "art-runtime")]
        "dev/vndbinder" => Target::Binder(bndroid_kernel::linux_binder::Domain::Vendor),
        _ => Target::Node(node),
    }
}

fn open(dir: u64, address: u64, raw_flags: u64, _mode: u32) -> Result<u64, i64> {
    let flags = u32::try_from(raw_flags).map_err(|_| EINVAL)?;
    let mut buffer = [0; PATH_MAX + 1];
    let value = name(address, &mut buffer)?;
    #[cfg(feature = "apk-runtime")]
    if let Some(path) = private::resolve(
        dir,
        value,
        flags & O_NOFOLLOW == 0 && (flags & 0xc0 != 0xc0 || flags & O_PATH != 0),
    )? {
        return private::open(&path, flags, _mode);
    }
    // RDONLY/WRONLY/RDWR, NONBLOCK, LARGEFILE, DIRECTORY, NOFOLLOW, CLOEXEC, PATH.
    if flags & !(3 | 0x800 | O_LARGEFILE | O_DIRECTORY | O_NOFOLLOW | 0x80000 | O_PATH) != 0 {
        return Err(if flags & (0x40 | 0x200 | 0x400) != 0 {
            30
        } else {
            EINVAL
        });
    }
    if flags & 3 == 3 {
        return Err(EINVAL);
    }
    let node = node(dir, value, flags & O_NOFOLLOW == 0)?;
    if node.kind == Kind::Symlink && flags & O_PATH == 0 {
        return Err(40);
    }
    if flags & O_DIRECTORY != 0 && node.kind != Kind::Directory {
        return Err(20);
    }
    let target = target(node);
    if flags & O_PATH == 0 && flags & 3 != 0 {
        match target {
            Target::Null | Target::Binder(_) | Target::Control(_) => {}
            Target::Node(n) if n.kind == Kind::Directory => return Err(21),
            _ => return Err(30),
        }
    }
    let stored = if flags & O_PATH != 0 {
        flags & (O_PATH | O_DIRECTORY | O_NOFOLLOW)
    } else {
        flags & !0x80000
    };
    #[cfg(feature = "linux-launch-runtime")]
    if node.path == "dev/__properties__" && flags & O_PATH == 0 {
        let f = crate::linux_property_service::open()?.property_view(stored)?;
        return process::with_linux_files(|t| t.insert(f, 0, flags & 0x80000 != 0));
    }
    #[cfg(feature = "art-runtime")]
    if let Target::Binder(domain) = target
        && flags & O_PATH == 0
    {
        let identity = bndroid_kernel::linux_binder::Identity {
            process: process::current_live_user_process_id().ok_or(3)?,
            uid: process::linux_current_credentials().uid,
            security_context: {
                #[cfg(feature = "linux-launch-runtime")]
                {
                    bndroid_kernel::linux_launch::SECURITY_CONTEXTS
                        [bndroid_kernel::linux_launch::role(
                            process::linux_security_profile(None).ok_or(3)?,
                        )]
                }
                #[cfg(not(feature = "linux-launch-runtime"))]
                {
                    ""
                }
            },
        };
        #[cfg(feature = "apk-pair")]
        let domain = if process::linux_security_profile(None).ok_or(3)? >= 5 {
            domain.peer()
        } else {
            domain
        };
        let file = FileRef::try_binder(identity, domain, stored)?;
        return process::with_linux_files(|t| t.insert(file, 0, flags & 0x80000 != 0));
    }
    #[cfg(feature = "art-runtime")]
    let file = if node.path == "proc/self/cmdline" {
        FileRef::try_snapshot(
            node.path,
            node.inode,
            stored,
            crate::userboot::linux_cmdline()?,
        )?
    } else if let Some(entry) = bndroid_kernel::linux_proc::task::Entry::decode(node.inode)
        && let Some(view) = entry.view()
    {
        FileRef::try_snapshot(
            node.path,
            node.inode,
            stored,
            process::linux_proc_snapshot(view, Some(entry.tid))?,
        )?
    } else if let Some(view) = bndroid_kernel::linux_proc::View::parse(node.path) {
        FileRef::try_snapshot(
            node.path,
            node.inode,
            stored,
            process::linux_proc_snapshot(view, None)?,
        )?
    } else if node.path == "proc/cpuinfo" {
        FileRef::try_snapshot(
            node.path,
            node.inode,
            stored,
            crate::arch::aarch64::linux_cpu().cpuinfo()?,
        )?
    } else if node.path == "proc/meminfo" {
        let (total, free) = bndroid_kernel::memory::usable_and_free_bytes();
        FileRef::try_snapshot(
            node.path,
            node.inode,
            stored,
            bndroid_kernel::linux_proc::meminfo(total, free)?,
        )?
    } else {
        FileRef::try_new(target, stored)?
    };
    #[cfg(not(feature = "art-runtime"))]
    let file = FileRef::try_new(target, stored)?;
    process::with_linux_files(|table| table.insert(file, 0, flags & 0x80000 != 0))
}

fn fcntl(fd: u64, command: u64, argument: u64) -> Result<u64, i64> {
    #[cfg(feature = "apk-runtime")]
    if matches!(command, 5..=7 | 1033 | 1034)
        && matches!(file(fd)?.target(), Target::Private { .. })
    {
        if command >= 1033 {
            return Err(EINVAL);
        }
        return private::lock(fd, command, argument);
    }
    match command {
        0 | 1030 => process::with_linux_files(|t| t.duplicate(fd, argument, command == 1030)),
        1 => process::with_linux_files(|t| t.fd_flags(fd)),
        2 => process::with_linux_files(|t| t.set_fd_flags(fd, argument & 1)).map(|_| 0),
        3 => file(fd).map(|f| f.flags() as u64),
        4 => file(fd)
            .and_then(|f| f.set_status_flags(argument as u32))
            .map(|_| 0),
        #[cfg(feature = "art-runtime")]
        1032 => match file(fd)?.target() {
            Target::Local {
                kind: bndroid_kernel::linux_poll::LocalKind::Pipe,
                ..
            } => Ok(bndroid_kernel::linux_poll::LOCAL_CAPACITY as u64),
            _ => Err(EBADF),
        },
        #[cfg(feature = "art-runtime")]
        1033 => {
            let opened = file(fd)?;
            if !opened.writable() {
                return Err(1);
            }
            let memory = opened.memory().ok_or(EINVAL)?;
            process::linux_memfd_seal(memory, argument)
        }
        #[cfg(feature = "art-runtime")]
        1034 => file(fd)?.memory().map(|m| m.seals() as u64).ok_or(EINVAL),
        _ => file(fd).and(Err(EINVAL)),
    }
}
fn read(fd: u64, address: u64, count: u64, offset: Option<u64>) -> Result<u64, i64> {
    let file = file(fd)?;
    if !file.readable() {
        return Err(EBADF);
    }
    #[cfg(feature = "linux-launch-runtime")]
    if matches!(file.target(), Target::Control(_)) {
        if offset.is_some() {
            return Err(29);
        }
        if matches!(
            file.target(),
            Target::Control(bndroid_kernel::linux_control::Kind::Property)
        ) {
            return crate::linux_property_service::recv(&file, address, count, 0);
        }
        return crate::linux_security::read(&file, address, count);
    }
    #[cfg(feature = "art-runtime")]
    if file.memory().is_some() {
        return read_memory(&file, address, count, offset);
    }
    let position = offset.unwrap_or_else(|| file.position());
    if position > i64::MAX as u64 {
        return Err(EINVAL);
    }
    // Regular immutable files can satisfy a full read up to EOF. Android's
    // ZIP reader expects its central-directory window in one pread operation.
    // The catalog and caller's owned mappings bound the actual copy length.
    let limit = count.min(0x7ffff000) as usize;
    let bytes = match file.target() {
        Target::Null if offset.is_none() => return Ok(0),
        Target::Random if offset.is_none() => {
            let result = runtime::getrandom(address, count, 0) as i64;
            return if result < 0 {
                Err(-result)
            } else {
                Ok(result as u64)
            };
        }
        Target::Node(node) if node.kind == Kind::File => node.data,
        Target::Snapshot { .. } => {
            let mut cursor = address;
            let n = file
                .snapshot()
                .ok_or(EBADF)?
                .read_at(position, limit, |chunk| {
                    out(cursor, chunk)?;
                    cursor = cursor.checked_add(chunk.len() as u64).ok_or(14)?;
                    Ok(())
                })? as u64;
            if offset.is_none() {
                file.set_position(position + n);
            }
            return Ok(n);
        }
        Target::Node(node) if node.kind == Kind::Directory => return Err(21),
        #[cfg(feature = "apk-runtime")]
        Target::Private {
            directory: true, ..
        } => return Err(21),
        _ => return Err(29),
    };
    let start = (position as usize).min(bytes.len());
    let length = limit.min(bytes.len() - start);
    out(address, &bytes[start..start + length])?;
    if offset.is_none() {
        file.set_position(position + length as u64);
    }
    Ok(length as u64)
}
#[cfg_attr(feature = "art-runtime", inline(never))]
fn write(fd: u64, address: u64, count: u64) -> Result<u64, i64> {
    let file = file(fd)?;
    if !file.writable() {
        return Err(EBADF);
    }
    match file.target() {
        #[cfg(feature = "linux-launch-runtime")]
        Target::Control(kind) => {
            if count > 512 {
                return Err(90);
            }
            let mut bytes = [0; 512];
            input(address, &mut bytes[..count as usize])?;
            if kind == bndroid_kernel::linux_control::Kind::Property {
                return crate::linux_property_service::write(&file, &bytes[..count as usize]);
            }
            crate::linux_security::write(&file, kind, &bytes[..count as usize])
        }
        #[cfg(feature = "art-runtime")]
        Target::Memory { .. } => write_memory(&file, address, count, None),
        #[cfg(feature = "apk-runtime")]
        Target::Private {
            directory: false, ..
        } => write_memory(&file, address, count, None),
        #[cfg(feature = "art-runtime")]
        Target::UnixDatagram => write_log_packet(&file, address, count),
        Target::Null => Ok(count.min(0x7ffff000)),
        Target::Console => {
            let count = count.min(256) as usize;
            let mut bytes = [0; 256];
            input(address, &mut bytes[..count])?;
            crate::uart::Uart.write_bytes(&bytes[..count]);
            Ok(count as u64)
        }
        _ => Err(30),
    }
}
#[cfg(feature = "art-runtime")]
#[inline(never)]
fn readv(fd: u64, address: u64, count: u64) -> Result<u64, i64> {
    if !file(fd)?.readable() {
        return Err(EBADF);
    }
    if count > 1024 {
        return Err(EINVAL);
    }
    // Copy the complete vector before writes. A destination can overlap
    // the iovec array, including the description of a later buffer.
    let mut segments = alloc::vec::Vec::new();
    segments.try_reserve_exact(count as usize).map_err(|_| 12)?;
    let mut left = 0x7fff_f000_u64;
    for i in 0..count {
        let mut raw = [0; 16];
        input(address.checked_add(i * 16).ok_or(14)?, &mut raw)?;
        let base = u64::from_le_bytes(raw[..8].try_into().unwrap());
        let size = u64::from_le_bytes(raw[8..].try_into().unwrap());
        if size > i64::MAX as u64 {
            return Err(EINVAL);
        }
        let len = size.min(left);
        if len > 0 {
            segments.push((base, len));
            left -= len;
        }
    }
    let mut total = 0;
    for (base, len) in segments {
        match read(fd, base, len, None) {
            Ok(n) => {
                total += n;
                if n < len {
                    break;
                }
            }
            Err(error) => return if total == 0 { Err(error) } else { Ok(total) },
        }
    }
    Ok(total)
}

#[cfg_attr(feature = "art-runtime", inline(never))]
fn writev(fd: u64, address: u64, count: u64) -> Result<u64, i64> {
    #[cfg(feature = "art-runtime")]
    if matches!(file(fd)?.target(), Target::UnixDatagram) {
        return writev_log_packet(fd, address, count);
    }
    if !file(fd)?.writable() {
        return Err(EBADF);
    }
    if count > 64 {
        return Err(EINVAL);
    }
    let mut total = 0;
    for index in 0..count {
        let mut vector = [0; 16];
        if let Err(error) = input(address.checked_add(index * 16).ok_or(14)?, &mut vector) {
            return if total == 0 { Err(error) } else { Ok(total) };
        }
        let base = u64::from_le_bytes(vector[..8].try_into().unwrap());
        let requested = u64::from_le_bytes(vector[8..].try_into().unwrap());
        let written = match write(fd, base, requested.min(256 - total)) {
            Ok(bytes) => bytes,
            Err(error) => return if total == 0 { Err(error) } else { Ok(total) },
        };
        total += written;
        if written < requested || total == 256 {
            break;
        }
    }
    Ok(total)
}
fn stat(target: Target, address: u64) -> Result<u64, i64> {
    let mut bytes = [0; 128]; // Linux asm-generic stat, LP64.
    let (inode, mode, size, device) = match target {
        Target::Node(node) => (
            node.inode,
            node.mode
                | match node.kind {
                    Kind::File => 0o100000,
                    Kind::Directory => 0o040000,
                    Kind::Symlink => 0o120000,
                },
            node.data.len() as u64,
            0_u64,
        ),
        Target::Null => (3, 0o020666, 0, 0x103),
        Target::Random => (4, 0o020444, 0, 0x109),
        Target::Console => (6, 0o020222, 0, 0),
        Target::Snapshot { inode, .. } => (inode, 0o100444, 0, 0),
        Target::UnixDatagram => (0, 0o140777, 0, 0),
        Target::Local { kind, inode } => {
            let mode = if kind == bndroid_kernel::linux_poll::LocalKind::Pipe {
                0o010600
            } else {
                0o140777
            };
            (inode, mode, 0, 0)
        }
        Target::Control(bndroid_kernel::linux_control::Kind::Property) => (0x20201, 0o140666, 0, 0),
        Target::Control(_) => (0x20200, 0o100666, 0, 0),
        Target::Memory { inode, length } => (inode, 0o100777, length, 0),
        #[cfg(feature = "apk-runtime")]
        Target::Private { inode, .. } => {
            let info = process::with_linux_files(|t| t.volume().stat_inode(inode))?;
            return private::stat(info, address);
        }
        Target::Properties { inode, length } => (inode, 0o100444, length, 0),
        Target::Binder(domain) => (7 + domain as u64, 0o020666, 0, 0),
        #[cfg(feature = "apk-runtime")]
        Target::Inotify => (8, 0o600, 0, 0),
        Target::EventFd | Target::TimerFd | Target::Epoll => (8, 0o600, 0, 0),
    };
    bytes[..8].copy_from_slice(&1_u64.to_le_bytes());
    bytes[8..16].copy_from_slice(&inode.to_le_bytes());
    bytes[16..20].copy_from_slice(&mode.to_le_bytes());
    bytes[20..24].copy_from_slice(&1_u32.to_le_bytes());
    if matches!(target, Target::Memory { .. }) {
        bytes[20..24].copy_from_slice(&0_u32.to_le_bytes());
        bytes[24..28].copy_from_slice(&10000_u32.to_le_bytes());
        bytes[28..32].copy_from_slice(&10000_u32.to_le_bytes());
    }
    bytes[32..40].copy_from_slice(&device.to_le_bytes());
    bytes[48..56].copy_from_slice(&size.to_le_bytes());
    bytes[56..60].copy_from_slice(&4096_u32.to_le_bytes());
    bytes[64..72].copy_from_slice(&size.div_ceil(512).to_le_bytes());
    out(address, &bytes).map(|_| 0)
}
fn statat(dir: u64, pathname: u64, address: u64, flags: u64) -> Result<u64, i64> {
    if flags & !(0x100 | 0x800 | 0x1000) != 0 {
        return Err(EINVAL);
    }
    let mut buffer = [0; PATH_MAX + 1];
    let value = name(pathname, &mut buffer)?;
    let target = if value.is_empty() && flags & 0x1000 != 0 {
        file(dir)?.target()
    } else {
        #[cfg(feature = "apk-runtime")]
        if let Some(path) = private::resolve(dir, value, flags & 0x100 == 0)? {
            return private::stat(private::stat_path(&path)?, address);
        }
        target(node(dir, value, flags & 0x100 == 0)?)
    };
    stat(target, address)
}
fn access(dir: u64, pathname: u64, mode: u64, flags: u64) -> Result<u64, i64> {
    if mode & !7 != 0 || flags & !(0x100 | 0x200) != 0 {
        return Err(EINVAL);
    }
    let mut buffer = [0; PATH_MAX + 1];
    let value = name(pathname, &mut buffer)?;
    #[cfg(feature = "apk-runtime")]
    if let Some(path) = private::resolve(dir, value, flags & 0x100 == 0)? {
        let item = private::stat_path(&path)?;
        return if (item.mode as u64 >> 6) & mode == mode {
            Ok(0)
        } else {
            Err(13)
        };
    }
    let node = node(dir, value, flags & 0x100 == 0)?;
    if mode & 2 != 0
        && !matches!(
            node.path,
            "dev/null" | "dev/binder" | "dev/hwbinder" | "dev/vndbinder"
        )
    {
        return Err(30);
    }
    if node.mode as u64 & mode != mode {
        return Err(13);
    }
    Ok(0)
}
fn readlink(dir: u64, pathname: u64, output: u64, capacity: u64) -> Result<u64, i64> {
    if capacity == 0 {
        return Err(EINVAL);
    }
    let mut buffer = [0; PATH_MAX + 1];
    let value = name(pathname, &mut buffer)?;
    #[cfg(feature = "apk-runtime")]
    if value.is_empty() {
        return private::readlink(dir, value, output, capacity)?.ok_or(2);
    }
    let path = path(dir, value)?;
    if let Some(number) = path.as_str().strip_prefix("proc/self/fd/") {
        let fd = number.parse::<u64>().map_err(|_| 2)?;
        let opened = file(fd).map_err(|_| 2)?;
        #[cfg(feature = "apk-runtime")]
        if let Target::Private { inode, .. } = opened.target() {
            let bytes = process::with_linux_files(|t| t.volume().link(inode))?;
            let length = bytes.len().min(capacity as usize);
            return out(output, &bytes[..length]).map(|_| length as u64);
        }
        if let Some(memory) = opened.memory() {
            let mut bytes = [0; 280];
            let prefix = b"/memfd:";
            let suffix = b" (deleted)";
            bytes[..prefix.len()].copy_from_slice(prefix);
            let end = prefix.len() + memory.name().len();
            bytes[prefix.len()..end].copy_from_slice(memory.name());
            bytes[end..end + suffix.len()].copy_from_slice(suffix);
            let length = (end + suffix.len()).min(capacity as usize);
            return out(output, &bytes[..length]).map(|_| length as u64);
        }
        #[cfg(feature = "art-runtime")]
        let task_path = match opened.target() {
            Target::Node(Node { inode, .. }) | Target::Snapshot { inode, .. } => {
                bndroid_kernel::linux_proc::task::Entry::decode(inode)
                    .map(|e| e.path())
                    .transpose()?
            }
            _ => None,
        };
        let path = match opened.target() {
            Target::Local { kind, inode } => {
                let prefix = if kind == bndroid_kernel::linux_poll::LocalKind::Pipe {
                    "pipe"
                } else {
                    "socket"
                };
                let link = alloc::format!("{prefix}:[{inode}]");
                let length = link.len().min(capacity as usize);
                return out(output, &link.as_bytes()[..length]).map(|_| length as u64);
            }
            #[cfg(feature = "apk-runtime")]
            Target::Inotify => {
                let name = b"anon_inode:inotify";
                let length = name.len().min(capacity as usize);
                return out(output, &name[..length]).map(|_| length as u64);
            }
            Target::EventFd | Target::TimerFd | Target::Epoll => {
                let name: &[u8] = if matches!(opened.target(), Target::EventFd) {
                    b"anon_inode:[eventfd]"
                } else if matches!(opened.target(), Target::TimerFd) {
                    b"anon_inode:[timerfd]"
                } else {
                    b"anon_inode:[eventpoll]"
                };
                let length = name.len().min(capacity as usize);
                return out(output, &name[..length]).map(|_| length as u64);
            }
            Target::Node(node) => node.path,
            Target::Snapshot { path, .. } => path,
            Target::Binder(domain) => &domain.path()[1..],
            _ => return Err(2),
        };
        #[cfg(feature = "art-runtime")]
        let path = task_path.as_deref().unwrap_or(path);
        let mut absolute = [0; PATH_MAX + 1];
        absolute[0] = b'/';
        absolute[1..1 + path.len()].copy_from_slice(path.as_bytes());
        let length = (path.len() + 1).min(capacity as usize);
        return out(output, &absolute[..length]).map(|_| length as u64);
    }
    #[cfg(feature = "apk-runtime")]
    if let Some(length) = private::readlink(dir, value, output, capacity)? {
        return Ok(length);
    }
    let node = node(dir, value, false)?;
    if node.kind != Kind::Symlink {
        return Err(EINVAL);
    }
    let length = node.data.len().min(capacity as usize);
    out(output, &node.data[..length]).map(|_| length as u64)
}
fn mmap_file(args: [u64; 6]) -> Result<u64, i64> {
    let opened = file(args[4])?;
    if !opened.readable() {
        return Err(13);
    }
    #[cfg(feature = "apk-runtime")]
    if let Target::Private { directory, .. } = opened.target() {
        // Private aliases detach on a write fault. Neither type of
        // mapping may execute package-owned mutable data.
        if args[2] & 4 != 0 {
            return Err(13);
        }
        if directory {
            return Err(19);
        }
        let address = process::with_current_linux_address_space(|space| {
            space.linux_mmap_memory(args, &opened)
        })?;
        process::with_linux_files(|table| table.volume().record_mapping(args[3] & 3 == 1));
        return Ok(address);
    }
    #[cfg(feature = "art-runtime")]
    if opened.binder().is_some() {
        return crate::linux_binder_driver::map(args, &opened);
    }
    #[cfg(feature = "art-runtime")]
    if opened.memory().is_some() {
        return process::with_current_linux_address_space(|space| {
            if matches!(opened.target(), Target::Properties { .. }) {
                return space.linux_mmap_binder(args, &opened, "/dev/__properties__");
            }
            space.linux_mmap_memory(args, &opened)
        });
    }
    let Target::Node(node) = opened.target() else {
        return Err(19);
    };
    if node.kind != Kind::File {
        return Err(19);
    }
    if args[2] & 4 != 0 && node.mode & 0o111 == 0 {
        return Err(13);
    }
    process::with_current_linux_address_space(|space| space.linux_mmap_file(args, node))
}
