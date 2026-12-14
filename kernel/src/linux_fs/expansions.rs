//! Map two fixed USTAR keys to an application's read-only Android expansion directory.
//! Long Android paths borrow the paired path record in the immutable boot archive.
//! No allocation or userspace pathname is needed during early boot.
use super::{Archive, ArchiveError, Kind, Node, PATH_MAX};
use crate::linux_launch::valid_package;
use crate::linux_private::OBB;

const KEYS: [(&str, &str, &str); 2] = [
    (
        "main",
        "system/etc/bndroid-obb-main",
        "system/etc/bndroid-obb-main.path",
    ),
    (
        "patch",
        "system/etc/bndroid-obb-patch",
        "system/etc/bndroid-obb-patch.path",
    ),
];

fn validate<'a>(
    node: Node<'a>,
    role: &str,
    package: &str,
    version: u64,
) -> Result<&'a str, ArchiveError> {
    let path = core::str::from_utf8(node.data).map_err(|_| ArchiveError::Path)?;
    if node.kind != Kind::File || node.mode != 0o444 || path.len() >= PATH_MAX {
        return Err(ArchiveError::Format);
    }
    // Match each delimiter independently so a prefix of a package is never sufficient.
    let number = path
        .strip_prefix(OBB)
        .and_then(|s| s.strip_prefix('/'))
        .and_then(|s| s.strip_prefix(package))
        .and_then(|s| s.strip_prefix('/'))
        .and_then(|s| s.strip_prefix(role))
        .and_then(|s| s.strip_prefix('.'))
        .and_then(|s| s.strip_suffix(".obb"))
        .and_then(|s| s.strip_suffix(package))
        .and_then(|s| s.strip_suffix('.'))
        .ok_or(ArchiveError::Path)?;
    if number.starts_with('0')
        || !number.bytes().all(|b| b.is_ascii_digit())
        || number
            .parse::<u32>()
            .map_or(true, |n| u64::from(n) > version.min(i32::MAX as u64))
    {
        return Err(ArchiveError::Path);
    }
    Ok(path)
}

impl Archive<'_> {
    /// Only publish after verifying the complete pair. The caller binds the
    /// package and version from the same boot record used by the app manager.
    pub fn mount_expansions(
        &mut self,
        package: &str,
        version: u64,
    ) -> Result<(usize, usize), ArchiveError> {
        if !valid_package(package) || self.node(OBB).is_some() {
            return Err(ArchiveError::Path);
        }
        let mut paths = [None; 2];
        let mut bytes = 0usize;
        let mut files = 0usize;
        for (index, (role, key, path_key)) in KEYS.iter().copied().enumerate() {
            match (self.exact(key), self.exact(path_key)) {
                (None, None) => continue,
                (Some(blob), Some(location))
                    if blob.kind == Kind::File && blob.mode == 0o444 && !blob.data.is_empty() =>
                {
                    paths[index] = Some(validate(location, role, package, version)?);
                    bytes = bytes
                        .checked_add(blob.data.len())
                        .ok_or(ArchiveError::Overflow)?;
                    files += 1;
                }
                _ => return Err(ArchiveError::Format),
            }
        }
        if files == 0 {
            return Ok((0, 0));
        }
        if bytes > 128 * 1024 * 1024 {
            return Err(ArchiveError::Overflow);
        }
        // Discard the path records from the namespace. Keep original inode
        // numbers and pack remaining entries before inserting any virtual nodes.
        let mut next = 0;
        for index in 0..self.count {
            let mut node = self.entries[index].take().expect("dense boot catalog");
            if KEYS.iter().any(|&(_, _, path_key)| node.path == path_key) {
                continue;
            }
            for (i, &(_, key, _)) in KEYS.iter().enumerate() {
                if node.path == key {
                    node.path = paths[i].expect("paired expansion path");
                    break;
                }
            }
            self.entries[next] = Some(node);
            next += 1;
        }
        self.count = next;
        self.validate_namespace()?;
        Ok((files, bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_fs::Path;
    use alloc::format;

    fn entry<'a>(name: &'a str, data: &'a [u8], inode: u64) -> Node<'a> {
        Node {
            path: name,
            data,
            inode,
            mode: 0o444,
            kind: Kind::File,
        }
    }

    #[test]
    fn old_main_and_new_patch_are_mounted_with_full_names_and_distinct_inodes() {
        let package = "org.bndroid.sample.extra.long.package.identifier.for.readers";
        let main = format!("{OBB}/{package}/main.1.{package}.obb");
        let patch = format!("{OBB}/{package}/patch.12.{package}.obb");
        assert!(main.len() > 100);
        let mut catalog = Archive::empty();
        catalog
            .insert(entry(KEYS[0].2, main.as_bytes(), 17))
            .unwrap();
        catalog.insert(entry(KEYS[0].1, b"mountain", 18)).unwrap();
        catalog.insert(entry("system/font", b"font", 19)).unwrap();
        catalog.insert(entry(KEYS[1].1, b"bay", 20)).unwrap();
        catalog
            .insert(entry(KEYS[1].2, patch.as_bytes(), 21))
            .unwrap();
        assert_eq!(catalog.mount_expansions(package, 12), Ok((2, 11)));
        assert_eq!(catalog.len(), 3);
        for (_, key, path_key) in KEYS {
            assert!(catalog.exact(key).is_none() && catalog.exact(path_key).is_none());
        }
        for (path, bytes, ino) in [
            (main.as_str(), b"mountain".as_slice(), 18),
            (&patch, b"bay", 20),
            ("system/font", b"font", 19),
        ] {
            let n = catalog
                .resolve(&Path::normalize("", path).unwrap(), true)
                .unwrap();
            assert_eq!((n.data, n.mode, n.inode), (bytes, 0o444, ino));
        }
        let children = catalog.children(&format!("{OBB}/{package}")).unwrap();
        assert_eq!(children.len(), 4);
        assert_eq!(children[2].0, format!("main.1.{package}.obb"));
        assert_eq!(children[3].0, format!("patch.12.{package}.obb"));
        assert!(catalog.mount_expansions(package, 12).is_err());
    }

    #[test]
    fn expansion_namespace_is_bound_and_cannot_substitute_a_path_or_version() {
        let valid = format!("{OBB}/org.demo/main.2.org.demo.obb");
        for location in [
            "system/preview.apk",
            "storage/emulated/0/Android/obb/org.demo/../main.2.org.demo.obb",
            "storage/emulated/0/Android/obb/org.demo2/main.2.org.demo.obb",
            "storage/emulated/0/Android/obb/org.demo/main.2.org.demo2.obb",
            "storage/emulated/0/Android/obb/org.demo/main.02.org.demo.obb",
            "storage/emulated/0/Android/obb/org.demo/main.+2.org.demo.obb",
            "storage/emulated/0/Android/obb/org.demo/patch.2.org.demo.obb",
            "storage/emulated/0/Android/obb/org.demo/main.13.org.demo.obb",
        ] {
            let mut catalog = Archive::empty();
            catalog
                .insert(entry(KEYS[0].2, location.as_bytes(), 16))
                .unwrap();
            catalog.insert(entry(KEYS[0].1, b"main", 17)).unwrap();
            assert!(catalog.mount_expansions("org.demo", 12).is_err());
            assert!(catalog.exact(KEYS[0].1).is_some());
        }
        for missing in [KEYS[0].1, KEYS[0].2] {
            let mut catalog = Archive::empty();
            catalog
                .insert(entry(missing, valid.as_bytes(), 16))
                .unwrap();
            assert!(catalog.mount_expansions("org.demo", 12).is_err());
        }
        let mut catalog = Archive::empty();
        assert_eq!(catalog.mount_expansions("org.demo", 12), Ok((0, 0)));
        catalog
            .insert(entry(KEYS[0].2, valid.as_bytes(), 16))
            .unwrap();
        catalog
            .insert(Node {
                mode: 0o555,
                ..entry(KEYS[0].1, b"main", 17)
            })
            .unwrap();
        assert!(catalog.mount_expansions("org.demo", 12).is_err());
    }
}
