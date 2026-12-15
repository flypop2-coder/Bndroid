//! Filesystem contract visible to a dynamically linked program.
use core::{mem::MaybeUninit, ptr::null_mut};
use libc::*;
pub const DATA: *const c_char = c"/system/etc/runtime-data".as_ptr();
const LINK: *const c_char = c"/system/etc/runtime-link".as_ptr();
const SIZE: usize = 8192;

fn mappings(fd: i32) {
    // SAFETY: check mapping results before use, access only readable pages,
    // and let the negative EOF case issue its own faulting instruction.
    unsafe {
        let mapped = mmap(null_mut(), SIZE, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
        check!(mapped != MAP_FAILED);
        let view = mapped.cast::<u8>();
        check!(
            view.cast::<[u8; 4]>().read_unaligned() == *b"BNDR"
                && view.add(SIZE - 1).read_volatile() == 0x5a
        );
        view.write_volatile(0xff);
        let mut bytes = [0u8; 4];
        check!(pread(fd, bytes.as_mut_ptr().cast(), 4, 0) == 4 && bytes == *b"BNDR");
        check!(mprotect(mapped, SIZE, PROT_READ) == 0 && munmap(mapped, SIZE) == 0);
        check!(mmap(null_mut(), 4096, PROT_WRITE | PROT_EXEC, MAP_PRIVATE, fd, 0) == MAP_FAILED);
        check!(mmap(null_mut(), 4096, PROT_READ, MAP_PRIVATE, fd, 1) == MAP_FAILED);
        let reserved = mmap(null_mut(), SIZE + 4096, PROT_NONE, MAP_PRIVATE, fd, 0);
        check!(reserved != MAP_FAILED);
        check!(mprotect(reserved, SIZE + 4096, PROT_READ) == 0);
        let view = reserved.cast::<u8>();
        check!(view.read_volatile() == b'B' && view.add(SIZE - 1).read_volatile() == 0x5a);
        if cfg!(feature = "eof-fault") {
            let address = view.add(SIZE);
            crate::dprintf(1, c"DYNAMIC_EOF_FAULT_ARMED address=%p\n".as_ptr(), address);
            core::arch::asm!("ldrb wzr, [{}]",in(reg) address,options(nostack));
            crate::say(c"DYNAMIC_EOF_FAULT_MISSED");
            exit(2);
        }
        check!(munmap(reserved, SIZE + 4096) == 0);
    }
}

fn links_and_limits() {
    // SAFETY: stat and readlink use live output storage, all paths are
    // NUL-terminated and no open flags require a mode argument.
    unsafe {
        check!(open(DATA, O_WRONLY) == -1 && *__errno() == EROFS);
        check!(
            open(c"/system/etc/runtime-data/child".as_ptr(), O_RDONLY) == -1
                && *__errno() == ENOTDIR
        );
        check!(
            open(c"/missing/../system/etc/runtime-data".as_ptr(), O_RDONLY) == -1
                && *__errno() == ENOENT
        );
        let mut info = MaybeUninit::<stat>::uninit();
        check!(
            stat(LINK, info.as_mut_ptr()) == 0
                && info.assume_init_ref().st_mode & S_IFMT == S_IFREG
        );
        check!(
            lstat(LINK, info.as_mut_ptr()) == 0
                && info.assume_init_ref().st_mode & S_IFMT == S_IFLNK
        );
        let mut bytes = [0u8; 16];
        check!(
            readlink(LINK, bytes.as_mut_ptr().cast(), bytes.len()) == 12
                && &bytes[..12] == b"runtime-data"
        );
        check!(open(LINK, O_RDONLY | O_NOFOLLOW) == -1 && *__errno() == ELOOP);
        // Keep one descriptor through exit so process reaping must release it.
        check!(open(DATA, O_RDONLY) >= 3);
        let mut descriptors = [-1; 60];
        for slot in &mut descriptors {
            *slot = open(DATA, O_RDONLY);
            check!(*slot >= 3);
        }
        check!(open(DATA, O_RDONLY) == -1 && *__errno() == EMFILE);
        for fd in descriptors {
            check!(close(fd) == 0);
        }
    }
}
pub fn run() {
    // SAFETY: the invalid address is only passed across the syscall boundary.
    // Other buffers are live until the synchronous operations have returned.
    unsafe {
        let directory = open(c"/system/etc".as_ptr(), O_RDONLY | O_DIRECTORY | O_CLOEXEC);
        check!(directory >= 3);
        let fd = openat(directory, c"runtime-data".as_ptr(), O_RDONLY | O_CLOEXEC);
        check!(fd >= 3);
        let mut info = MaybeUninit::<stat>::uninit();
        check!(fstat(fd, info.as_mut_ptr()) == 0);
        let info = info.assume_init();
        check!(info.st_mode & S_IFMT == S_IFREG && info.st_size == SIZE as i64);
        check!(fcntl(fd, F_GETFD) == FD_CLOEXEC);
        let copy = dup(fd);
        check!(copy >= 3 && fcntl(copy, F_GETFD) == 0);
        let mut bytes = [0u8; 4];
        check!(read(fd, bytes.as_mut_ptr().cast(), 4) == 4 && bytes == *b"BNDR");
        check!(lseek(copy, 0, SEEK_CUR) == 4);
        check!(pread(copy, bytes.as_mut_ptr().cast(), 4, 0) == 4 && bytes == *b"BNDR");
        check!(lseek(fd, 0, SEEK_CUR) == 4);
        let forbidden = 0x40080000usize as *mut c_void;
        check!(read(fd, forbidden, 1) == -1 && *__errno() == EFAULT);
        check!(lseek(fd, 0, SEEK_CUR) == 4);
        check!(fstat(fd, forbidden.cast()) == -1 && *__errno() == EFAULT);
        check!(
            lseek(fd, SIZE as i64, SEEK_SET) == SIZE as i64
                && read(fd, bytes.as_mut_ptr().cast(), 1) == 0
        );
        check!(close(copy) == 0);
        mappings(fd);
        check!(close(fd) == 0 && close(directory) == 0);
    }
    links_and_limits();
}
