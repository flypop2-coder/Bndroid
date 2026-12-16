//! Session-private Android data backed by charged guest pages. The namespace
//! is shared by admitted processes of one app. Each inode owns one backing and
//! open descriptions retain it across unlink, atomic replacement and dup.
use crate::linux_memfd::MemoryFile;
use crate::linux_poll::{self, inotify};
use crate::{
    linux_fd::FileRef,
    linux_fs::{PATH_MAX, Path},
};
use alloc::vec::Vec;

mod links;
mod locks;
pub use locks::RecordLock;
pub mod state;

// Checkpoints retain their versioned entry budget. A temporary volume
// for a large app also holds cache indices and per-SDK preference files.
pub const MAX_ENTRIES: usize = if cfg!(feature = "apk-demand-paging")
    && !cfg!(any(feature = "apk-checkpoint", feature = "apk-pair"))
{
    if crate::memory::LARGE_GUEST {
        8192
    } else {
        2048
    }
} else {
    256
};
// The checkpoint format is shared with the 8 MiB host-side file store.
// Only an expanded, single-app, ephemeral VM has the additional resident
// budget for offline maps and databases. Pages remain charged on demand.
const fn quota(expanded: bool, persisted: bool, paired: bool) -> u64 {
    if expanded && !persisted && !paired {
        128 * 1024 * 1024
    } else {
        8 * 1024 * 1024
    }
}
pub const MAX_BYTES: u64 = quota(
    cfg!(feature = "apk-demand-paging"),
    cfg!(feature = "apk-checkpoint"),
    cfg!(feature = "apk-pair"),
);
const _: () = assert!(MAX_BYTES <= crate::linux_memfd::MAX_BYTES);
const PAGE: u64 = 4096;
const PRIMARY: &str = "storage/emulated/0";
pub const PICTURES: &str = "storage/emulated/0/Pictures";

/// Resolve the three Android volume spellings to one immutable mount.
/// A request may name the ancestor, the album or one flat file. Never
/// forward parent traversal or a sibling path to the archive resolver.
pub fn album_path(path: &Path) -> Result<Option<Path>, i64> {
    let name = path.as_str();
    for base in [PRIMARY, "sdcard", "storage/self/primary"] {
        let Some(tail) = child(base, name) else {
            continue;
        };
        let Some(suffix) = child("Pictures", tail) else {
            return if tail == "Pictures" {
                Path::normalize("", PICTURES).map(Some)
            } else {
                Ok(None)
            };
        };
        if suffix != "Bndroid"
            && !child("Bndroid", suffix).is_some_and(|s| s != ".." && !s.contains('/'))
        {
            return Err(13);
        }
        let mut resolved = Path::normalize(PICTURES, suffix)?;
        if path.requires_directory() {
            resolved = Path::normalize(resolved.as_str(), ".")?;
        }
        return Ok(Some(resolved));
    }
    Ok(None)
}
pub const OBB: &str = "storage/emulated/0/Android/obb";

/// Route Android's shared-storage aliases to the same immutable expansion nodes.
/// Package ownership and mutable mounts are checked first by Volume::route.
pub fn expansion_path(path: &Path) -> Result<Option<Path>, i64> {
    for root in [PRIMARY, "sdcard", "storage/self/primary"] {
        let Some(tail) = child(root, path.as_str()).and_then(|s| child("Android/obb", s)) else {
            continue;
        };
        check_components(tail)?;
        if tail.split('/').count() > 2 {
            return Err(20);
        }
        let mut canonical = Path::normalize(OBB, tail)?;
        if path.requires_directory() {
            canonical = Path::normalize(canonical.as_str(), ".")?;
        }
        return Ok(Some(canonical));
    }
    Ok(None)
}

const MOUNTS: [&str; 5] = [
    "data/user/0",
    "data/user_de/0",
    "storage/emulated/0/Android/data",
    OBB,
    "storage/emulated/0/Android/media",
];
// Allow directory and volume queries. None of these ancestors may be
// made writable or replaced, even through an already open descriptor.
const VOLUME_DIRS: [&str; 5] = [
    PRIMARY,
    "storage/emulated/0/Android",
    MOUNTS[2],
    MOUNTS[3],
    MOUNTS[4],
];
const INITIAL_ENTRIES: usize = 8 + VOLUME_DIRS.len() + 5;

fn mount(name: &str) -> Option<(&'static str, &str)> {
    MOUNTS
        .into_iter()
        .find_map(|p| child(p, name).map(|tail| (p, tail)))
}
const CREATE: u32 = 0x40;
const EXCL: u32 = 0x80;
const TRUNC: u32 = 0x200;
const DIRECTORY: u32 = 0x4000;
const PATH: u32 = 0x200000;
const CLOEXEC: u32 = 0x80000;

pub struct Volume {
    package: Option<&'static str>,
    // Entries preserve creation order for getdents and have monotonic
    // inode numbers. This secondary index contains only linked paths.
    entries: Vec<Entry>,
    paths: Vec<usize>,
    pictures_inode: Option<u64>,
    expansion_inode: Option<u64>,
    lock_updates: u64,
    shared_maps: u64,
    private_maps: u64,
    move_cookie: u32,
}

struct Entry {
    path: Option<Path>,
    target: Option<alloc::string::String>,
    root: bool,
    directory: bool,
    mode: u32,
    modified: u64,
    backing: FileRef,
    locks: locks::Ranges,
}
impl Entry {
    fn inode(&self) -> u64 {
        self.backing.memory().unwrap().inode()
    }
    fn length(&self) -> u64 {
        self.backing.memory().unwrap().len()
    }
    fn create(path: Path, directory: bool, root: bool, mode: u32, now: u64) -> Result<Self, i64> {
        Ok(Self {
            path: Some(path),
            target: None,
            directory,
            root,
            mode: mode & 0o700,
            modified: now,
            backing: FileRef::try_memory(b"private-data", 0)?,
            locks: locks::Ranges::default(),
        })
    }
    fn initialize(&self, content: &[u8]) -> Result<(), i64> {
        if content.is_empty() {
            return Ok(());
        }
        let memory = self.backing.memory().ok_or(9)?;
        let resize = memory.prepare_resize(content.len() as u64)?;
        // SAFETY: this new inode has no descriptors, mappings or aliases.
        unsafe { memory.commit_resize(resize) };
        if memory.write(0, content)? != content.len() {
            return Err(5);
        }
        Ok(())
    }
    fn stat(&self) -> Stat {
        Stat {
            inode: self.inode(),
            directory: self.directory,
            symlink: self.target.is_some(),
            mode: if self.target.is_some() {
                0o777
            } else {
                self.mode
            },
            length: self
                .target
                .as_ref()
                .map_or_else(|| self.length(), |s| s.len() as u64),
            modified: self.modified,
            linked: self.path.is_some(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub inode: u64,
    pub directory: bool,
    pub symlink: bool,
    pub mode: u32,
    pub length: u64,
    pub modified: u64,
    pub linked: bool,
}

fn child<'a>(base: &str, name: &'a str) -> Option<&'a str> {
    name.strip_prefix(base)?.strip_prefix('/')
}

fn check_components(path: &str) -> Result<(), i64> {
    if path.split('/').any(|c| c == ".." || c.len() > 255) {
        return Err(13);
    }
    Ok(())
}

impl Volume {
    pub(crate) fn is_empty_mount(&self) -> bool {
        self.package.is_none()
    }

    pub const fn empty() -> Self {
        Self {
            package: None,
            entries: Vec::new(),
            paths: Vec::new(),
            pictures_inode: None,
            expansion_inode: None,
            lock_updates: 0,
            shared_maps: 0,
            private_maps: 0,
            move_cookie: 0,
        }
    }

    /// Only return a volume after the entire image is validated. The
    /// unlinked staging file is never reachable from the app namespace.
    pub fn seeded(package: &'static str, image: &[u8]) -> Result<(Self, usize, usize), i64> {
        let mut volume = Self::new(package)?;
        let owner = Path::normalize(MOUNTS[2], package)?;
        let root = Path::normalize(owner.as_str(), "files")?;
        let (files, bytes) =
            bndr_sm::android_files::unpack(image, package, |relative, content| {
                if (content.len() as u64).div_ceil(PAGE) > volume.available().0 {
                    return Err(28);
                }
                for (index, _) in relative.match_indices('/') {
                    let parent = Path::normalize(root.as_str(), &relative[..index])?;
                    if volume.index(parent.as_str()).is_none() {
                        volume.mkdir(parent, 0o700, 0)?;
                    }
                }
                let path = Path::normalize(root.as_str(), relative)?;
                if volume.index(path.as_str()).is_some() {
                    return Err(17);
                }
                volume.parent(&path)?;
                volume.reserve()?;
                let file = Entry::create(path, false, false, 0o600, 0)?;
                file.initialize(content)?;
                volume.insert(file);
                Ok(())
            })?;
        Ok((volume, files, bytes))
    }

    pub fn mount_expansions(&mut self, inode: u64) {
        self.expansion_inode = Some(inode);
    }

    pub fn mount_pictures(&mut self, inode: u64) {
        // Only the public directory entry is part of the volume listing.
        // Files live in the boot archive and never enter app checkpoints.
        self.pictures_inode = Some(inode);
    }

    pub fn new(package: &'static str) -> Result<Self, i64> {
        if package.is_empty()
            || package.len() > 64
            || package.contains('/')
            || package == ".."
            || package == "."
        {
            return Err(22);
        }
        let mut volume = Self {
            package: Some(package),
            ..Self::empty()
        };
        volume
            .entries
            .try_reserve_exact(INITIAL_ENTRIES)
            .map_err(|_| 12)?;
        for prefix in VOLUME_DIRS {
            volume.entries.push(Entry::create(
                Path::normalize("", prefix)?,
                true,
                true,
                0o500,
                0,
            )?);
        }
        for (prefix, dirs) in [
            (MOUNTS[0], &["", "cache", "code_cache", "files"][..]),
            (MOUNTS[1], &["", "cache", "code_cache", "files"][..]),
            (MOUNTS[2], &["", "cache", "files"][..]),
            (MOUNTS[3], &[""][..]),
            (MOUNTS[4], &[""][..]),
        ] {
            let root = Path::normalize(prefix, package)?;
            for &name in dirs {
                let path = if name.is_empty() {
                    root.clone()
                } else {
                    Path::normalize(root.as_str(), name)?
                };
                volume
                    .entries
                    .push(Entry::create(path, true, name.is_empty(), 0o700, 0)?);
            }
        }
        volume
            .paths
            .try_reserve_exact(volume.entries.len())
            .map_err(|_| 12)?;
        volume.reindex();
        Ok(volume)
    }

    /// Route private mounts before immutable rootfs lookup. An ungranted
    /// process cannot even enumerate another application's private paths.
    pub fn route(&self, path: &Path) -> Result<Option<Path>, i64> {
        self.resolve(path, true)
    }
    fn canonical(&self, path: &Path) -> Result<Option<Path>, i64> {
        let name = path.as_str();
        let alias = [
            ("data/data", MOUNTS[0]),
            ("sdcard", PRIMARY),
            ("storage/self/primary", PRIMARY),
        ]
        .into_iter()
        .find_map(|(from, to)| {
            if name == from {
                Some((to, "."))
            } else {
                child(from, name).map(|suffix| (to, suffix))
            }
        });
        let canonical = if let Some((base, tail)) = alias {
            let normalized = Path::normalize(base, tail)?;
            if path.requires_directory() {
                Path::normalize(normalized.as_str(), ".")?
            } else {
                normalized
            }
        } else {
            path.clone()
        };
        let name = canonical.as_str();
        if VOLUME_DIRS.contains(&name) {
            return self.package.map(|_| Some(canonical)).ok_or(13);
        }
        let Some((base, tail)) = mount(name) else {
            if child("storage/emulated", name).is_some() {
                return Err(13);
            }
            return Ok(None);
        };
        let package = self.package.ok_or(13)?;
        if tail.split('/').next() != Some(package) {
            return Err(13);
        }
        check_components(tail)?;
        if base == OBB && self.expansion_inode.is_some() {
            // Any modification requires an owned volume path. Returning None
            // makes this subtree read-only, including new names and rename targets.
            return Ok(None);
        }
        Ok(Some(canonical))
    }

    pub fn relative(&self, inode: u64, name: &str) -> Result<Path, i64> {
        let entry = &self.entries[self.by_inode(inode)?];
        if !entry.directory {
            return Err(20);
        }
        let parent = entry.path.as_ref().ok_or(2)?;
        Path::normalize(parent.as_str(), name)
    }

    fn by_inode(&self, inode: u64) -> Result<usize, i64> {
        self.entries
            .binary_search_by_key(&inode, Entry::inode)
            .map_err(|_| 9)
    }

    fn lookup(&self, path: &Path) -> Result<usize, i64> {
        let index = self.index(path.as_str()).ok_or(2)?;
        if path.requires_directory() && !self.entries[index].directory {
            return Err(20);
        }
        Ok(index)
    }

    fn index(&self, path: &str) -> Option<usize> {
        self.find(path).ok().map(|at| self.paths[at])
    }

    fn find(&self, path: &str) -> Result<usize, usize> {
        self.paths
            .binary_search_by(|&id| self.entries[id].path.as_ref().unwrap().as_str().cmp(path))
    }

    // reserve() guarantees both vectors have space before creating an
    // inode. Updating the index cannot fail after committing the file.
    fn insert(&mut self, entry: Entry) {
        let key = entry.path.as_ref().unwrap().as_str();
        let at = self.find(key).expect_err("new file already linked");
        self.paths.insert(at, self.entries.len());
        self.entries.push(entry);
    }

    fn reindex(&mut self) {
        self.paths.clear();
        self.paths.extend(
            self.entries
                .iter()
                .enumerate()
                .filter_map(|(id, entry)| entry.path.as_ref().map(|_| id)),
        );
        let name = |id: usize| self.entries[id].path.as_ref().unwrap().as_str();
        self.paths.sort_unstable_by(|&a, &b| name(a).cmp(name(b)));
    }

    fn parent(&self, path: &Path) -> Result<usize, i64> {
        let (parent, _) = path.as_str().rsplit_once('/').ok_or(13)?;
        let index = self.index(parent).ok_or(2)?;
        let entry = &self.entries[index];
        if !entry.directory {
            return Err(20);
        }
        if entry.mode & 0o300 != 0o300 {
            return Err(13);
        }
        Ok(index)
    }

    fn reserve(&mut self) -> Result<(), i64> {
        self.collect();
        if self.entries.len() >= MAX_ENTRIES {
            return Err(28);
        }
        self.paths.try_reserve(1).map_err(|_| 12)?;
        self.entries.try_reserve(1).map_err(|_| 12)
    }

    fn collect(&mut self) {
        if self.paths.len() == self.entries.len() {
            return;
        }
        let before = self.entries.len();
        self.entries
            .retain(|e| e.path.is_some() || !e.backing.only_reference());
        if before != self.entries.len() {
            self.reindex();
        }
    }

    pub fn stat(&self, path: &Path) -> Result<Stat, i64> {
        Ok(self.entries[self.lookup(path)?].stat())
    }

    pub fn stat_inode(&self, inode: u64) -> Result<Stat, i64> {
        Ok(self.entries[self.by_inode(inode)?].stat())
    }

    /// Chromium passes unlinked scratch descriptors through local sockets.
    /// Never pass a private descriptor or linked file. Keep the original
    /// access mode. All pages stay non-executable and charged to this volume.
    #[cfg(feature = "apk-webview")]
    pub fn scratch_view(&self, file: &FileRef) -> Result<FileRef, i64> {
        let crate::linux_fd::Target::Private {
            inode,
            directory: false,
        } = file.target()
        else {
            return Err(95);
        };
        let info = self.stat_inode(inode)?;
        if info.linked || info.symlink {
            return Err(95);
        }
        file.unnamed_view()
    }

    pub fn record_mapping(&mut self, shared: bool) {
        let count = if shared {
            &mut self.shared_maps
        } else {
            &mut self.private_maps
        };
        *count = count.saturating_add(1);
    }
    pub fn io_counts(&self) -> (u64, u64, u64) {
        (self.lock_updates, self.shared_maps, self.private_maps)
    }

    pub fn capacity_bytes(&mut self) -> (u64, u64) {
        let (blocks, _) = self.available();
        (MAX_BYTES, blocks * PAGE)
    }
    pub fn available(&mut self) -> (u64, usize) {
        self.collect();
        let blocks = self
            .entries
            .iter()
            .map(|e| e.length().div_ceil(PAGE))
            .sum::<u64>();
        (MAX_BYTES / PAGE - blocks, MAX_ENTRIES - self.entries.len())
    }

    pub fn mkdir(&mut self, path: Path, mode: u32, now: u64) -> Result<u64, i64> {
        if self.index(path.as_str()).is_some() {
            return Err(17);
        }
        self.reserve()?;
        let parent = self.parent(&path)?;
        let item = Entry::create(path, true, false, mode, now)?;
        self.insert(item);
        self.entries[parent].modified = now;
        self.event(self.entries.len() - 1, inotify::CREATE, 0);
        Ok(0)
    }

    pub(crate) fn open(
        &mut self,
        path: &Path,
        flags: u32,
        mode: u32,
        now: u64,
        resize: impl FnOnce(&MemoryFile, u64) -> Result<u64, i64>,
    ) -> Result<FileRef, i64> {
        // AArch64 O_APPEND, NONBLOCK, DSYNC, DIRECTORY, NOFOLLOW,
        // LARGEFILE, CLOEXEC, SYNC and O_PATH.
        if flags
            & !(3
                | CREATE
                | EXCL
                | TRUNC
                | 0x400
                | 0x800
                | 0x1000
                | DIRECTORY
                | 0x8000
                | 0x20000
                | CLOEXEC
                | 0x100000
                | PATH)
            != 0
            || flags & 3 == 3
        {
            return Err(22);
        }
        let flags = if flags & PATH != 0 {
            flags & (PATH | DIRECTORY | 0x8000 | CLOEXEC)
        } else {
            flags
        };
        let stored = flags & !(CREATE | EXCL | TRUNC | CLOEXEC);
        if let Some(index) = self.index(path.as_str()) {
            if flags & (CREATE | EXCL) == CREATE | EXCL {
                return Err(17);
            }
            let item = &self.entries[index];
            if !item.directory && (flags & DIRECTORY != 0 || path.requires_directory()) {
                return Err(20);
            }
            if item.target.is_some() && (flags & (PATH | 0x8000)) != PATH | 0x8000 {
                return Err(40);
            }
            let writable = flags & 3 != 0 || flags & TRUNC != 0;
            if item.directory && (writable || flags & CREATE != 0) {
                return Err(21);
            }
            if flags & PATH == 0
                && ((flags & 3 != 1 && item.mode & 0o400 == 0)
                    || (writable && item.mode & 0o200 == 0))
            {
                return Err(13);
            }
            let file = item.backing.private_view(item.directory, stored)?;
            let inode = item.inode();
            if flags & TRUNC != 0 {
                self.resize(inode, 0, now, resize)?;
            }
            if flags & PATH == 0 {
                // resize can collect unlinked inodes and shift indices.
                self.event(self.by_inode(inode)?, inotify::OPEN, 0);
            }
            return Ok(file);
        }
        if flags & CREATE == 0 {
            return Err(2);
        }
        if flags & DIRECTORY != 0 || path.requires_directory() {
            return Err(21);
        }
        self.reserve()?;
        let parent = self.parent(path)?;
        let entry = Entry::create(path.clone(), false, false, mode, now)?;
        let file = entry.backing.private_view(false, stored)?;
        self.insert(entry);
        self.entries[parent].modified = now;
        self.event(self.entries.len() - 1, inotify::CREATE, 0);
        self.event(self.entries.len() - 1, inotify::OPEN, 0);
        Ok(file)
    }

    /// Check quota before asking the owning address space to resize.
    /// This also covers O_TRUNC, writes, ftruncate and fallocate.
    pub fn resize(
        &mut self,
        inode: u64,
        length: u64,
        now: u64,
        resize: impl FnOnce(&MemoryFile, u64) -> Result<u64, i64>,
    ) -> Result<u64, i64> {
        if length > MAX_BYTES {
            return Err(27);
        }
        let (free, _) = self.available();
        let index = self.by_inode(inode)?;
        let entry = &mut self.entries[index];
        if entry.directory {
            return Err(21);
        }
        if entry.target.is_some() {
            return Err(22);
        }
        if length.div_ceil(PAGE) > free + entry.length().div_ceil(PAGE) {
            return Err(28);
        }
        let memory = entry.backing.memory().unwrap();
        if length != memory.len() {
            resize(memory, length)?;
        }
        entry.modified = now;
        self.event(index, inotify::MODIFY, 0);
        Ok(0)
    }

    pub fn chmod(&mut self, inode: u64, mode: u32) -> Result<u64, i64> {
        let i = self.by_inode(inode)?;
        if self.entries[i]
            .path
            .as_ref()
            .is_some_and(|p| VOLUME_DIRS.contains(&p.as_str()))
        {
            return Err(1);
        }
        if self.entries[i].target.is_some() {
            return Err(95);
        }
        self.entries[i].mode = mode & 0o700;
        self.event(i, inotify::ATTRIB, 0);
        Ok(0)
    }

    // Inodes are allocated by the global memory-file allocator. A watch
    // remains attached to its inode when this volume renames a directory.
    fn event(&self, index: usize, mask: u32, cookie: u32) {
        let entry = &self.entries[index];
        let Some(path) = entry.path.as_ref() else {
            return;
        };
        linux_poll::with(|hub| {
            if hub.stats_inotify() == 0 {
                return;
            }
            if !matches!(
                mask,
                inotify::CREATE | inotify::DELETE | inotify::MOVED_FROM | inotify::MOVED_TO
            ) {
                hub.file_event(entry.inode(), mask, entry.directory, 0, "");
            }
            if !matches!(mask, inotify::DELETE_SELF | inotify::MOVE_SELF)
                && let Some((parent, name)) = path.as_str().rsplit_once('/')
                && let Some(parent) = self.index(parent)
            {
                hub.file_event(
                    self.entries[parent].inode(),
                    mask,
                    entry.directory,
                    cookie,
                    name,
                );
            }
        });
    }

    pub fn accessed(&self, inode: u64) {
        if let Ok(index) = self.by_inode(inode) {
            self.event(index, inotify::ACCESS, 0);
        }
    }

    pub(crate) fn closed(&self, inode: u64, write: bool) {
        if let Ok(index) = self.by_inode(inode) {
            self.event(
                index,
                if write {
                    inotify::CLOSE_WRITE
                } else {
                    inotify::CLOSE_NOWRITE
                },
                0,
            );
        }
    }

    fn has_children(&self, path: &str) -> bool {
        self.entries
            .iter()
            .filter_map(|e| e.path.as_ref())
            .any(|p| child(path, p.as_str()).is_some())
    }

    pub fn unlink(&mut self, path: &Path, directory: bool, now: u64) -> Result<u64, i64> {
        let index = self.lookup(path)?;
        if self.entries[index].root {
            return Err(16);
        }
        if directory != self.entries[index].directory {
            return Err(if directory { 20 } else { 21 });
        }
        if directory && self.has_children(path.as_str()) {
            return Err(39);
        }
        let parent = self.parent(path)?;
        self.event(index, inotify::DELETE, 0);
        self.event(index, inotify::DELETE_SELF, 0);
        self.paths.remove(self.find(path.as_str()).unwrap());
        self.entries[index].path = None;
        self.entries[parent].modified = now;
        self.collect();
        Ok(0)
    }

    pub fn rename(
        &mut self,
        source: &Path,
        dest: &Path,
        no_replace: bool,
        now: u64,
    ) -> Result<u64, i64> {
        let from = self.lookup(source)?;
        let directory = self.entries[from].directory;
        if self.entries[from].root {
            return Err(16);
        }
        if mount(source.as_str()).map(|m| m.0) != mount(dest.as_str()).map(|m| m.0) {
            return Err(18);
        }
        if !directory && dest.requires_directory() {
            return Err(20);
        }
        if child(source.as_str(), dest.as_str()).is_some() {
            return Err(22);
        }
        let old_parent = self.parent(source)?;
        let new_parent = self.parent(dest)?;
        let target = self.index(dest.as_str());
        if let Some(to) = target {
            if no_replace {
                return Err(17);
            }
            if to == from {
                return Ok(0);
            }
            if self.entries[to].root {
                return Err(16);
            }
            if self.entries[to].directory != directory {
                return Err(if directory { 20 } else { 21 });
            }
            if directory && self.has_children(dest.as_str()) {
                return Err(39);
            }
        }
        // Construct every descendant name before committing any mutation.
        let mut moves = Vec::new();
        for (i, item) in self.entries.iter().enumerate() {
            let Some(path) = item.path.as_ref() else {
                continue;
            };
            if let Some(relative) = child(source.as_str(), path.as_str()) {
                let next = Path::normalize(dest.as_str(), relative)?;
                moves.try_reserve(1).map_err(|_| 12)?;
                moves.push((i, next));
            }
        }
        self.move_cookie = self.move_cookie.wrapping_add(1).max(1);
        self.event(from, inotify::MOVED_FROM, self.move_cookie);
        if let Some(to) = target {
            self.event(to, inotify::DELETE_SELF, 0);
            self.entries[to].path = None;
        }
        self.entries[from].path = Some(dest.clone());
        self.entries[old_parent].modified = now;
        self.entries[new_parent].modified = now;
        for (i, next) in moves {
            self.entries[i].path = Some(next);
        }
        self.reindex();
        self.event(from, inotify::MOVED_TO, self.move_cookie);
        self.event(from, inotify::MOVE_SELF, 0);
        self.collect();
        Ok(0)
    }

    pub fn list(&self, inode: u64, start: usize, capacity: usize) -> Result<(Vec<u8>, usize), i64> {
        let dir = &self.entries[self.by_inode(inode)?];
        if !dir.directory {
            return Err(20);
        }
        let path = dir.path.as_ref().ok_or(2)?.as_str();
        let capacity = capacity.min(16384);
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(capacity).map_err(|_| 12)?;
        let mut offset = start;
        let album = self
            .pictures_inode
            .filter(|_| path == PRIMARY)
            .map(|inode| ("Pictures", inode, 4));
        for (name, child_inode, kind) in self
            .entries
            .iter()
            .filter_map(|e| {
                let suffix = child(path, e.path.as_ref()?.as_str())?;
                (!suffix.contains('/')).then(|| {
                    let inode = self
                        .expansion_inode
                        .filter(|_| path == OBB && Some(suffix) == self.package)
                        .unwrap_or_else(|| e.inode());
                    (
                        suffix,
                        inode,
                        if e.directory {
                            4
                        } else if e.target.is_some() {
                            10
                        } else {
                            8
                        },
                    )
                })
            })
            .chain(album)
            .skip(start)
        {
            let size = (19 + name.len() + 1).next_multiple_of(8);
            if bytes.len() + size > capacity {
                if bytes.is_empty() {
                    return Err(22);
                }
                break;
            }
            offset += 1;
            let at = bytes.len();
            bytes.resize(at + size, 0);
            bytes[at..at + 8].copy_from_slice(&child_inode.to_le_bytes());
            bytes[at + 8..at + 16].copy_from_slice(&(offset as u64).to_le_bytes());
            bytes[at + 16..at + 18].copy_from_slice(&(size as u16).to_le_bytes());
            bytes[at + 18] = kind;
            bytes[at + 19..at + 19 + name.len()].copy_from_slice(name.as_bytes());
        }
        Ok((bytes, offset))
    }

    pub fn link(&self, inode: u64) -> Result<Vec<u8>, i64> {
        let item = &self.entries[self.by_inode(inode)?];
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(PATH_MAX + 12).map_err(|_| 12)?;
        if let Some(path) = item.path.as_ref() {
            bytes.push(b'/');
            bytes.extend_from_slice(path.as_str().as_bytes());
        } else {
            bytes.extend_from_slice(b"/private (deleted)");
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_fd::{Table, Target};
    #[test]
    fn only_expanded_temporary_sessions_offer_a_large_volume() {
        let standard = 8 * 1024 * 1024;
        for expanded in [true, false] {
            for profile in [true, false] {
                for paired in [true, false] {
                    let bytes = quota(expanded, profile, paired);
                    assert_eq!(
                        bytes,
                        if expanded && !profile && !paired {
                            128 * 1024 * 1024
                        } else {
                            standard
                        }
                    );
                    assert!(bytes.is_multiple_of(PAGE));
                    assert!(bytes <= crate::linux_memfd::MAX_BYTES);
                }
            }
        }
        let mut volume = Volume::new("org.sample.app").unwrap();
        assert_eq!(volume.available().0 * PAGE, MAX_BYTES);
    }

    fn no_resize(_: &MemoryFile, _: u64) -> Result<u64, i64> {
        panic!("test must not allocate guest pages")
    }
    fn path(value: &str) -> Path {
        Path::normalize("data/user/0/org.example", value).unwrap()
    }

    #[cfg(feature = "apk-webview")]
    #[test]
    fn local_ipc_only_exports_anonymous_files_with_original_access_and_quota() {
        let mut t = Table::empty();
        t.mount(Volume::new("org.example").unwrap(), 4);
        let name = path("cache/temp");
        let fd = t
            .open_private(&name, CREATE | 2, 0o600, 0, no_resize)
            .unwrap();
        let file = t.file(fd).unwrap();
        assert!(t.volume().scratch_view(&file).is_err());
        let ro = t.open_private(&name, 0, 0, 0, no_resize).unwrap();
        t.volume().unlink(&name, false, 0).unwrap();
        let read = t.volume().scratch_view(&t.file(ro).unwrap()).unwrap();
        assert!(read.readable() && !read.writable() && !read.executable_backing());
        let anonymous = t.volume().scratch_view(&file).unwrap();
        assert!(matches!(anonymous.target(), Target::Memory { .. }));
        assert!(anonymous.readable());
        assert!(anonymous.writable() && !anonymous.executable_backing());
        assert_eq!(read.scratch_inode(), anonymous.scratch_inode());
        let inode = anonymous.scratch_inode().unwrap();
        assert_eq!(
            t.volume().resize(inode, MAX_BYTES + 1, 0, no_resize),
            Err(27)
        );
        assert!(crate::linux_binder::FileTransfer::new(0, anonymous.clone()).is_err());
        assert!(t.volume().scratch_view(&anonymous).is_err());
        assert!(
            Volume::new("org.other")
                .unwrap()
                .scratch_view(&file)
                .is_err()
        );
    }

    #[test]
    fn private_watches_follow_the_last_descriptor_and_pair_moves() {
        let mut table = Table::empty();
        table.mount(Volume::new("org.example").unwrap(), 4);
        let dir = table.volume().stat(&path("files")).unwrap().inode;
        let observer = FileRef::try_inotify(0).unwrap();
        assert!(crate::linux_binder::FileTransfer::new(0, observer.clone()).is_err());
        let id = observer.poll().unwrap().id;
        let wd = linux_poll::with(|hub| hub.add_watch(id, dir, true, 0xfff)).unwrap();
        let mut other = Volume::new("org.example").unwrap();
        other.mkdir(path("files/other"), 0o700, 1).unwrap();
        let a = path("files/a");
        let b = path("files/b");
        let fd = table
            .open_private(&a, CREATE | 2, 0o600, 0, no_resize)
            .unwrap();
        let copy = table.duplicate(fd, 0, false).unwrap();
        table.close(fd).unwrap();
        assert_eq!(linux_poll::with(|hub| hub.inotify_bytes(id)), Ok(64));
        table.close(copy).unwrap();
        assert_eq!(table.volume().rename(&a, &a, true, 2), Err(17));
        table.volume().rename(&a, &b, false, 3).unwrap();
        table.volume().unlink(&b, false, 4).unwrap();
        let mut cookie = 0;
        for (mask, name) in [
            (inotify::CREATE, b'a'),
            (inotify::OPEN, b'a'),
            (inotify::CLOSE_WRITE, b'a'),
            (inotify::MOVED_FROM, b'a'),
            (inotify::MOVED_TO, b'b'),
            (inotify::DELETE, b'b'),
        ] {
            let mut bytes = [0; 32];
            assert_eq!(
                linux_poll::with(|hub| hub.peek_inotify(id, &mut bytes)),
                Ok(Some(32))
            );
            assert_eq!(bytes[..4], wd.to_le_bytes());
            assert_eq!(bytes[4..8], mask.to_le_bytes());
            assert_eq!(bytes[16], name);
            let value = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
            match mask {
                inotify::MOVED_FROM => {
                    assert_ne!(value, 0);
                    cookie = value;
                }
                inotify::MOVED_TO => assert_eq!(value, cookie),
                _ => assert_eq!(value, 0),
            }
            linux_poll::with(|hub| hub.consume_inotify(id)).unwrap();
        }
        assert_eq!(linux_poll::with(|hub| hub.inotify_bytes(id)), Ok(0));
        drop(observer);
        assert_eq!(linux_poll::with(|hub| hub.inotify_bytes(id)), Err(9));
    }

    #[test]
    fn admission_does_not_cross_users_packages_or_ancestor_permissions() {
        let mut volume = Volume::new("org.example").unwrap();
        let owned = path("files/sample");
        assert_eq!(volume.route(&owned), Ok(Some(owned.clone())));
        assert_eq!(
            volume.route(&path("/data/data/org.example/files/sample")),
            Ok(Some(owned.clone()))
        );
        assert_eq!(Volume::empty().route(&owned), Err(13));
        for other in [
            "/data/user/0/org.example2/files",
            "/data/user_de/0/other",
            "files/../escape",
        ] {
            assert_eq!(volume.route(&path(other)), Err(13));
        }
        assert_eq!(volume.route(&path("/system/bin/tool")), Ok(None));
        assert_eq!(
            volume.route(&path("/data/user/1/org.example/files")),
            Ok(None)
        );
        let ino = volume.stat(&path("files")).unwrap().inode;
        volume.chmod(ino, 0o600).unwrap();
        assert_eq!(volume.route(&owned), Err(13));
    }

    #[test]
    fn expansion_mount_hides_only_the_current_package_and_keeps_parent_inode_consistent() {
        let mut volume = Volume::new("org.example").unwrap();
        let parent = path("/storage/emulated/0/Android/obb");
        let root = volume.stat(&parent).unwrap().inode;
        let file = path("/storage/emulated/0/Android/obb/org.example/main.1.org.example.obb");
        assert_eq!(volume.route(&file), Ok(Some(file.clone())));
        volume.mount_expansions(998);
        assert_eq!(volume.route(&parent), Ok(Some(parent)));
        let (listed, count) = volume.list(root, 0, 4096).unwrap();
        assert_eq!(count, 1);
        assert_eq!(&listed[..8], &998u64.to_le_bytes());
        assert_eq!(&listed[19..30], b"org.example");
        for prefix in ["/sdcard", "/storage/self/primary", "/storage/emulated/0"] {
            let base = alloc::format!("{prefix}/Android/obb");
            let selected = path(&alloc::format!("{base}/org.example/main.1.org.example.obb"));
            assert_eq!(volume.route(&selected), Ok(None));
            assert_eq!(expansion_path(&selected), Ok(Some(file.clone())));
            assert_eq!(
                volume.route(&path(&alloc::format!("{base}/org.example"))),
                Ok(None)
            );
            let other = path(&alloc::format!("{base}/org.example2/other"));
            assert_eq!(volume.route(&other), Err(13));
            let parent = path(&alloc::format!("{base}/org.example/../other"));
            assert_eq!(volume.route(&parent), Err(13));
            assert_eq!(expansion_path(&parent), Err(13));
            let nested = path(&alloc::format!("{base}/org.example/folder/file"));
            assert_eq!(expansion_path(&nested), Err(20));
            let dir = path(&alloc::format!(
                "{base}/org.example/main.1.org.example.obb/"
            ));
            assert!(expansion_path(&dir).unwrap().unwrap().requires_directory());
            assert_eq!(Volume::empty().route(&selected), Err(13));
        }
        let cache = path("/storage/emulated/0/Android/data/org.example/cache/name");
        assert_eq!(volume.route(&cache), Ok(Some(cache)));
    }

    #[test]
    fn picture_mount_is_optional_flat_and_read_only() {
        let mut volume = Volume::new("org.example").unwrap();
        let root = volume.stat(&path("/storage/emulated/0")).unwrap().inode;
        let (initial, next) = volume.list(root, 0, 4096).unwrap();
        assert_eq!(next, 1);
        volume.mount_pictures(867);
        let (first, offset) = volume.list(root, 0, initial.len()).unwrap();
        assert_eq!((first, offset), (initial, next));
        let (added, end) = volume.list(root, next, 4096).unwrap();
        assert_eq!(&added[..8], &867u64.to_le_bytes());
        assert_eq!(&added[19..27], b"Pictures");
        assert_eq!(end, next + 1);
        assert!(volume.list(root, end, 4096).unwrap().0.is_empty());
        for alias in ["/sdcard", "/storage/self/primary", "/storage/emulated/0"] {
            let file = path(&alloc::format!("{alias}/Pictures/Bndroid/Photo_01.jpg"));
            assert_eq!(
                album_path(&file).unwrap(),
                Some(path("/storage/emulated/0/Pictures/Bndroid/Photo_01.jpg"))
            );
            assert_eq!(volume.route(&file), Err(13));
            for bad in [
                "../Android",
                "Bndroid/..",
                "Bndroid/../file",
                "Bndroid/sub/name",
                "another",
            ] {
                assert_eq!(
                    album_path(&path(&alloc::format!("{alias}/Pictures/{bad}"))),
                    Err(13)
                );
            }
        }
        assert_eq!(album_path(&path("/sdcard/PicturesElsewhere")), Ok(None));
        assert_eq!(album_path(&path("/data/user/0/app")), Ok(None));
    }

    #[test]
    fn primary_storage_is_scoped_and_aliases_share_inodes() {
        let mut volume = Volume::new("org.example").unwrap();
        assert_eq!(volume.available().1, MAX_ENTRIES - INITIAL_ENTRIES);
        let file = path("/storage/emulated/0/Android/data/org.example/files/sample");
        volume.open(&file, CREATE, 0o600, 1, no_resize).unwrap();
        for alias in ["/sdcard", "/storage/self/primary", "/storage/emulated/0"] {
            let other = path(&alloc::format!(
                "{alias}/Android/data/org.example/files/sample"
            ));
            let resolved = volume.route(&other).unwrap().unwrap();
            assert_eq!(resolved, file);
            assert_eq!(volume.stat(&resolved), volume.stat(&file));
            let other = path(&alloc::format!(
                "{alias}/Android/data/org.example/files/sample/"
            ));
            assert_eq!(
                volume.stat(&volume.route(&other).unwrap().unwrap()),
                Err(20)
            );
            assert_eq!(Volume::empty().route(&other), Err(13));
        }
        let dest = path("/storage/emulated/0/Android/data/org.example/cache/saved");
        volume.rename(&file, &dest, false, 2).unwrap();
        for target in [
            "/data/user/0/org.example/files/saved",
            "/data/user_de/0/org.example/files/saved",
            "/storage/emulated/0/Android/media/org.example/saved",
            "/storage/emulated/0/Android/obb/org.example/saved",
        ] {
            assert_eq!(volume.rename(&dest, &path(target), false, 3), Err(18));
        }
        volume.unlink(&dest, false, 4).unwrap();
        assert_eq!(volume.available().1, MAX_ENTRIES - INITIAL_ENTRIES);
    }

    #[test]
    fn emulated_ancestors_remain_read_only_and_reject_other_packages() {
        let mut volume = Volume::new("org.example").unwrap();
        for dir in VOLUME_DIRS {
            let root = Path::normalize("", dir).unwrap();
            let ino = volume.stat(&root).unwrap().inode;
            assert_eq!(volume.chmod(ino, 0o700), Err(1));
            assert_eq!(volume.unlink(&root, true, 1), Err(16));
            assert_eq!(
                volume.mkdir(Path::normalize(dir, "new").unwrap(), 0o777, 1),
                Err(13)
            );
        }
        for target in [
            "/sdcard/Android/data/org.example2/files",
            "/storage/self/primary/Android/obb/foreign",
            "/storage/emulated/0/Android/media/other",
            "/storage/emulated/1/Android/data/org.example/files",
            "/storage/emulated/0/Download/foreign",
            "/sdcard/Android/data/org.example/../foreign",
        ] {
            assert_eq!(volume.route(&path(target)), Err(13));
        }
    }

    #[test]
    fn independent_opens_and_unlinks_retain_only_live_inodes() {
        let mut table = Table::standard().unwrap();
        table.mount(Volume::new("org.example").unwrap(), 4);
        let p = path("files/data");
        let first = table
            .open_private(&p, CREATE | EXCL | 2 | CLOEXEC, 0o666, 1, no_resize)
            .unwrap();
        assert_eq!(table.fd_flags(first), Ok(1));
        assert_eq!(table.volume().stat(&p).unwrap().mode, 0o600);
        assert_eq!(
            table.open_private(&p, CREATE | EXCL, 0o600, 2, no_resize),
            Err(17)
        );
        let second = table.open_private(&p, 0, 0, 2, no_resize).unwrap();
        let alias = table.duplicate(first, 0, false).unwrap();
        table.file(first).unwrap().set_position(7);
        assert_eq!(table.file(second).unwrap().position(), 0);
        assert_eq!(table.file(alias).unwrap().position(), 7);
        let before = table.volume().stat(&p).unwrap();
        assert!(
            matches!(table.file(second).unwrap().target(), Target::Private {inode, directory:false} if inode == before.inode)
        );
        assert!(crate::linux_binder::FileTransfer::new(0, table.file(first).unwrap()).is_err());
        assert_eq!(
            table
                .volume()
                .resize(before.inode, MAX_BYTES + 1, 3, no_resize),
            Err(27)
        );
        table.volume().unlink(&p, false, 3).unwrap();
        assert_eq!(table.volume().stat(&p), Err(2));
        assert!(!table.volume().stat_inode(before.inode).unwrap().linked);
        table.open_private(&p, CREATE, 0o600, 4, no_resize).unwrap();
        assert_ne!(table.volume().stat(&p).unwrap().inode, before.inode);
        for fd in [first, second, alias] {
            table.close(fd).unwrap();
        }
        assert_eq!(
            table.volume().available().1,
            MAX_ENTRIES - INITIAL_ENTRIES - 1
        );
        assert_eq!(table.volume().stat_inode(before.inode), Err(9));
    }

    #[test]
    fn atomic_replace_and_directory_rename_preserve_relative_descriptors() {
        let mut volume = Volume::new("org.example").unwrap();
        let root = path("files");
        let source = path("files/fresh");
        let dest = path("files/old");
        let old = volume.open(&dest, CREATE, 0o600, 1, no_resize).unwrap();
        let old_ino = volume.stat(&dest).unwrap().inode;
        volume.open(&source, CREATE, 0o600, 2, no_resize).unwrap();
        let new_ino = volume.stat(&source).unwrap().inode;
        let dir = volume.stat(&root).unwrap().inode;
        assert_eq!(volume.rename(&source, &dest, true, 3), Err(17));
        assert_eq!(volume.stat(&dest).unwrap().inode, old_ino);
        assert_eq!(
            volume.rename(&root, &path("files/fresh"), false, 3),
            Err(22)
        );
        assert_eq!(volume.unlink(&root, true, 3), Err(39));
        assert_eq!(
            volume.rename(
                &source,
                &path("/data/user_de/0/org.example/files/old"),
                false,
                3
            ),
            Err(18)
        );
        volume.rename(&source, &dest, false, 3).unwrap();
        assert_eq!(volume.stat(&dest).unwrap().inode, new_ino);
        assert_eq!(volume.stat(&source), Err(2));
        assert!(!volume.stat_inode(old_ino).unwrap().linked);
        drop(old);
        volume.rename(&root, &path("renamed"), false, 4).unwrap();
        assert_eq!(volume.relative(dir, "old").unwrap(), path("renamed/old"));
        assert_eq!(volume.stat(&path("renamed/old")).unwrap().inode, new_ino);
        assert_eq!(volume.list(dir, 0, 3), Err(22));
        let (bytes, pos) = volume.list(dir, 0, 256).unwrap();
        assert_eq!(&bytes[19..23], b"old\0");
        assert_eq!(pos, 1);
        assert!(volume.list(dir, pos, 256).unwrap().0.is_empty());
        assert_eq!(volume.route(&path("renamed/old/file")), Err(20));
    }

    #[test]
    fn capacity_failures_and_failed_rename_do_not_destroy_existing_data() {
        let mut volume = Volume::new("org.example").unwrap();
        volume.mkdir(path("files/d"), 0o700, 1).unwrap();
        let file = path("files/d/test");
        volume.open(&file, CREATE, 0o600, 1, no_resize).unwrap();
        let before = volume.stat(&file).unwrap();
        let too_long = path(&"x".repeat(PATH_MAX - "data/user/0/org.example/".len()));
        assert_eq!(
            volume.rename(&path("files/d"), &too_long, false, 1),
            Err(36)
        );
        assert_eq!(volume.stat(&file).unwrap(), before);
        for n in 0..MAX_ENTRIES - INITIAL_ENTRIES - 2 {
            volume
                .open(
                    &path(&alloc::format!("files/{n}")),
                    CREATE,
                    0o600,
                    1,
                    no_resize,
                )
                .unwrap();
        }
        assert_eq!(volume.available().1, 0);
        assert_eq!(volume.mkdir(path("other"), 0o700, 1), Err(28));
        volume.unlink(&file, false, 1).unwrap();
        assert_eq!(volume.mkdir(path("other"), 0o700, 1), Ok(0));
    }
}
