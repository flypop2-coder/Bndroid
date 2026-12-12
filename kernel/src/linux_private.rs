//! Session-private Android data backed by charged guest pages. The namespace
//! lives in the process descriptor table. Each inode owns one backing and
//! open descriptions retain it across unlink, atomic replacement and dup.
use crate::linux_memfd::MemoryFile;
use crate::{
    linux_fd::FileRef,
    linux_fs::{PATH_MAX, Path},
};
use alloc::vec::Vec;

mod locks;

pub const MAX_ENTRIES: usize = 256;
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
const PAGE: u64 = 4096;
const CREATE: u32 = 0x40;
const EXCL: u32 = 0x80;
const TRUNC: u32 = 0x200;
const DIRECTORY: u32 = 0x4000;
const PATH: u32 = 0x200000;
const CLOEXEC: u32 = 0x80000;

pub struct Volume {
    package: Option<&'static str>,
    entries: Vec<Entry>,
    lock_updates: u64,
    shared_maps: u64,
}

struct Entry {
    path: Option<Path>,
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
            directory,
            root,
            mode: mode & 0o700,
            modified: now,
            backing: FileRef::try_memory(b"private-data", 0)?,
            locks: locks::Ranges::default(),
        })
    }
    fn stat(&self) -> Stat {
        Stat {
            inode: self.inode(),
            directory: self.directory,
            mode: self.mode,
            length: self.length(),
            modified: self.modified,
            linked: self.path.is_some(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub inode: u64,
    pub directory: bool,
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
    pub const fn empty() -> Self {
        Self {
            package: None,
            entries: Vec::new(),
            lock_updates: 0,
            shared_maps: 0,
        }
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
        volume.entries.try_reserve_exact(8).map_err(|_| 12)?;
        for prefix in ["data/user/0", "data/user_de/0"] {
            let root = Path::normalize(prefix, package)?;
            for name in ["", "cache", "code_cache", "files"] {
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
        Ok(volume)
    }

    /// Route private mounts before immutable rootfs lookup. An ungranted
    /// process cannot even enumerate another application's private paths.
    pub fn route(&self, path: &Path) -> Result<Option<Path>, i64> {
        let name = path.as_str();
        let Some((prefix, tail)) = ["data/user/0", "data/user_de/0", "data/data"]
            .into_iter()
            .find_map(|p| child(p, name).map(|tail| (p, tail)))
        else {
            return Ok(None);
        };
        let package = self.package.ok_or(13)?;
        if tail.split('/').next() != Some(package) {
            return Err(13);
        }
        check_components(tail)?;
        // Check the searchable bit on every existing ancestor. A file
        // before the final component is always ENOTDIR.
        let base = if prefix == "data/data" {
            "data/user/0"
        } else {
            prefix
        };
        let canonical = Path::normalize(base, tail)?;
        for (at, _) in canonical
            .as_str()
            .match_indices('/')
            .filter(|(at, _)| *at > base.len())
        {
            let ancestor = self.index(&canonical.as_str()[..at]).ok_or(2)?;
            if !self.entries[ancestor].directory {
                return Err(20);
            }
            if self.entries[ancestor].mode & 0o100 == 0 {
                return Err(13);
            }
        }
        if prefix == "data/data" {
            let mut alias = canonical;
            if path.requires_directory() {
                alias = Path::normalize(alias.as_str(), ".")?;
            }
            return Ok(Some(alias));
        }
        Ok(Some(path.clone()))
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
            .iter()
            .position(|e| e.inode() == inode)
            .ok_or(9)
    }

    fn lookup(&self, path: &Path) -> Result<usize, i64> {
        let index = self.index(path.as_str()).ok_or(2)?;
        if path.requires_directory() && !self.entries[index].directory {
            return Err(20);
        }
        Ok(index)
    }

    fn index(&self, path: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e.path.as_ref().is_some_and(|p| p.as_str() == path))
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
        self.entries.try_reserve(1).map_err(|_| 12)
    }

    fn collect(&mut self) {
        self.entries
            .retain(|e| e.path.is_some() || !e.backing.only_reference());
    }

    pub fn stat(&self, path: &Path) -> Result<Stat, i64> {
        Ok(self.entries[self.lookup(path)?].stat())
    }

    pub fn stat_inode(&self, inode: u64) -> Result<Stat, i64> {
        Ok(self.entries[self.by_inode(inode)?].stat())
    }

    pub fn record_mapping(&mut self) {
        self.shared_maps = self.shared_maps.saturating_add(1);
    }
    pub fn io_counts(&self) -> (u64, u64) {
        (self.lock_updates, self.shared_maps)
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
        self.entries.push(item);
        self.entries[parent].modified = now;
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
            if flags & TRUNC != 0 {
                self.resize(item.inode(), 0, now, resize)?;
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
        self.entries.push(entry);
        self.entries[parent].modified = now;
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
        if length.div_ceil(PAGE) > free + entry.length().div_ceil(PAGE) {
            return Err(28);
        }
        let memory = entry.backing.memory().unwrap();
        if length != memory.len() {
            resize(memory, length)?;
        }
        entry.modified = now;
        Ok(0)
    }

    pub fn chmod(&mut self, inode: u64, mode: u32) -> Result<u64, i64> {
        let i = self.by_inode(inode)?;
        self.entries[i].mode = mode & 0o700;
        Ok(0)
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
        if source.as_str().starts_with("data/user/") != dest.as_str().starts_with("data/user/") {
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
        if let Some(to) = target {
            self.entries[to].path = None;
        }
        self.entries[from].path = Some(dest.clone());
        self.entries[old_parent].modified = now;
        self.entries[new_parent].modified = now;
        for (i, next) in moves {
            self.entries[i].path = Some(next);
        }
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
        for (name, item) in self
            .entries
            .iter()
            .filter_map(|e| {
                let suffix = child(path, e.path.as_ref()?.as_str())?;
                (!suffix.contains('/')).then_some((suffix, e))
            })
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
            bytes[at..at + 8].copy_from_slice(&item.inode().to_le_bytes());
            bytes[at + 8..at + 16].copy_from_slice(&(offset as u64).to_le_bytes());
            bytes[at + 16..at + 18].copy_from_slice(&(size as u16).to_le_bytes());
            bytes[at + 18] = if item.directory { 4 } else { 8 };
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
    fn no_resize(_: &MemoryFile, _: u64) -> Result<u64, i64> {
        panic!("test must not allocate guest pages")
    }
    fn path(value: &str) -> Path {
        Path::normalize("data/user/0/org.example", value).unwrap()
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
    fn independent_opens_and_unlinks_retain_only_live_inodes() {
        let mut table = Table::standard().unwrap();
        table.private = Volume::new("org.example").unwrap();
        let p = path("files/data");
        let first = table
            .open_private(&p, CREATE | EXCL | 2 | CLOEXEC, 0o666, 1, no_resize)
            .unwrap();
        assert_eq!(table.fd_flags(first), Ok(1));
        assert_eq!(table.private.stat(&p).unwrap().mode, 0o600);
        assert_eq!(
            table.open_private(&p, CREATE | EXCL, 0o600, 2, no_resize),
            Err(17)
        );
        let second = table.open_private(&p, 0, 0, 2, no_resize).unwrap();
        let alias = table.duplicate(first, 0, false).unwrap();
        table.file(first).unwrap().set_position(7);
        assert_eq!(table.file(second).unwrap().position(), 0);
        assert_eq!(table.file(alias).unwrap().position(), 7);
        let before = table.private.stat(&p).unwrap();
        assert!(
            matches!(table.file(second).unwrap().target(), Target::Private {inode, directory:false} if inode == before.inode)
        );
        assert!(crate::linux_binder::FileTransfer::new(0, table.file(first).unwrap()).is_err());
        assert_eq!(
            table
                .private
                .resize(before.inode, MAX_BYTES + 1, 3, no_resize),
            Err(27)
        );
        table.private.unlink(&p, false, 3).unwrap();
        assert_eq!(table.private.stat(&p), Err(2));
        assert!(!table.private.stat_inode(before.inode).unwrap().linked);
        table.open_private(&p, CREATE, 0o600, 4, no_resize).unwrap();
        assert_ne!(table.private.stat(&p).unwrap().inode, before.inode);
        for fd in [first, second, alias] {
            table.close(fd).unwrap();
        }
        assert_eq!(table.private.available().1, MAX_ENTRIES - 9);
        assert_eq!(table.private.stat_inode(before.inode), Err(9));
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
        for n in 0..MAX_ENTRIES - 10 {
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
