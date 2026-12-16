//! The boot catalog understands plain USTAR, with the name and link target
//! contained in their 100-byte fields. No extensions, host uid or timestamps.
use anyhow::{Context, Result, ensure};
use bndr_sm::verified_manifest::Sha256;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufWriter, Write},
    path::Path,
};
use tempfile::NamedTempFile;

const BLOCK: usize = 512;
const RECORD: usize = 20 * BLOCK;

pub(super) fn name(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty()
            && path.len() <= 100
            && path.is_ascii()
            && !path.bytes().any(|b| b.is_ascii_control() || b == b'\\')
            && path.split('/').all(|part| !matches!(part, "" | "." | "..")),
        "invalid guest catalog path {path:?}"
    );
    Ok(())
}

pub(super) fn insert(
    files: &mut BTreeMap<String, Vec<u8>>,
    path: &str,
    data: Vec<u8>,
) -> Result<()> {
    name(path)?;
    ensure!(!files.contains_key(path), "duplicate guest file {path}");
    files.insert(path.to_owned(), data);
    Ok(())
}

#[derive(Default)]
pub(super) struct Catalog {
    pub files: BTreeMap<String, Vec<u8>>,
    pub aliases: BTreeMap<String, String>,
    pub directories: Vec<String>,
}
impl Catalog {
    pub fn count(&self) -> usize {
        self.files.len() + self.aliases.len() + self.directories.len()
    }
    pub fn add(&mut self, path: &str, data: Vec<u8>) -> Result<()> {
        insert(&mut self.files, path, data)
    }
    pub fn size(&self) -> Result<usize> {
        let mut all = BTreeSet::new();
        let mut bytes = (self.count() + 2)
            .checked_mul(BLOCK)
            .context("oversized header table")?;
        for key in self
            .files
            .keys()
            .chain(self.aliases.keys())
            .chain(self.directories.iter())
        {
            name(key)?;
            ensure!(all.insert(key), "duplicate catalog path {key}");
        }
        for dir in &self.directories {
            ensure!(dir.len() < 100, "directory exceeds USTAR name");
        }
        for (path, target) in &self.aliases {
            ensure!(target.len() <= 100, "oversized link for {path}");
            let resolved = if let Some(abs) = target.strip_prefix('/') {
                abs.to_owned()
            } else {
                let parent = path.rsplit_once('/').context("expected link parent")?.0;
                format!("{parent}/{target}")
            };
            ensure!(
                self.files.contains_key(&resolved),
                "missing link target {target}"
            );
        }
        for data in self.files.values() {
            bytes = bytes
                .checked_add(data.len().next_multiple_of(BLOCK))
                .context("archive overflow")?;
        }
        bytes
            .checked_next_multiple_of(RECORD)
            .context("record overflow")
    }

    /// Compute the hash during the write. The name becomes visible only
    /// after the entire archive has been written and length-checked.
    pub fn publish(&self, dest: &Path, limit: usize) -> Result<(usize, String)> {
        let size = self.size()?;
        ensure!(
            size <= limit,
            "rootfs of {size} bytes exceeds {limit} bytes"
        );
        let dir = dest.parent().context("missing output directory")?;
        let mut tmp = NamedTempFile::new_in(dir)?;
        let hash = self.encode(
            BufWriter::with_capacity(256 * 1024, tmp.as_file_mut()),
            size,
        )?;
        ensure!(
            tmp.as_file().metadata()?.len() == size as u64,
            "short rootfs write"
        );
        tmp.persist(dest)?;
        Ok((size, hash))
    }

    /// USTAR requires 512-byte records. Fill gaps before large payloads
    /// with ordinary small files so 4 KiB pages can refer to the original
    /// initrd. Keep every byte, path and file count unchanged.
    fn ordered_files(&self) -> Vec<(&String, &Vec<u8>)> {
        const PAGE: usize = 4096;
        const ALIGN: usize = PAGE / BLOCK;
        const LARGE: usize = 1024 * 1024;
        let mut large = Vec::new();
        let mut small: [Vec<_>; ALIGN] = Default::default();
        for file in &self.files {
            if file.1.len() >= LARGE {
                large.push(file);
            } else {
                small[(1 + file.1.len().div_ceil(BLOCK)) % ALIGN].push(file);
            }
        }
        if large.is_empty() {
            return self.files.iter().collect();
        }
        // The biggest APKs and DEX containers benefit most from alignment.
        large.sort_by_key(|(_, data)| std::cmp::Reverse(data.len()));
        let mut files = Vec::with_capacity(self.files.len());
        let mut blocks = 0;
        for file in large {
            let gap = (ALIGN - 1) - blocks % ALIGN;
            if gap != 0
                && let Some(filler) = small[gap].pop()
            {
                files.push(filler);
                blocks += gap;
            }
            files.push(file);
            blocks += 1 + file.1.len().div_ceil(BLOCK);
        }
        files.extend(small.into_iter().flatten());
        files
    }
    fn encode(&self, mut writer: impl Write, size: usize) -> Result<String> {
        let mut hash = Sha256::new();
        let mut remaining = size;
        let mut write = |bytes: &[u8]| -> Result<()> {
            remaining = remaining
                .checked_sub(bytes.len())
                .context("archive longer than plan")?;
            writer.write_all(bytes)?;
            hash.update(bytes);
            Ok(())
        };
        for (path, bytes) in self.ordered_files() {
            write(&header(path, b'0', mode(path, bytes), bytes.len(), "")?)?;
            write(bytes)?;
            write(&[0u8; BLOCK][..bytes.len().next_multiple_of(BLOCK) - bytes.len()])?;
        }
        for (path, target) in &self.aliases {
            write(&header(path, b'2', 0o777, 0, target)?)?;
        }
        for path in &self.directories {
            write(&header(&format!("{path}/"), b'5', 0o555, 0, "")?)?;
        }
        // Two end blocks plus zero padding up to the next 10 KiB record.
        ensure!(
            (2 * BLOCK..2 * BLOCK + RECORD).contains(&remaining),
            "incorrect record length"
        );
        let tail = &[0u8; 2 * BLOCK + RECORD][..remaining];
        writer.write_all(tail)?;
        hash.update(tail);
        writer.flush()?;
        Ok(crate::hex_digest(hash.finalize()))
    }
}

fn mode(path: &str, bytes: &[u8]) -> u32 {
    if (path.starts_with("data/app/")
        && path.ends_with(".so")
        && !crate::packages::arm64_shared_object(bytes))
        || path == "system/etc/runtime-data"
        || [
            "metadata/aconfig/",
            "apex/com.android.conscrypt/cacerts/",
            "storage/emulated/0/Pictures/Bndroid/",
            "system/etc/bndroid-pick-",
            "system/etc/bndroid-obb-",
            "system/etc/bndroid-document.bin",
        ]
        .iter()
        .any(|p| path.starts_with(p))
    {
        0o444
    } else {
        0o555
    }
}

fn header(path: &str, kind: u8, mode: u32, size: usize, link: &str) -> Result<[u8; BLOCK]> {
    ensure!(
        path.len() <= 100 && link.len() <= 100 && size < 1usize << 33,
        "oversized USTAR field"
    );
    let mut h = [0u8; BLOCK];
    h[..path.len()].copy_from_slice(path.as_bytes());
    h[100..107].copy_from_slice(format!("{mode:07o}").as_bytes());
    h[108..115].fill(b'0');
    h[116..123].fill(b'0');
    h[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
    h[136..147].fill(b'0');
    h[148..156].fill(b' ');
    h[156] = kind;
    h[157..157 + link.len()].copy_from_slice(link.as_bytes());
    h[257..265].copy_from_slice(b"ustar\x0000");
    let sum: u32 = h.iter().map(|v| u32::from(*v)).sum();
    h[148..154].copy_from_slice(format!("{sum:06o}").as_bytes());
    h[154] = 0;
    Ok(h)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn app_data_in_a_library_directory_is_not_executable() {
        let path = "data/app/org.sample/lib/arm64/libexample.so";
        for data in [b"CSOS".as_slice(), b"CSOP", b"dex\n", b"", b"\x7fELF"] {
            assert_eq!(mode(path, data), 0o444);
        }
        let mut elf = [0; 20];
        elf[..6].copy_from_slice(b"\x7fELF\x02\x01");
        elf[16..].copy_from_slice(&[3, 0, 183, 0]);
        assert_eq!(mode(path, &elf), 0o555);
        elf[18] = 62;
        assert_eq!(mode(path, &elf), 0o444);
    }

    #[test]
    fn canonical_names_only() {
        for invalid in [
            "",
            "/root",
            "a/../b",
            "a/",
            "a//b",
            "./a",
            "a\\b",
            "a\nb",
            "a\0",
            "abc/..",
            &"v".repeat(101),
        ] {
            assert!(name(invalid).is_err(), "{invalid:?}");
        }
        assert!(name("apex/com.android.art/javalib/core-oj.jar").is_ok());
        assert!(name(&"v".repeat(100)).is_ok());
    }
    #[test]
    fn records_have_fixed_lengths_and_valid_checksums() -> Result<()> {
        let mut tree = Catalog::default();
        tree.add("system/etc/runtime-data", vec![1; 513])?;
        tree.aliases
            .insert("system/etc/link".to_owned(), "runtime-data".to_owned());
        tree.directories.push("data".into());
        let mut bytes = Vec::new();
        let hash = tree.encode(&mut bytes, tree.size()?)?;
        assert_eq!(hash, crate::digest(&bytes));
        assert_eq!(bytes.len(), 10240);
        for (offset, kind) in [(0, b'0'), (1536, b'2'), (2048, b'5')] {
            let h = &bytes[offset..offset + BLOCK];
            assert_eq!(h[156], kind);
            let sum = u32::from_str_radix(std::str::from_utf8(&h[148..154])?, 8)?;
            let expected: u32 = h[..148]
                .iter()
                .chain(&h[156..])
                .map(|x| u32::from(*x))
                .sum();
            assert_eq!(sum, expected + 8 * 32);
        }
        assert_eq!(&bytes[100..108], b"0000444\0");
        assert!(bytes[2560..].iter().all(|v| *v == 0));
        Ok(())
    }
    #[test]
    fn capacity_rejection_does_not_publish_or_replace() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.tar");
        std::fs::write(&path, b"existing")?;
        let mut tree = Catalog::default();
        tree.add("system/bin/test", vec![1; RECORD])?;
        assert!(tree.publish(&path, RECORD).is_err());
        assert_eq!(std::fs::read(path)?, b"existing");
        assert!(tree.add("system/bin/test", vec![2]).is_err());
        tree.directories.push("system/bin/test".into());
        assert!(tree.size().is_err());
        Ok(())
    }
}
