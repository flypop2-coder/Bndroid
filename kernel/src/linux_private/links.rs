//! Private symlinks are data in the temporary namespace. Never hand a
//! rewritten name to the immutable rootfs, another package or a host OS.
use super::*;
use alloc::string::String;

impl Volume {
    pub fn symlink(&mut self, path: Path, target: &str, now: u64) -> Result<u64, i64> {
        // The versioned checkpoint format only has files and directories.
        if cfg!(feature = "apk-checkpoint") {
            return Err(95);
        }
        if target.is_empty() {
            return Err(2);
        }
        if target.len() > PATH_MAX {
            return Err(36);
        }
        if target.as_bytes().contains(&0) {
            return Err(22);
        }
        if self.index(path.as_str()).is_some() {
            return Err(17);
        }
        if path.requires_directory() {
            return Err(2);
        }
        self.reserve()?;
        let parent = self.parent(&path)?;
        let mut text = String::new();
        text.try_reserve_exact(target.len()).map_err(|_| 12)?;
        text.push_str(target);
        let mut entry = Entry::create(path, false, false, 0, now)?;
        entry.target = Some(text);
        self.insert(entry);
        self.entries[parent].modified = now;
        self.event(self.entries.len() - 1, inotify::CREATE, 0);
        Ok(0)
    }

    pub fn readlink(&self, inode: u64, bytes: &mut [u8]) -> Result<usize, i64> {
        let target = self.entries[self.by_inode(inode)?]
            .target
            .as_deref()
            .ok_or(22)?;
        let n = bytes.len().min(target.len());
        bytes[..n].copy_from_slice(&target.as_bytes()[..n]);
        Ok(n)
    }

    fn follow(&self, origin: &str, target: &str, tail: &str, directory: bool) -> Result<Path, i64> {
        let mut base = origin.rsplit_once('/').ok_or(13)?.0;
        let mut relative = target;
        // Accept leading ../ components only within this package. Never
        // collapse a/../b before checking whether a is itself a link.
        while let Some(next) = relative.strip_prefix("../") {
            let parent = base.rsplit_once('/').ok_or(13)?.0;
            if !mount(parent).is_some_and(|(_, rest)| rest.split('/').next() == self.package) {
                return Err(13);
            }
            base = parent;
            relative = next.trim_start_matches('/');
        }
        let mut path = Path::normalize(base, if relative.is_empty() { "." } else { relative })?;
        if !tail.is_empty() {
            path = Path::normalize(path.as_str(), tail)?;
        }
        if directory {
            path = Path::normalize(path.as_str(), ".")?;
        }
        let checked = self.canonical(&path)?.ok_or(13)?;
        // Link targets are resolved in the same writable session, with
        // all path and permission checks restarted after each substitution.
        if !mount(checked.as_str()).is_some_and(|(_, rest)| rest.split('/').next() == self.package)
        {
            return Err(13);
        }
        Ok(checked)
    }

    pub fn resolve(&self, path: &Path, follow: bool) -> Result<Option<Path>, i64> {
        let Some(mut current) = self.canonical(path)? else {
            return Ok(None);
        };
        'restart: for links in 0..=40 {
            let name = current.as_str();
            let Some((base, _)) = mount(name) else {
                return Ok(Some(current));
            };
            for at in name
                .match_indices('/')
                .map(|(i, _)| i)
                .filter(|&i| i > base.len())
                .chain(core::iter::once(name.len()))
            {
                let last = at == name.len();
                if last && !follow {
                    break;
                }
                let Some(index) = self.index(&name[..at]) else {
                    if last {
                        break;
                    } // O_CREAT resolves a dangling final target.
                    return Err(2);
                };
                let entry = &self.entries[index];
                if let Some(target) = entry.target.as_deref() {
                    if links == 40 {
                        return Err(40);
                    }
                    let tail = if last { "" } else { &name[at + 1..] };
                    current =
                        self.follow(&name[..at], target, tail, current.requires_directory())?;
                    continue 'restart;
                }
                if !last {
                    if !entry.directory {
                        return Err(20);
                    }
                    if entry.mode & 0o100 == 0 {
                        return Err(13);
                    }
                }
            }
            return Ok(Some(current));
        }
        Err(40)
    }
}

#[cfg(all(test, not(feature = "apk-checkpoint")))]
mod tests {
    use super::*;
    fn path(name: &str) -> Path {
        Path::normalize("data/user/0/org.demo", name).unwrap()
    }
    #[test]
    fn profile_locks_are_exclusive_and_dangling_links_stay_readable() {
        let mut volume = Volume::new("org.demo").unwrap();
        let key = path("files/lock");
        volume.symlink(key.clone(), "127.0.0.1:+4", 1).unwrap();
        assert_eq!(volume.symlink(key.clone(), "other", 2), Err(17));
        let stat = volume
            .stat(&volume.resolve(&key, false).unwrap().unwrap())
            .unwrap();
        assert!(stat.symlink && !stat.directory);
        let mut out = [0; 5];
        assert_eq!(volume.readlink(stat.inode, &mut out), Ok(5));
        assert_eq!(&out, b"127.0");
        let missing = volume.route(&key).unwrap().unwrap();
        assert_eq!(volume.stat(&missing), Err(2));
        volume.unlink(&key, false, 4).unwrap();
        assert_eq!(volume.stat(&key), Err(2));
    }
    #[test]
    fn chains_check_every_owner_and_never_resolve_into_the_rootfs() {
        let mut v = Volume::new("org.demo").unwrap();
        for (name, target) in [
            ("files/dir", "../cache"),
            ("files/other", "/data/user/0/org.other/cache"),
            ("first", "second"),
            ("second", "first"),
            ("sys", "/proc/self/maps"),
            ("foreign", "../../org.other/cache"),
            ("alias", "/data/data/org.demo/files/dir"),
        ] {
            v.symlink(path(name), target, 1).unwrap();
        }
        assert_eq!(
            v.route(&path("alias/a")).unwrap().unwrap().as_str(),
            path("cache/a").as_str()
        );
        for name in ["files/other", "sys", "foreign"] {
            assert_eq!(v.route(&path(name)), Err(13));
        }
        assert_eq!(v.route(&path("first")), Err(40));
        let file = v
            .open(&path("first"), PATH | 0x8000, 0, 0, |_, _| panic!())
            .unwrap();
        assert!(!file.readable() && !file.writable());
        assert!(matches!(
            v.open(&path("first"), 0x8000, 0, 0, |_, _| panic!()),
            Err(40)
        ));
        let dir = v.stat(&path("cache")).unwrap().inode;
        v.chmod(dir, 0o600).unwrap();
        assert_eq!(v.route(&path("alias/a")), Err(13));
    }
}
