//! Bionic process metadata, immutable mapping checks and Android log output.
use super::{INVALID, PAGE, RW, pages, remap};
use bndroid_abi_probes::{
    Fd,
    memory::{Mapping, read_at, status},
    rejected, report,
};
use libc::*;
use std::{fs, mem, ptr};

pub fn stat_fields() -> [u64; 53] {
    let text = fs::read_to_string("/proc/self/stat").unwrap();
    let (pid, rest) = text.split_once(' ').unwrap();
    assert_eq!(pid.parse::<u32>().unwrap(), std::process::id());
    // The comm field deliberately contains a closing parenthesis.
    let (_, tail) = rest.rsplit_once(") R ").unwrap();
    let mut result = [0u64; 53];
    let mut fields = tail.split_ascii_whitespace();
    for item in &mut result[4..] {
        *item = fields.next().unwrap().parse::<i128>().unwrap() as u64;
    }
    assert_eq!(result[4], 1);
    assert!(result[20] >= 1 && result[23] > 0 && result[24] > 0);
    result
}
fn stack(entry: usize) {
    let mut attr = mem::MaybeUninit::uninit();
    let mut base = ptr::null_mut();
    let mut size = 0;
    // SAFETY: Get the running thread's actual Bionic stack, confirm
    // the current frame lies above the guard before testing protection.
    unsafe {
        assert_eq!(pthread_getattr_np(pthread_self(), attr.as_mut_ptr()), 0);
        let mut attr = attr.assume_init();
        assert_eq!(pthread_attr_getstack(&attr, &mut base, &mut size), 0);
        let low = base as usize;
        assert!((low..low + size).contains(&entry));
        assert!((low + PAGE..low + size).contains(&((&raw const attr) as usize)));
        assert_eq!(pthread_attr_destroy(&mut attr), 0);
        assert_eq!(mprotect(base, PAGE, PROT_NONE), 0);
        rejected!(getrandom(base, 1, 0), EFAULT);
        let maps = fs::read_to_string("/proc/self/maps").unwrap();
        let mut guard = false;
        for line in maps.lines() {
            let mut parts = line.split_ascii_whitespace();
            let (lo, hi) = parts.next().unwrap().split_once('-').unwrap();
            let (lo, hi) = (
                usize::from_str_radix(lo, 16).unwrap(),
                usize::from_str_radix(hi, 16).unwrap(),
            );
            let perms = parts.next().unwrap();
            assert!(lo < hi && !(lo..hi).contains(&INVALID));
            guard |= lo == low && hi == lo + PAGE && perms == "---p";
        }
        assert!(guard);
        assert_eq!(mprotect(base, PAGE, RW), 0);
        assert_eq!(getrandom(base, 1, 0), 1);
    }
}
fn descriptors() {
    let command = Fd::open(c"/proc/self/cmdline", O_RDONLY | O_CLOEXEC);
    let expected = b"/apex/com.android.runtime/bin/linker64\0/system/bin/art-memory-probe\0";
    let mut actual = [0u8; 128];
    // SAFETY: read only into the live stack buffers, with their exact limits.
    unsafe {
        assert_eq!(
            read(command.raw(), actual.as_mut_ptr().cast(), actual.len()),
            expected.len() as isize
        );
        assert_eq!(&actual[..expected.len()], expected);
        assert_eq!(read(command.raw(), actual.as_mut_ptr().cast(), 1), 0);
        drop(command);
        let stat = Fd::open(c"/proc/self/stat", O_RDONLY | O_CLOEXEC);
        let duplicate = stat.duplicate();
        let mut bytes = [0u8; 17];
        assert_eq!(read(stat.raw(), bytes.as_mut_ptr().cast(), 17), 17);
        assert_eq!(lseek(duplicate.raw(), 0, SEEK_CUR), 17);
        assert_eq!(read_at::<17>(&duplicate, 0), bytes);
        drop(stat);
        assert_eq!(lseek(duplicate.raw(), 0, SEEK_SET), 0);
        assert_eq!(read(duplicate.raw(), actual.as_mut_ptr().cast(), 17), 17);
        assert_eq!(&actual[..17], &bytes);
        let info = status(&duplicate);
        assert_eq!((info.st_mode & S_IFMT, info.st_size), (S_IFREG, 0));
        drop(duplicate);
        rejected!(open(c"/proc/self/stat".as_ptr(), O_WRONLY), EROFS);
        rejected!(open(c"/proc/self/stat".as_ptr(), O_DIRECTORY), ENOTDIR);
    }
}
fn jar() {
    let jar = Fd::open(c"/apex/com.android.art/javalib/core-oj.jar", O_RDONLY);
    let mut window = vec![0u8; 65557];
    // SAFETY: one checked heap buffer. The last call uses a recently
    // unmapped range only as a numeric argument to madvise.
    unsafe {
        assert_eq!(
            pread(jar.raw(), window.as_mut_ptr().cast(), window.len(), 0),
            65557
        );
        assert_eq!(&window[..2], b"PK");
        let shared = Mapping::new(&jar, 2 * PAGE, PROT_READ, MAP_SHARED, PAGE as i64);
        let start = shared.at(0).cast();
        let first = shared.byte(0);
        for advice in MADV_NORMAL..=MADV_WILLNEED {
            assert_eq!(madvise(start, 2 * PAGE, advice), 0);
            assert_eq!(shared.byte(0), first);
        }
        rejected!(madvise(shared.at(1).cast(), PAGE, MADV_RANDOM), EINVAL);
        rejected!(mprotect(start, PAGE, RW), EACCES);
        drop((shared, jar));
        rejected!(madvise(start, 2 * PAGE, MADV_RANDOM), ENOMEM);
    }
}
fn log_socket() {
    // SAFETY: local socket only. Each option's explicit size corresponds
    // to its buffer. Both destination paths fit in sun_path with NUL.
    unsafe {
        let socket = Fd::take(socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0));
        let fd = socket.raw();
        assert_ne!(socket.flags(F_GETFD) & FD_CLOEXEC, 0);
        let mut option = 0i32;
        let mut len = size_of::<i32>() as socklen_t;
        for (key, expected) in [(SO_TYPE, SOCK_DGRAM), (SO_DOMAIN, AF_UNIX)] {
            assert_eq!(
                getsockopt(fd, SOL_SOCKET, key, (&raw mut option).cast(), &mut len),
                0
            );
            assert_eq!(len as usize, size_of::<i32>());
            assert_eq!(option, expected);
        }
        let mut timeout = timeval {
            tv_sec: 1,
            tv_usec: 250_000,
        };
        let mut actual: timeval = mem::zeroed();
        let mut size = size_of::<timeval>() as socklen_t;
        assert_eq!(
            setsockopt(
                fd,
                SOL_SOCKET,
                SO_SNDTIMEO,
                (&raw const timeout).cast(),
                size
            ),
            0
        );
        assert_eq!(
            getsockopt(
                fd,
                SOL_SOCKET,
                SO_SNDTIMEO,
                (&raw mut actual).cast(),
                &mut size
            ),
            0
        );
        assert_eq!(size as usize, size_of::<timeval>());
        assert_eq!((actual.tv_sec, actual.tv_usec), (1, 250_000));
        timeout.tv_usec = 1_000_000;
        rejected!(
            setsockopt(
                fd,
                SOL_SOCKET,
                SO_RCVTIMEO,
                (&raw const timeout).cast(),
                size
            ),
            EDOM
        );
        rejected!(
            getsockopt(
                STDOUT_FILENO,
                SOL_SOCKET,
                SO_TYPE,
                (&raw mut option).cast(),
                &mut len
            ),
            ENOTSOCK
        );
        rejected!(shutdown(fd, 3), EINVAL);
        for (path, exists) in [(c"/dev/socket/absent", false), (c"/dev/socket/logdw", true)] {
            let mut address: sockaddr_un = mem::zeroed();
            address.sun_family = AF_UNIX as sa_family_t;
            let bytes = path.to_bytes_with_nul();
            assert!(bytes.len() <= address.sun_path.len());
            ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                address.sun_path.as_mut_ptr().cast(),
                bytes.len(),
            );
            let rc = connect(
                fd,
                (&raw const address).cast(),
                size_of::<sockaddr_un>() as socklen_t,
            );
            if exists {
                assert_eq!(rc, 0);
            } else {
                rejected!(rc, ENOENT);
            }
        }
        let fields: [&[u8]; 4] = [
            &[0; 11],
            &[4],
            b"bndroid-probe\0",
            b"PROC_LOG_TRANSPORT_OK\0",
        ];
        let iov = fields.map(|s| iovec {
            iov_base: s.as_ptr().cast_mut().cast(),
            iov_len: s.len(),
        });
        let alias = socket.duplicate();
        assert_eq!(shutdown(fd, SHUT_RD), 0);
        assert_eq!(
            writev(alias.raw(), iov.as_ptr(), 4),
            fields.iter().map(|f| f.len() as isize).sum::<isize>()
        );
        assert_eq!(shutdown(fd, SHUT_WR), 0);
        drop(socket);
        rejected!(writev(alias.raw(), iov.as_ptr(), 4), EPIPE);
    }
}
pub fn check() {
    // SAFETY: PR_SET_NAME copies a bounded, terminated string.
    assert_eq!(
        unsafe { prctl(PR_SET_NAME, c"proc ) test".as_ptr(), 0, 0, 0) },
        0
    );
    let before = stat_fields();
    pages::busy(CLOCK_MONOTONIC, 100_000_000);
    let after = stat_fields();
    assert!(after[14] + after[15] > before[14] + before[15]);
    assert_eq!(after[22], before[22]);
    stack(before[28] as usize);
    descriptors();
    jar();
    remap::movable();
    log_socket();
    report(
        "ART_PROC_OK stack=1 maps=1 counters=1 snapshots=1 large_read=1 shared_ro=1 mremap=1 log=1",
    );
}
