//! POSIX descriptor lifetime and shared open-description offsets. The runtime
//! serializes operations in its IRQ-masked process domain; references survive
//! dup/close and are released automatically when the owning table is dropped.
use crate::linux_fs::{Kind, Node};
use crate::linux_proc::Snapshot;
use alloc::alloc::{alloc, dealloc};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::{
    alloc::Layout,
    ptr::NonNull,
    sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence},
};

// app_process's linker keeps hundreds of dependency files open while building
// its load group. Smaller personalities retain the original descriptor bound.
pub const CAPACITY: usize = if cfg!(feature = "framework-runtime") {
    512
} else {
    64
};
#[cfg(feature = "apk-runtime")]
pub(crate) mod flock;
pub const EBADF: i64 = 9;
pub const ENOMEM: i64 = 12;
pub const EINVAL: i64 = 22;
pub const EMFILE: i64 = 24;
pub const ESPIPE: i64 = 29;
static LIVE_DESCRIPTIONS: AtomicUsize = AtomicUsize::new(0);

// Charge retained capacity once per open description, including the compact
// smaps index. A dup/fork shares the charge until the last close.
static SNAPSHOT_BYTES: AtomicUsize = AtomicUsize::new(0);
const SNAPSHOT_BUDGET: usize = if crate::memory::LARGE_GUEST {
    8 << 20
} else if cfg!(feature = "framework-runtime") {
    2 << 20
} else {
    512 << 10
};
struct ChargedSnapshot(Snapshot);
impl ChargedSnapshot {
    fn new(snapshot: Snapshot) -> Result<Self, i64> {
        SNAPSHOT_BYTES
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_add(snapshot.capacity())
                    .filter(|&total| total <= SNAPSHOT_BUDGET)
            })
            .map_err(|_| ENOMEM)?;
        Ok(Self(snapshot))
    }
}
impl Drop for ChargedSnapshot {
    fn drop(&mut self) {
        SNAPSHOT_BYTES.fetch_sub(self.0.capacity(), Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Target {
    Null,
    Console,
    Random,
    Node(Node<'static>),
    Snapshot {
        path: &'static str,
        inode: u64,
    },
    UnixDatagram,
    Local {
        kind: crate::linux_poll::LocalKind,
        inode: u64,
    },
    Memory {
        inode: u64,
        length: u64,
    },
    #[cfg(feature = "apk-runtime")]
    Private {
        inode: u64,
        directory: bool,
    },
    Binder(crate::linux_binder::Domain),
    EventFd,
    TimerFd,
    #[cfg(feature = "apk-runtime")]
    Inotify,
    Epoll,
    Control(crate::linux_control::Kind),
    Properties {
        inode: u64,
        length: u64,
    },
}

struct Description {
    strong: AtomicUsize,
    position: AtomicU64,
    flags: AtomicU32,
    target: Target,
    snapshot: Option<ChargedSnapshot>,
    registered_service: AtomicBool,
    socket_shutdown: AtomicU32,
    socket_timeouts_us: [AtomicU64; 2],
    memory: Option<crate::linux_memfd::MemoryFile>,
    native_backing: Option<FileRef>,
    #[cfg(feature = "apk-runtime")]
    flock: AtomicU32,
    binder: Option<BinderFile>,
    poll: Option<PollFile>,
    control: Option<Box<crate::linux_control::Control>>,
}
pub struct PollFile {
    pub id: u64,
}
impl Drop for PollFile {
    fn drop(&mut self) {
        crate::linux_poll::with(|hub| hub.close(self.id));
    }
}
pub struct BinderFile {
    pub id: u64,
    pub backing: FileRef,
}
impl Drop for BinderFile {
    fn drop(&mut self) {
        crate::linux_binder::with(|router| router.close(self.id));
    }
}
pub struct FileRef(NonNull<Description>);
// Descriptions contain immutable bytes, atomic shared descriptor state, or a
// memory file with serialized metadata access and runtime-owned mapped pages.
unsafe impl Send for FileRef {}
unsafe impl Sync for FileRef {}
impl FileRef {
    pub fn same_description(&self, other: &Self) -> bool {
        self.0 == other.0
    }
    pub fn try_new(target: Target, flags: u32) -> Result<Self, i64> {
        Self::create(target, flags, None, None, None, None)
    }
    pub fn try_snapshot(
        path: &'static str,
        inode: u64,
        flags: u32,
        bytes: impl Into<Snapshot>,
    ) -> Result<Self, i64> {
        Self::create(
            Target::Snapshot { path, inode },
            flags,
            Some(ChargedSnapshot::new(bytes.into())?),
            None,
            None,
            None,
        )
    }
    pub fn try_memory(name: &[u8], flags: u32) -> Result<Self, i64> {
        let memory = crate::linux_memfd::MemoryFile::new(name, flags)?;
        Self::create(
            Target::Memory {
                inode: memory.inode(),
                length: 0,
            },
            2 | 0x20000,
            None,
            Some(memory),
            None,
            None,
        )
    }
    #[cfg(feature = "apk-runtime")]
    pub(crate) fn private_view(&self, directory: bool, flags: u32) -> Result<Self, i64> {
        let inode = self.memory().ok_or(EINVAL)?.inode();
        let view = Self::try_new(Target::Private { inode, directory }, flags)?;
        // This description has not been published yet. Each open owns its
        // offset, while all views retain the same file across rename/unlink.
        unsafe {
            (*view.0.as_ptr()).native_backing = Some(self.clone());
        }
        Ok(view)
    }
    /// Keep only an unlinked file's backing, never a private pathname or
    /// directory. The owning volume still accounts for all scratch writes.
    #[cfg(feature = "apk-webview")]
    pub(crate) fn unnamed_view(&self) -> Result<Self, i64> {
        if !self.readable()
            || !matches!(
                self.target(),
                Target::Private {
                    directory: false,
                    ..
                }
            )
        {
            return Err(13);
        }
        let backing = self.inner().native_backing.as_ref().ok_or(13)?;
        let memory = backing.memory().ok_or(13)?;
        let view = Self::try_new(
            Target::Memory {
                inode: memory.inode(),
                length: memory.len(),
            },
            self.flags() & (3 | 0x400 | 0x800 | 0x20000),
        )?;
        view.set_position(self.position());
        // Unpublished view. Only the backing is retained.
        unsafe {
            (*view.0.as_ptr()).native_backing = Some(backing.clone());
        }
        Ok(view)
    }
    #[cfg(feature = "apk-webview")]
    pub fn scratch_inode(&self) -> Option<u64> {
        match self.inner().target {
            Target::Memory { inode, .. } if self.inner().native_backing.is_some() => Some(inode),
            _ => None,
        }
    }
    #[cfg(feature = "apk-runtime")]
    pub(crate) fn only_reference(&self) -> bool {
        self.inner().strong.load(Ordering::Acquire) == 1
    }
    /// Hold only the sealed backing. Each receiver open gets a fresh
    /// description, independent of the sender's position and status flags.
    #[cfg(feature = "apk-pair")]
    pub fn shared_document(&self) -> Result<Self, i64> {
        use crate::linux_memfd::{SEAL_GROW, SEAL_SEAL, SEAL_SHRINK, SEAL_WRITE};
        let memory = self.inner().memory.as_ref().ok_or(13)?;
        let required = SEAL_WRITE | SEAL_GROW | SEAL_SHRINK | SEAL_SEAL;
        if !matches!(self.inner().target, Target::Memory { .. })
            || memory.name() != b"bndroid-share"
            || memory.seals() & required != required
            || !(1..=6 * 1024 * 1024).contains(&memory.len())
        {
            return Err(13);
        }
        let view = Self::try_new(self.target(), 0)?;
        // This new description is unpublished until the backing is retained.
        unsafe {
            (*view.0.as_ptr()).native_backing = Some(self.clone());
        }
        Ok(view)
    }
    pub fn try_properties() -> Result<Self, i64> {
        let memory = crate::linux_memfd::MemoryFile::new(b"native-properties", 0)?;
        Self::create(
            Target::Properties {
                inode: memory.inode(),
                length: 0,
            },
            0,
            None,
            Some(memory),
            None,
            None,
        )
    }
    pub fn property_view(&self, flags: u32) -> Result<Self, i64> {
        if !matches!(self.target(), Target::Properties { .. }) || flags & 3 != 0 {
            return Err(13);
        }
        let file = Self::try_new(self.target(), flags)?;
        // A fresh, unpublished description; the shared bytes have one owner.
        unsafe {
            (*file.0.as_ptr()).native_backing = Some(self.clone());
        }
        Ok(file)
    }
    pub fn try_binder(
        owner: crate::linux_binder::Identity,
        domain: crate::linux_binder::Domain,
        flags: u32,
    ) -> Result<Self, i64> {
        let backing = Self::try_memory(b"binder-receive", 0)?;
        let id = crate::linux_binder::with(|router| router.open_in(owner, domain))?;
        let binder = BinderFile { id, backing };
        let poll = crate::linux_poll::with(|h| h.external(id))?;
        Self::create(
            Target::Binder(domain),
            flags,
            None,
            None,
            Some(binder),
            Some(PollFile { id: poll }),
        )
    }
    #[cfg(feature = "apk-runtime")]
    pub fn try_unix_stream(owner: u64, flags: u32) -> Result<Self, i64> {
        if flags & !(0x800 | 0x80000) != 0 {
            return Err(EINVAL);
        }
        let id = crate::linux_poll::with(|h| h.unix_stream(owner))?;
        Self::named_description(id, flags)
    }
    // Preserve the open description across dup. A stream can connect
    // either to a private abstract endpoint or a registered OS service.
    #[cfg(feature = "apk-runtime")]
    fn named_description(id: u64, flags: u32) -> Result<Self, i64> {
        Self::create(
            Target::Control(crate::linux_control::Kind::Property),
            2 | (flags & 0x800),
            None,
            None,
            None,
            Some(PollFile { id }),
        )
    }
    #[cfg(feature = "apk-runtime")]
    pub fn is_named_stream(&self) -> bool {
        matches!(
            self.inner().target,
            Target::Control(crate::linux_control::Kind::Property)
        ) && self.inner().poll.is_some()
    }
    #[cfg(feature = "apk-runtime")]
    pub fn uses_unix_hub(&self) -> bool {
        self.is_named_stream() && !self.inner().registered_service.load(Ordering::Acquire)
    }
    #[cfg(feature = "apk-runtime")]
    pub fn accept_unix(&self, flags: u32) -> Result<Option<Self>, i64> {
        if !self.uses_unix_hub() {
            return Err(88);
        }
        if flags & !(0x800 | 0x80000) != 0 {
            return Err(EINVAL);
        }
        let listener = self.poll().ok_or(EBADF)?.id;
        let Some(id) = crate::linux_poll::with(|h| h.unix_accept(listener))? else {
            return Ok(None);
        };
        Self::named_description(id, flags).map(Some)
    }
    #[cfg(feature = "apk-runtime")]
    pub fn connect_service(&self, stream: crate::linux_control::Stream) -> Result<u64, i64> {
        if !self.uses_unix_hub() {
            return Err(106);
        }
        let id = self.poll().ok_or(EBADF)?.id;
        if !crate::linux_poll::with(|h| h.unix_idle(id))? {
            return Err(106);
        }
        self.control().with(|state| {
            if state.stream.is_some() {
                return Err(106);
            }
            state.stream = Some(stream);
            self.inner()
                .registered_service
                .store(true, Ordering::Release);
            Ok(0)
        })
    }
    #[cfg(feature = "apk-runtime")]
    pub fn try_tcp(owner: u64, domain: u16, flags: u32) -> Result<Self, i64> {
        if flags & !(0x800 | 0x80000) != 0 {
            return Err(EINVAL);
        }
        let id = crate::linux_poll::with(|h| h.tcp(owner, domain))?;
        Self::tcp_description(id, flags)
    }
    #[cfg(feature = "apk-runtime")]
    pub fn accept_tcp(&self, flags: u32) -> Result<Option<Self>, i64> {
        if !self.is_tcp() {
            return Err(88);
        }
        if flags & !(0x800 | 0x80000) != 0 {
            return Err(EINVAL);
        }
        let listener = self.poll().ok_or(EBADF)?.id;
        let Some(id) = crate::linux_poll::with(|h| h.tcp_accept(listener))? else {
            return Ok(None);
        };
        Self::tcp_description(id, flags).map(Some)
    }
    #[cfg(feature = "apk-runtime")]
    fn tcp_description(id: u64, flags: u32) -> Result<Self, i64> {
        Self::create(
            Target::Local {
                kind: crate::linux_poll::LocalKind::Tcp,
                inode: id,
            },
            2 | (flags & 0x800),
            None,
            None,
            None,
            Some(PollFile { id }),
        )
    }
    #[cfg(feature = "apk-runtime")]
    pub fn is_tcp(&self) -> bool {
        matches!(
            self.target(),
            Target::Local {
                kind: crate::linux_poll::LocalKind::Tcp,
                ..
            }
        )
    }
    pub fn try_local_pair(
        kind: crate::linux_poll::LocalKind,
        flags: u32,
    ) -> Result<[Self; 2], i64> {
        if flags & !(0x800 | 0x80000) != 0 {
            return Err(EINVAL);
        }
        let ids = crate::linux_poll::with(|h| h.local_pair(kind))?;
        // Wrap both ends before allocating either description. Allocation
        // failure must close both hub objects, including the uninstalled end.
        let [a, b] = ids.map(|id| PollFile { id });
        let create = |end: PollFile, side| {
            let pipe = kind == crate::linux_poll::LocalKind::Pipe;
            let inode = if pipe { ids[0] } else { end.id };
            Self::create(
                Target::Local { kind, inode },
                (flags & 0x800) | if pipe { side } else { 2 },
                None,
                None,
                None,
                Some(end),
            )
        };
        Ok([create(a, 0)?, create(b, 1)?])
    }
    #[cfg(feature = "apk-runtime")]
    pub fn try_inotify(flags: u32) -> Result<Self, i64> {
        if flags & !(0x800 | 0x80000) != 0 {
            return Err(EINVAL);
        }
        let id = crate::linux_poll::with(|h| h.inotify())?;
        Self::create(
            Target::Inotify,
            flags & 0x800,
            None,
            None,
            None,
            Some(PollFile { id }),
        )
    }
    pub fn try_eventfd(value: u32, flags: u32) -> Result<Self, i64> {
        if flags & !(1 | 0x800 | 0x80000) != 0 {
            return Err(EINVAL);
        }
        let id = crate::linux_poll::with(|h| h.eventfd(value, flags & 1 != 0))?;
        Self::create(
            Target::EventFd,
            2 | (flags & 0x800),
            None,
            None,
            None,
            Some(PollFile { id }),
        )
    }
    pub fn try_epoll(flags: u32) -> Result<Self, i64> {
        if flags & !0x80000 != 0 {
            return Err(EINVAL);
        }
        let id = crate::linux_poll::with(|h| h.epoll())?;
        Self::create(Target::Epoll, 2, None, None, None, Some(PollFile { id }))
    }
    pub fn try_timerfd(clock: u32, flags: u32) -> Result<Self, i64> {
        if flags & !(0x800 | 0x80000) != 0 {
            return Err(EINVAL);
        }
        let id = crate::linux_poll::with(|h| h.timerfd(clock))?;
        Self::create(
            Target::TimerFd,
            2 | (flags & 0x800),
            None,
            None,
            None,
            Some(PollFile { id }),
        )
    }
    fn create(
        target: Target,
        flags: u32,
        snapshot: Option<ChargedSnapshot>,
        memory: Option<crate::linux_memfd::MemoryFile>,
        binder: Option<BinderFile>,
        poll: Option<PollFile>,
    ) -> Result<Self, i64> {
        // Most runtime descriptors are immutable ELF/JAR files. Allocate the
        // exchange state only for endpoints that actually use it.
        let control = if matches!(target, Target::Control(_)) {
            let p = NonNull::new(
                unsafe { alloc(Layout::new::<crate::linux_control::Control>()) }
                    .cast::<crate::linux_control::Control>(),
            )
            .ok_or(ENOMEM)?;
            unsafe {
                p.as_ptr().write(crate::linux_control::Control::default());
                Some(Box::from_raw(p.as_ptr()))
            }
        } else {
            None
        };
        let pointer =
            NonNull::new(unsafe { alloc(Layout::new::<Description>()) }.cast::<Description>())
                .ok_or(ENOMEM)?;
        unsafe {
            pointer.as_ptr().write(Description {
                strong: AtomicUsize::new(1),
                position: AtomicU64::new(0),
                flags: AtomicU32::new(flags),
                target,
                snapshot,
                registered_service: AtomicBool::new(false),
                socket_shutdown: AtomicU32::new(0),
                socket_timeouts_us: [const { AtomicU64::new(0) }; 2],
                memory,
                native_backing: None,
                #[cfg(feature = "apk-runtime")]
                flock: AtomicU32::new(0),
                binder,
                poll,
                control,
            });
        }
        LIVE_DESCRIPTIONS.fetch_add(1, Ordering::Relaxed);
        Ok(Self(pointer))
    }
    fn inner(&self) -> &Description {
        unsafe { self.0.as_ref() }
    }
    pub fn target(&self) -> Target {
        #[cfg(feature = "apk-runtime")]
        if self.uses_unix_hub() {
            return Target::Local {
                kind: crate::linux_poll::LocalKind::Stream,
                inode: self.inner().poll.as_ref().unwrap().id,
            };
        }
        #[cfg(feature = "apk-runtime")]
        if matches!(self.inner().target, Target::Private { .. }) {
            return self.inner().target;
        }
        if let Target::Properties { .. } = self.inner().target {
            let memory = self.memory().unwrap();
            return Target::Properties {
                inode: memory.inode(),
                length: memory.len(),
            };
        }
        match self.memory() {
            Some(memory) => Target::Memory {
                inode: memory.inode(),
                length: memory.len(),
            },
            None => self.inner().target,
        }
    }
    pub fn memory(&self) -> Option<&crate::linux_memfd::MemoryFile> {
        #[cfg(feature = "apk-runtime")]
        if matches!(
            self.inner().target,
            Target::Private {
                directory: true,
                ..
            }
        ) {
            return None;
        }
        self.inner()
            .memory
            .as_ref()
            .or_else(|| self.inner().native_backing.as_ref().and_then(Self::memory))
    }
    pub fn binder(&self) -> Option<&BinderFile> {
        self.inner().binder.as_ref()
    }
    pub fn poll(&self) -> Option<&PollFile> {
        #[cfg(feature = "apk-runtime")]
        if self.is_named_stream() && !self.uses_unix_hub() {
            return None;
        }
        self.inner().poll.as_ref()
    }
    pub fn control(&self) -> &crate::linux_control::Control {
        self.inner()
            .control
            .as_deref()
            .expect("native endpoint description")
    }
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.inner().snapshot.as_ref().map(|s| &s.0)
    }
    pub fn connect_log(&self) -> Result<(), i64> {
        if !matches!(self.target(), Target::UnixDatagram) {
            return Err(88);
        }
        self.inner()
            .registered_service
            .store(true, Ordering::Release);
        Ok(())
    }
    pub fn log_connected(&self) -> bool {
        self.inner().registered_service.load(Ordering::Acquire)
    }
    pub fn socket_type(&self) -> Result<u32, i64> {
        match self.target() {
            Target::UnixDatagram => Ok(2),
            #[cfg(feature = "apk-runtime")]
            Target::Local {
                kind: crate::linux_poll::LocalKind::Tcp,
                ..
            } => Ok(1),
            Target::Local { kind, .. } if kind != crate::linux_poll::LocalKind::Pipe => {
                Ok(kind as u32)
            }
            Target::Control(crate::linux_control::Kind::Property) => Ok(1),
            _ => Err(88),
        }
    }
    // SO_RCVTIMEO/SO_SNDTIMEO follow the open description across dup/IPC.
    pub fn socket_timeout(&self, send: bool) -> Result<[i64; 2], i64> {
        self.socket_type()?;
        let value = self.inner().socket_timeouts_us[send as usize].load(Ordering::Acquire);
        Ok([(value / 1_000_000) as i64, (value % 1_000_000) as i64])
    }
    pub fn set_socket_timeout(&self, send: bool, secs: i64, micros: i64) -> Result<u64, i64> {
        self.socket_type()?;
        if !(0..1_000_000).contains(&micros) {
            return Err(33);
        }
        let value = if secs < 0 {
            0
        } else {
            (secs as u64)
                .checked_mul(1_000_000)
                .and_then(|v| v.checked_add(micros as u64))
                .ok_or(EINVAL)?
        };
        self.inner().socket_timeouts_us[send as usize].store(value, Ordering::Release);
        Ok(0)
    }
    pub fn shutdown(&self, how: u64) -> Result<u64, i64> {
        let kind = self.socket_type()?;
        if how > 2 {
            return Err(EINVAL);
        }
        if matches!(self.target(), Target::Local { .. }) {
            return crate::linux_poll::with(|h| {
                h.shutdown_local(self.poll().ok_or(EBADF)?.id, how)
            });
        }
        if kind == 1 && self.control().with(|state| state.stream.is_none()) {
            return Err(107);
        }
        // The mask belongs to the open description shared by dup and Binder.
        self.inner()
            .socket_shutdown
            .fetch_or(how as u32 + 1, Ordering::AcqRel);
        Ok(0)
    }
    pub fn socket_read_closed(&self) -> bool {
        self.inner().socket_shutdown.load(Ordering::Acquire) & 1 != 0
    }
    pub fn socket_write_closed(&self) -> bool {
        self.inner().socket_shutdown.load(Ordering::Acquire) & 2 != 0
    }
    pub fn flags(&self) -> u32 {
        self.inner().flags.load(Ordering::Acquire)
    }
    pub fn position(&self) -> u64 {
        self.inner().position.load(Ordering::Acquire)
    }
    pub fn set_position(&self, value: u64) {
        self.inner().position.store(value, Ordering::Release);
    }
    pub fn set_status_flags(&self, requested: u32) -> Result<(), i64> {
        // APPEND/NONBLOCK are shared open-description status, not fd flags.
        if requested & !(self.flags() | 3 | 0x400 | 0x800 | 0x20000) != 0 {
            return Err(EINVAL);
        }
        let previous = self.flags();
        self.inner().flags.store(
            (previous & !(0x400 | 0x800)) | (requested & (0x400 | 0x800)),
            Ordering::Release,
        );
        Ok(())
    }
    /// Private data and read-only shares stay non-executable across mmap and mprotect.
    pub fn executable_backing(&self) -> bool {
        #[cfg(any(feature = "apk-pair", feature = "apk-webview"))]
        if matches!(self.inner().target, Target::Memory { .. })
            && self.inner().native_backing.is_some()
        {
            return false;
        }
        #[cfg(feature = "apk-runtime")]
        if matches!(self.target(), Target::Private { .. }) {
            return false;
        }
        true
    }
    pub fn readable(&self) -> bool {
        self.flags() & 3 != 1 && self.flags() & 0x200000 == 0
    }
    pub fn writable(&self) -> bool {
        matches!(self.flags() & 3, 1 | 2) && self.flags() & 0x200000 == 0
    }
    pub fn seek(&self, offset: i64, whence: u64) -> Result<u64, i64> {
        if self.flags() & 0x200000 != 0 {
            return Err(EBADF);
        }
        let end = match self.target() {
            Target::Node(node) if node.kind == Kind::File => Some(node.data.len() as u64),
            Target::Node(_) => return Err(EBADF),
            #[cfg(feature = "apk-runtime")]
            Target::Private {
                directory: true, ..
            } => None,
            #[cfg(feature = "apk-runtime")]
            Target::Private {
                directory: false, ..
            } => Some(self.memory().ok_or(EBADF)?.len()),
            Target::Snapshot { .. } => None, // proc seq-file: SEEK_SET/CUR only.
            Target::Memory { length, .. } | Target::Properties { length, .. } => Some(length),
            _ => return Err(ESPIPE),
        };
        let base = match whence {
            0 => 0,
            1 => self.position(),
            2 => end.ok_or(EINVAL)?,
            _ => return Err(EINVAL),
        };
        let position = base
            .checked_add_signed(offset)
            .filter(|value| *value <= i64::MAX as u64)
            .ok_or(EINVAL)?;
        self.set_position(position);
        Ok(position)
    }
}
impl Clone for FileRef {
    fn clone(&self) -> Self {
        let old = self.inner().strong.fetch_add(1, Ordering::Relaxed);
        assert!(
            old > 0 && old < isize::MAX as usize,
            "Linux descriptor reference overflow"
        );
        Self(self.0)
    }
}
impl Drop for FileRef {
    fn drop(&mut self) {
        if self.inner().strong.fetch_sub(1, Ordering::Release) == 1 {
            fence(Ordering::Acquire);
            #[cfg(feature = "apk-runtime")]
            self.release_flock();
            LIVE_DESCRIPTIONS.fetch_sub(1, Ordering::Relaxed);
            unsafe {
                self.0.as_ptr().drop_in_place();
                dealloc(self.0.as_ptr().cast(), Layout::new::<Description>());
            }
        }
    }
}

struct Descriptor {
    file: FileRef,
    close_on_exec: bool,
}
impl Drop for Descriptor {
    fn drop(&mut self) {
        if let Some(file) = self.file.binder() {
            crate::linux_binder::with(|r| r.flush(file.id));
        }
    }
}
pub struct Table {
    creation_mask: u32,
    // Process construction runs on a fixed kernel stack. Keep larger linker
    // descriptor tables in fallibly allocated storage, not in copied frames.
    entries: Vec<Option<Descriptor>>,
    #[cfg(feature = "apk-runtime")]
    volume: alloc::rc::Rc<core::cell::RefCell<crate::linux_private::Volume>>,
    #[cfg(feature = "apk-runtime")]
    owner: u32,
    #[cfg(feature = "apk-runtime")]
    pub loopback: Option<bool>,
}
#[cfg(feature = "apk-runtime")]
impl Drop for Table {
    fn drop(&mut self) {
        // A worker can exit without close(2). Remove its POSIX locks and
        // open-description locks before init reuses this PID.
        if alloc::rc::Rc::strong_count(&self.volume) > 1 {
            for i in 0..self.entries.len() {
                self.release_private_descriptor(i);
                self.entries[i] = None;
            }
        }
    }
}
impl Table {
    /// Reserve every destination before installing any descriptor. These are
    /// explicit transferred capabilities with shared offsets/status flags.
    pub fn receive_files(
        &mut self,
        files: &[crate::linux_binder::FileTransfer],
    ) -> Result<Vec<u32>, i64> {
        let mut numbers = Vec::new();
        if files.is_empty() {
            return Ok(numbers);
        }
        numbers.try_reserve_exact(files.len()).map_err(|_| ENOMEM)?;
        self.ensure_storage()?;
        for (i, slot) in self.entries.iter().enumerate() {
            if slot.is_none() {
                numbers.push(i as u32);
            }
            if numbers.len() == files.len() {
                break;
            }
        }
        if numbers.len() != files.len() {
            return Err(EMFILE);
        }
        for (&number, transfer) in numbers.iter().zip(files) {
            self.entries[number as usize] = Some(Descriptor {
                file: transfer.file().clone(),
                close_on_exec: true,
            });
        }
        Ok(numbers)
    }
    /// User-copy failure must not close a later replacement at the same number.
    pub fn undo_received_files(
        &mut self,
        numbers: &[u32],
        files: &[crate::linux_binder::FileTransfer],
    ) {
        for (&number, transfer) in numbers.iter().zip(files) {
            if self
                .entries
                .get(number as usize)
                .and_then(Option::as_ref)
                .is_some_and(|d| d.file.same_description(transfer.file()))
            {
                self.entries[number as usize] = None;
            }
        }
    }
    pub fn umask(&self) -> u32 {
        self.creation_mask
    }
    pub fn set_umask(&mut self, new: u32) -> u32 {
        core::mem::replace(&mut self.creation_mask, new & 0o777)
    }
    pub fn empty() -> Self {
        Self {
            creation_mask: 0o022,
            entries: Vec::new(),
            #[cfg(feature = "apk-runtime")]
            volume: alloc::rc::Rc::new(core::cell::RefCell::new(
                crate::linux_private::Volume::empty(),
            )),
            #[cfg(feature = "apk-runtime")]
            owner: 1,
            #[cfg(feature = "apk-runtime")]
            loopback: None,
        }
    }
    /// All volume access stays inside the serialized process domain.
    /// Open files, offsets, umask and descriptor numbers remain per process.
    #[cfg(feature = "apk-runtime")]
    pub fn volume(&self) -> core::cell::RefMut<'_, crate::linux_private::Volume> {
        self.volume.borrow_mut()
    }
    #[cfg(feature = "apk-runtime")]
    pub fn mount(&mut self, volume: crate::linux_private::Volume, pid: u32) {
        assert_ne!(pid, 0);
        self.volume = alloc::rc::Rc::new(core::cell::RefCell::new(volume));
        self.owner = pid;
    }
    #[cfg(feature = "apk-runtime")]
    pub fn share_volume(&mut self, app: &Self, pid: u32) -> Result<(), i64> {
        if pid == 0 || pid == app.owner || app.volume().is_empty_mount() {
            return Err(13);
        }
        self.volume = app.volume.clone();
        self.owner = pid;
        Ok(())
    }
    #[cfg(feature = "apk-runtime")]
    pub fn prepare_record_lock(
        &self,
        file: &FileRef,
        bytes: &[u8; 32],
    ) -> Result<crate::linux_private::RecordLock, i64> {
        crate::linux_private::RecordLock::prepare(&self.volume, self.owner, file, bytes)
    }
    #[cfg(feature = "apk-runtime")]
    pub fn record_lock(
        &self,
        file: &FileRef,
        command: u64,
        bytes: &mut [u8; 32],
    ) -> Result<u64, i64> {
        self.volume().record_lock(self.owner, file, command, bytes)
    }
    pub fn standard() -> Result<Self, i64> {
        let mut result = Self::empty();
        for (target, flags) in [
            (Target::Null, 0),
            (Target::Console, 1),
            (Target::Console, 1),
        ] {
            result.insert(FileRef::try_new(target, flags)?, 0, false)?;
        }
        Ok(result)
    }
    pub fn len(&self) -> usize {
        self.entries.iter().flatten().count()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    // Linux takes descriptors as (unsigned) int. AArch64 callers can
    // leave unrelated bits in the upper half of an argument register.
    fn index(descriptor: u64) -> usize {
        descriptor as u32 as usize
    }
    fn get(&self, descriptor: u64) -> Result<&Descriptor, i64> {
        self.entries
            .get(Self::index(descriptor))
            .and_then(Option::as_ref)
            .ok_or(EBADF)
    }
    pub fn file(&self, descriptor: u64) -> Result<FileRef, i64> {
        Ok(self.get(descriptor)?.file.clone())
    }
    pub fn fd_flags(&self, descriptor: u64) -> Result<u64, i64> {
        Ok(u64::from(self.get(descriptor)?.close_on_exec))
    }
    pub fn set_fd_flags(&mut self, descriptor: u64, flags: u64) -> Result<(), i64> {
        self.get(descriptor)?;
        if flags & !1 != 0 {
            return Err(EINVAL);
        }
        self.entries[Self::index(descriptor)]
            .as_mut()
            .unwrap()
            .close_on_exec = flags != 0;
        Ok(())
    }
    pub fn close(&mut self, descriptor: u64) -> Result<(), i64> {
        self.get(descriptor)?;
        let index = Self::index(descriptor);
        #[cfg(feature = "apk-runtime")]
        self.release_private_descriptor(index);
        self.entries[index] = None;
        Ok(())
    }
    #[cfg(feature = "apk-runtime")]
    fn release_private_descriptor(&mut self, index: usize) {
        if let Some(d) = &self.entries[index]
            && let Target::Private { inode, directory } = d.file.target()
            && d.file.flags() & 0x200000 == 0
        {
            if !directory {
                self.volume().unlock_inode(self.owner, inode);
            }
            // dup and dup3 share a description. A kernel mapping can retain
            // it after close, so count descriptor aliases, not backing pages.
            if !self.entries.iter().enumerate().any(|(i, entry)| {
                i != index
                    && entry
                        .as_ref()
                        .is_some_and(|e| d.file.same_description(&e.file))
            }) {
                d.file.release_flock();
                self.volume().closed(inode, d.file.writable());
            }
        }
    }
    #[cfg(feature = "apk-runtime")]
    pub fn open_private(
        &mut self,
        path: &crate::linux_fs::Path,
        flags: u32,
        mode: u32,
        now: u64,
        resize: impl FnOnce(&crate::linux_memfd::MemoryFile, u64) -> Result<u64, i64>,
    ) -> Result<u64, i64> {
        self.ensure_storage()?;
        if self.entries.iter().all(Option::is_some) {
            return Err(EMFILE);
        }
        let file = self
            .volume()
            .open(path, flags, mode & !self.creation_mask, now, resize)?;
        self.insert(file, 0, flags & 0x80000 != 0)
    }
    pub fn insert_pair(
        &mut self,
        pair: [FileRef; 2],
        close_on_exec: bool,
    ) -> Result<[u64; 2], i64> {
        self.ensure_storage()?;
        let mut slots = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.is_none());
        let a = slots.next().ok_or(EMFILE)?.0;
        let b = slots.next().ok_or(EMFILE)?.0;
        let [first, second] = pair;
        self.entries[a] = Some(Descriptor {
            file: first,
            close_on_exec,
        });
        self.entries[b] = Some(Descriptor {
            file: second,
            close_on_exec,
        });
        Ok([a as u64, b as u64])
    }
    #[cfg(feature = "apk-runtime")]
    pub fn require_free_slot(&mut self) -> Result<(), i64> {
        self.ensure_storage()?;
        if self.entries.iter().any(Option::is_none) {
            Ok(())
        } else {
            Err(EMFILE)
        }
    }
    pub fn insert(&mut self, file: FileRef, minimum: u64, close_on_exec: bool) -> Result<u64, i64> {
        let first = usize::try_from(minimum).map_err(|_| EINVAL)?;
        if first >= CAPACITY {
            return Err(EINVAL);
        }
        self.ensure_storage()?;
        let index = self.entries[first..]
            .iter()
            .position(Option::is_none)
            .ok_or(EMFILE)?
            + first;
        self.entries[index] = Some(Descriptor {
            file,
            close_on_exec,
        });
        Ok(index as u64)
    }
    fn ensure_storage(&mut self) -> Result<(), i64> {
        if self.entries.is_empty() {
            self.entries
                .try_reserve_exact(CAPACITY)
                .map_err(|_| ENOMEM)?;
            self.entries.resize_with(CAPACITY, || None);
        }
        Ok(())
    }
    pub fn duplicate(&mut self, old: u64, minimum: u64, close_on_exec: bool) -> Result<u64, i64> {
        self.insert(self.file(old)?, minimum, close_on_exec)
    }
    pub fn duplicate_to(&mut self, old: u64, new: u64, close_on_exec: bool) -> Result<u64, i64> {
        let new = Self::index(new);
        if Self::index(old) == new {
            return Err(EINVAL);
        }
        if new >= CAPACITY {
            return Err(EBADF);
        }
        let file = self.file(old)?;
        #[cfg(feature = "apk-runtime")]
        self.release_private_descriptor(new);
        self.entries[new] = Some(Descriptor {
            file,
            close_on_exec,
        });
        Ok(new as u64)
    }
}

pub fn live_descriptions() -> usize {
    LIVE_DESCRIPTIONS.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pair_install_dup_and_last_close() {
        use crate::linux_poll::{self, LocalKind};
        let mut table = Table::empty();
        let pair = FileRef::try_local_pair(LocalKind::Pipe, 0x80800).unwrap();
        let [a, b] = table.insert_pair(pair, true).unwrap();
        assert_eq!(table.fd_flags(a), Ok(1));
        assert_eq!(table.fd_flags(b), Ok(1));
        assert_eq!(table.file(a).unwrap().flags(), 0x800);
        let alias = table.duplicate(b, 0, false).unwrap();
        table.close(b).unwrap();
        let id = table.file(a).unwrap().poll().unwrap().id;
        assert!(!linux_poll::with(|h| h.local_read_ready(id)).unwrap());
        table.close(alias).unwrap();
        assert!(linux_poll::with(|h| h.local_read_ready(id)).unwrap());
        let f = table.file(a).unwrap();
        assert_eq!(f.seek(0, 0), Err(ESPIPE));
        for _ in 1..CAPACITY - 1 {
            table.duplicate(a, 0, false).unwrap();
        }
        let pair = FileRef::try_local_pair(LocalKind::Stream, 0).unwrap();
        assert_eq!(table.insert_pair(pair, false), Err(EMFILE));
        assert_eq!(table.duplicate(a, 0, false), Ok((CAPACITY - 1) as u64));
    }

    #[test]
    fn snapshots_survive_dup_and_original_close_without_becoming_static() {
        let mut table = Table::empty();
        let opened = FileRef::try_snapshot("proc/self/stat", 10, 0, b"first".to_vec()).unwrap();
        let original = table.insert(opened, 0, false).unwrap();
        let duplicate = table.duplicate(original, 0, true).unwrap();
        table.file(original).unwrap().seek(2, 0).unwrap();
        table.close(original).unwrap();
        let kept = table.file(duplicate).unwrap();
        assert_eq!(
            kept.snapshot().and_then(Snapshot::bytes),
            Some(b"first".as_slice())
        );
        assert_eq!(kept.position(), 2);
        assert_eq!(kept.seek(0, 2), Err(EINVAL));
        let fresh = FileRef::try_snapshot("proc/self/stat", 10, 0, b"new".to_vec()).unwrap();
        assert_eq!(
            fresh.snapshot().and_then(Snapshot::bytes),
            Some(b"new".as_slice())
        );
        assert_eq!(
            kept.snapshot().and_then(Snapshot::bytes),
            Some(b"first".as_slice())
        );
        let socket = FileRef::try_new(Target::UnixDatagram, 2).unwrap();
        let cloned = socket.clone();
        assert!(!cloned.log_connected());
        socket.connect_log().unwrap();
        drop(socket);
        assert!(cloned.log_connected());
        assert_eq!(kept.connect_log(), Err(88));
    }
    fn file() -> FileRef {
        FileRef::try_new(
            Target::Node(Node {
                path: "system/data",
                data: b"abcdef",
                kind: Kind::File,
                mode: 0o444,
                inode: 20,
            }),
            0,
        )
        .unwrap()
    }
    #[test]
    fn socket_timeouts_are_directional_and_belong_to_the_description() {
        let socket = FileRef::try_new(Target::UnixDatagram, 2).unwrap();
        let alias = socket.clone();
        assert_eq!(alias.socket_timeout(true), Ok([0, 0]));
        assert_eq!(socket.set_socket_timeout(false, 2, 15000), Ok(0));
        assert_eq!(alias.socket_timeout(false), Ok([2, 15000]));
        assert_eq!(alias.socket_timeout(true), Ok([0, 0]));
        assert_eq!(alias.set_socket_timeout(false, 0, 1_000_000), Err(33));
        assert_eq!(alias.set_socket_timeout(false, i64::MAX, 0), Err(EINVAL));
        assert_eq!(file().set_socket_timeout(true, 0, 10), Err(88));
        assert_eq!(socket.socket_timeout(false), Ok([2, 15000]));
    }

    #[test]
    fn dup_shares_offset_but_has_independent_descriptor_flags() {
        let mut table = Table::standard().unwrap();
        let first = table.insert(file(), 0, false).unwrap();
        let duplicate = table.duplicate(first, 0, true).unwrap();
        assert_eq!(table.file(first).unwrap().seek(3, 0), Ok(3));
        assert_eq!(table.file(duplicate).unwrap().position(), 3);
        assert_eq!(table.fd_flags(first), Ok(0));
        assert_eq!(table.fd_flags(duplicate), Ok(1));
        table.close(first).unwrap();
        assert_eq!(table.file(duplicate).unwrap().seek(-1, 1), Ok(2));
        assert_eq!(table.insert(file(), 0, false).unwrap(), first);
        assert_eq!(table.file(first).unwrap().position(), 0);
    }
    #[test]
    fn arm64_descriptor_arguments_ignore_high_register_bits() {
        let mut table = Table::standard().unwrap();
        let old = (1u64 << 32) | 1;
        let new = (2u64 << 32) | 59;
        assert_eq!(table.duplicate_to(old, 1, false), Err(EINVAL));
        assert_eq!(table.duplicate_to(old, new, false), Ok(59));
        assert!(table.file(new).unwrap().writable());
        table.set_fd_flags(new, 1).unwrap();
        assert_eq!(table.fd_flags(59), Ok(1));
        assert_eq!(table.close(new), Ok(()));
        assert_eq!(table.fd_flags(59), Err(EBADF));
        assert_eq!(table.close(0x1_ffff_ffff), Err(EBADF));
    }

    #[test]
    fn invalid_dup_does_not_close_the_destination() {
        let mut table = Table::standard().unwrap();
        assert_eq!(table.duplicate_to(999, 1, false), Err(EBADF));
        assert!(table.file(1).unwrap().writable());
        assert_eq!(table.duplicate_to(1, 1, false), Err(EINVAL));
        assert_eq!(table.duplicate_to(1, 2, true), Ok(2));
        assert_eq!(table.fd_flags(2), Ok(1));
    }
    #[test]
    fn independent_opens_seek_past_eof_and_reject_underflow() {
        let first = file();
        let second = file();
        assert_eq!(first.seek(5, 2), Ok(11));
        assert_eq!(second.position(), 0);
        assert_eq!(first.seek(-12, 1), Err(EINVAL));
        assert_eq!(first.position(), 11);
        assert_eq!(first.seek(i64::MAX, 1), Err(EINVAL));
        let console = FileRef::try_new(Target::Console, 1).unwrap();
        assert_eq!(console.seek(0, 0), Err(ESPIPE));
    }
    #[test]
    fn descriptor_limit_and_closed_handles_fail_without_panic() {
        let mut table = Table::empty();
        for index in 0..CAPACITY {
            assert_eq!(table.insert(file(), 0, false), Ok(index as u64));
        }
        assert_eq!(table.insert(file(), 0, false), Err(EMFILE));
        assert_eq!(table.duplicate(0, u64::MAX, false), Err(EINVAL));
        table.close(0).unwrap();
        assert_eq!(table.close(0), Err(EBADF));
        assert!(table.file(0).is_err());
        assert_eq!(table.len(), CAPACITY - 1);
    }
}
