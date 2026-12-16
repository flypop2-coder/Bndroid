//! Android session volume syscall adapters. Do not hold a mutable process
//! table reference while resolving another descriptor or copying user bytes.
use super::{
    AT_FDCWD, EBADF, EINVAL, FileRef, O_PATH, PATH_MAX, Path, Target, file, input, name, out, path,
    process, runtime,
};
use crate::arch::aarch64::mmu::UserAddressSpace;
use bndroid_kernel::linux_private::{MAX_BYTES, MAX_ENTRIES, Stat};

pub fn now() -> u64 {
    runtime::event_clock_times().1 as u64
}

pub fn route(dir: u64, name: &str) -> Result<Option<Path>, i64> {
    resolve(dir, name, true)
}
pub fn resolve(dir: u64, name: &str, follow: bool) -> Result<Option<Path>, i64> {
    // Keep the ordinary linker/framework lookup path cheap. Only a relative
    // path or an alias may need a descriptor lookup or normalization.
    if name.starts_with('/')
        && !name.starts_with("/data/")
        && !name.starts_with("/storage/")
        && name != "/sdcard"
        && !name.starts_with("/sdcard/")
        && !name.starts_with("//")
        && !name.starts_with("/./")
    {
        return Ok(None);
    }
    let path = path(dir, name)?;
    if bndroid_kernel::linux_private::album_path(&path)?.is_some() {
        // The read-only archive checks the calling profile after resolution.
        return Ok(None);
    }
    process::with_linux_files(|t| t.private.resolve(&path, follow))
}

fn owned(dir: u64, address: u64) -> Result<Path, i64> {
    let mut bytes = [0; PATH_MAX + 1];
    resolve(dir, name(address, &mut bytes)?, true)?.ok_or(30)
}
fn leaf(dir: u64, address: u64) -> Result<Path, i64> {
    let mut bytes = [0; PATH_MAX + 1];
    resolve(dir, name(address, &mut bytes)?, false)?.ok_or(30)
}
pub fn readlink(dir: u64, value: &str, output: u64, capacity: u64) -> Result<Option<u64>, i64> {
    let inode = if value.is_empty() {
        let f = file(dir)?;
        let Target::Private { inode, .. } = f.target() else {
            return Err(2);
        };
        inode
    } else if let Some(path) = resolve(dir, value, false)? {
        stat_path(&path)?.inode
    } else {
        return Ok(None);
    };
    let mut bytes = [0u8; PATH_MAX];
    let len = process::with_linux_files(|t| {
        t.private
            .readlink(inode, &mut bytes[..(capacity as usize).min(PATH_MAX)])
    })?;
    out(output, &bytes[..len])?;
    Ok(Some(len as u64))
}

pub fn watch(r: &[u64; 31]) -> Result<u64, i64> {
    use bndroid_kernel::linux_poll;
    if r[8] == 26 {
        let flags = r[0] as u32;
        let descriptor = FileRef::try_inotify(flags)?;
        return process::with_linux_files(|t| t.insert(descriptor, 0, flags & 0x80000 != 0));
    }
    let descriptor = file(r[0])?;
    if !matches!(descriptor.target(), Target::Inotify) {
        return Err(EINVAL);
    }
    let id = descriptor.poll().ok_or(EBADF)?.id;
    if r[8] == 28 {
        linux_poll::with(|hub| hub.remove_watch(id, r[1] as i32))?;
        return Ok(0);
    }
    let path = if r[2] & 0x0200_0000 != 0 {
        leaf(AT_FDCWD as u64, r[1])?
    } else {
        owned(AT_FDCWD as u64, r[1])?
    };
    let stat = stat_path(&path)?;
    if stat.mode & 0o400 == 0 {
        return Err(13);
    }
    let wd = linux_poll::with(|hub| hub.add_watch(id, stat.inode, stat.directory, r[2] as u32))?;
    Ok(wd as u64)
}

pub fn stat_path(path: &Path) -> Result<Stat, i64> {
    process::with_linux_files(|t| t.private.stat(path))
}

pub fn resize(inode: u64, length: u64) -> Result<u64, i64> {
    let stamp = now();
    #[cfg(feature = "apk-webview")]
    if process::linux_security_profile(None) == Some(2) {
        return process::resize_app_file(inode, length, stamp);
    }
    process::with_linux_private_files(|table, space| {
        table
            .private
            .resize(inode, length, stamp, |memory, length| {
                UserAddressSpace::linux_resize_memory_file(memory, length, core::iter::once(space))
            })
    })
}

pub fn open(path: &Path, flags: u32, mode: u32) -> Result<u64, i64> {
    let stamp = now();
    process::with_linux_private_files(|table, space| {
        table.open_private(path, flags, mode, stamp, |memory, length| {
            UserAddressSpace::linux_resize_memory_file(memory, length, core::iter::once(space))
        })
    })
}

pub fn lock(fd: u64, command: u64, address: u64) -> Result<u64, i64> {
    let opened = file(fd)?;
    let mut bytes = [0; 32];
    input(address, &mut bytes)?;
    process::with_linux_files(|t| t.private.record_lock(&opened, command, &mut bytes))?;
    if command == 5 {
        out(address, &bytes)?;
    }
    Ok(0)
}

fn inode(fd: u64) -> Result<u64, i64> {
    let opened = file(fd)?;
    if opened.flags() & O_PATH != 0 {
        return Err(EBADF);
    }
    match opened.target() {
        Target::Private { inode, .. } => Ok(inode),
        Target::Node(_) => Err(30),
        _ => Err(EINVAL),
    }
}

#[inline(never)]
pub fn modify(r: &[u64; 31]) -> Result<u64, i64> {
    let stamp = now();
    match r[8] {
        34 => {
            let path = leaf(r[0], r[1])?;
            process::with_linux_files(|t| {
                let mode = r[2] as u32 & !t.umask();
                t.private.mkdir(path, mode, stamp)
            })
        }
        35 => {
            if r[2] & !0x200 != 0 {
                return Err(EINVAL);
            }
            let path = leaf(r[0], r[1])?;
            process::with_linux_files(|t| t.private.unlink(&path, r[2] != 0, stamp))
        }
        36 => {
            let mut bytes = [0; PATH_MAX + 1];
            let text = name(r[0], &mut bytes)?;
            let path = leaf(r[1], r[2])?;
            process::with_linux_files(|t| t.private.symlink(path, text, stamp))
        }
        37 => {
            // This volume stores one name per inode. Report the filesystem
            // limitation after resolving both paths, allowing clients such
            // as fontconfig to use directory-based advisory locks.
            if r[4] & !(0x400 | 0x1000) != 0 {
                return Err(EINVAL);
            }
            let source = owned(r[0], r[1])?;
            if stat_path(&source)?.directory {
                return Err(1);
            }
            let dest = leaf(r[2], r[3])?;
            match stat_path(&dest) {
                Ok(_) => Err(17),
                Err(2) => Err(95),
                Err(error) => Err(error),
            }
        }
        38 | 276 => {
            let flags = if r[8] == 276 { r[4] } else { 0 };
            if flags & !1 != 0 {
                return Err(EINVAL);
            }
            let source = leaf(r[0], r[1])?;
            let dest = leaf(r[2], r[3])?;
            process::with_linux_files(|t| t.private.rename(&source, &dest, flags != 0, stamp))
        }
        45 => {
            let info = stat_path(&owned(AT_FDCWD as u64, r[0])?)?;
            if info.mode & 0o200 == 0 {
                return Err(13);
            }
            resize(info.inode, r[1])
        }
        47 => {
            // Mode zero extends the fully allocated memory file. Unsupported
            // allocation policies must not silently change its logical length.
            let opened = file(r[0])?;
            if !opened.writable() {
                return Err(EBADF);
            }
            if r[1] != 0 {
                return Err(95);
            }
            if (r[2] as i64) < 0 || (r[3] as i64) <= 0 {
                return Err(EINVAL);
            }
            let end = r[2].checked_add(r[3]).ok_or(27)?;
            let ino = inode(r[0])?;
            let size = opened.memory().ok_or(21)?.len();
            if end <= size {
                return Ok(0);
            }
            resize(ino, end)
        }
        52 | 53 => {
            let (ino, mode) = if r[8] == 52 {
                (inode(r[0])?, r[1])
            } else {
                (stat_path(&owned(r[0], r[1])?)?.inode, r[2])
            };
            process::with_linux_files(|t| t.private.chmod(ino, mode as u32))
        }
        54 | 55 => {
            let (uid, gid) = if r[8] == 55 {
                inode(r[0])?;
                (r[1], r[2])
            } else {
                if r[4] & !0x100 != 0 {
                    return Err(EINVAL);
                }
                let target = if r[4] & 0x100 == 0 {
                    owned(r[0], r[1])?
                } else {
                    leaf(r[0], r[1])?
                };
                stat_path(&target)?;
                (r[2], r[3])
            };
            let credentials = process::linux_current_credentials();
            if ![credentials.uid, u32::MAX].contains(&(uid as u32))
                || ![credentials.gid, u32::MAX].contains(&(gid as u32))
            {
                return Err(1);
            }
            Ok(0)
        }
        // All file data and namespace changes commit synchronously to the
        // temporary volume. No durable storage survives the guest.
        82 | 83 => inode(r[0]).map(|_| 0),
        _ => Err(38),
    }
}

pub fn directory(file: &FileRef, inode: u64, address: u64, count: u64) -> Result<u64, i64> {
    if !file.readable() {
        return Err(EBADF);
    }
    let (bytes, offset) = process::with_linux_files(|t| {
        t.private
            .list(inode, file.position() as usize, count.min(16384) as usize)
    })?;
    out(address, &bytes)?;
    file.set_position(offset as u64);
    Ok(bytes.len() as u64)
}

pub fn stat(info: Stat, address: u64) -> Result<u64, i64> {
    let mut bytes = [0; 128];
    let credentials = process::linux_current_credentials();
    let mode = info.mode
        | if info.directory {
            0o040000
        } else if info.symlink {
            0o120000
        } else {
            0o100000
        };
    bytes[..8].copy_from_slice(&3u64.to_le_bytes());
    bytes[8..16].copy_from_slice(&info.inode.to_le_bytes());
    bytes[16..20].copy_from_slice(&mode.to_le_bytes());
    bytes[20..24].copy_from_slice(&u32::from(info.linked).to_le_bytes());
    bytes[24..28].copy_from_slice(&credentials.uid.to_le_bytes());
    bytes[28..32].copy_from_slice(&credentials.gid.to_le_bytes());
    bytes[48..56].copy_from_slice(&info.length.to_le_bytes());
    bytes[56..60].copy_from_slice(&4096u32.to_le_bytes());
    bytes[64..72].copy_from_slice(&(info.length.div_ceil(4096) * 8).to_le_bytes());
    for at in [72, 88, 104] {
        bytes[at..at + 8].copy_from_slice(&(info.modified / 1_000_000_000).to_le_bytes());
        bytes[at + 8..at + 16].copy_from_slice(&(info.modified % 1_000_000_000).to_le_bytes());
    }
    out(address, &bytes).map(|_| 0)
}

pub fn statfs(output: u64) -> Result<u64, i64> {
    let mut bytes = [0; 120];
    let (blocks, slots) = process::with_linux_files(|t| t.private.available());
    for (offset, value) in [
        (0, 0x0102_1994_u64),
        (8, 4096),
        (16, MAX_BYTES / 4096),
        (24, blocks),
        (32, blocks),
        (40, MAX_ENTRIES as u64),
        (48, slots as u64),
        (56, 3),
        (64, 255),
        (72, 4096),
        (80, 2 | 4 | 8),
    ] {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }
    out(output, &bytes).map(|_| 0)
}
