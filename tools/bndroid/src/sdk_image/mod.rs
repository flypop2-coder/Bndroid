//! Offline Android SDK partition reader. Ownership of the input descriptor
//! stays with this process. No shell, mounts, or direct device access.
mod gpt;
mod logical;
pub mod originals;

use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    fs::{File, Metadata},
    io::{Seek, SeekFrom, Write},
    os::unix::fs::{FileExt, MetadataExt},
    path::Path,
};

const SECTOR: u64 = 512;
const MIB: u64 = 1024 * 1024;
pub type Partitions = BTreeMap<String, Vec<(u64, u64)>>;

// These accessors only address fields within fixed-size, checked records.
fn u32le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
fn u64le(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

/// Insert a nonempty half-open interval. The greatest start before the
/// proposed end is the only possible overlap in an already disjoint set.
fn reserve(used: &mut BTreeMap<u64, u64>, start: u64, end: u64) -> Result<()> {
    ensure!(
        start < end
            && used
                .range(..end)
                .next_back()
                .is_none_or(|(_, prior)| *prior <= start),
        "invalid or overlapping interval"
    );
    used.insert(start, end);
    Ok(())
}

struct Reader {
    file: File,
    size: u64,
    initial: Metadata,
}
impl Reader {
    fn read(&self, at: u64, buffer: &mut [u8]) -> Result<()> {
        let len = buffer.len() as u64;
        ensure!(
            len <= 4 * MIB && at <= self.size && len <= self.size - at,
            "image read outside bounds"
        );
        self.file
            .read_exact_at(buffer, at)
            .context("short image read")
    }
    fn block(&self, at: u64, len: u64) -> Result<Vec<u8>> {
        ensure!(len <= 4 * MIB, "image read exceeds metadata bound");
        let mut data = vec![0; len as usize];
        self.read(at, &mut data)?;
        Ok(data)
    }
    fn unchanged(&self) -> Result<()> {
        let state = |s: &Metadata| {
            (
                s.len(),
                s.mtime(),
                s.mtime_nsec(),
                s.ctime(),
                s.ctime_nsec(),
            )
        };
        ensure!(
            state(&self.initial) == state(&self.file.metadata()?),
            "SDK image changed during read"
        );
        Ok(())
    }
}

pub struct Image {
    disk: Reader,
    spans: Partitions,
}

impl Image {
    pub fn parse(file: File) -> Result<Self> {
        let initial = file.metadata()?;
        let size = initial.len();
        ensure!(
            initial.is_file() && (MIB..=16384 * MIB).contains(&size) && size.is_multiple_of(SECTOR),
            "unsupported SDK image size"
        );
        let disk = Reader {
            file,
            size,
            initial,
        };
        let (base, length) = gpt::container(&disk)?;
        let spans = logical::parse(&disk, base, length)?;
        disk.unchanged()?;
        Ok(Self { disk, spans })
    }
    pub fn partitions(&self) -> &Partitions {
        &self.spans
    }

    /// Copy only a validated partition to a new file. Limit memory use
    /// independent of partition size and preserve long runs of zeroes as
    /// holes. Failed reads never publish a partial destination.
    pub fn extract(&self, name: &str, destination: &Path) -> Result<()> {
        let spans = self.spans.get(name).context("missing logical partition")?;
        let length = spans.iter().map(|(_, n)| n).sum::<u64>();
        ensure!(length <= 2048 * MIB, "partition exceeds extraction bound");
        ensure!(!destination.try_exists()?, "output already exists");
        let dir = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut staged = tempfile::NamedTempFile::new_in(dir)?;
        let mut buffer = vec![0; MIB as usize];
        self.disk.unchanged()?;
        for &(offset, span) in spans {
            let mut at = offset;
            let end = offset + span;
            while at < end {
                let chunk = (end - at).min(MIB) as usize;
                let bytes = &mut buffer[..chunk];
                self.disk.read(at, bytes)?;
                if bytes.iter().all(|b| *b == 0) {
                    staged.seek(SeekFrom::Current(chunk as i64))?;
                } else {
                    staged.write_all(bytes)?;
                }
                at += chunk as u64;
            }
        }
        ensure!(
            staged.stream_position()? == length,
            "partition copy incomplete"
        );
        staged.as_file().set_len(length)?;
        staged.flush()?;
        self.disk.unchanged()?;
        staged
            .persist_noclobber(destination)
            .context("cannot create partition file")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges_are_disjoint_and_may_touch() {
        let mut set = BTreeMap::new();
        for (a, b) in [(20, 30), (4, 10), (10, 20), (33, 37)] {
            reserve(&mut set, a, b).unwrap();
        }
        for (a, b) in [
            (1, 5),
            (1, 50),
            (20, 29),
            (19, 20),
            (29, 31),
            (12, 12),
            (41, 40),
            (31, 34),
        ] {
            assert!(reserve(&mut set, a, b).is_err());
        }
        assert_eq!(set.len(), 4);
        reserve(&mut set, 30, 33).unwrap();
    }

    #[test]
    fn sparse_copies_follow_logical_order_and_do_not_clobber() {
        let file = tempfile::tempfile().unwrap();
        file.set_len(MIB * 4).unwrap();
        file.write_all_at(b"second", 4096).unwrap();
        file.write_all_at(b"first", MIB * 2).unwrap();
        let initial = file.metadata().unwrap();
        let disk = Reader {
            file,
            size: initial.len(),
            initial,
        };
        let image = Image {
            disk,
            spans: [(
                "system".into(),
                vec![(2 * MIB, 4096), (4096, 4096), (MIB, MIB)],
            )]
            .into(),
        };
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("probe.img");
        image.extract("system", &target).unwrap();
        let copy = std::fs::read(&target).unwrap();
        assert_eq!(copy.len() as u64, MIB + 8192);
        assert_eq!(&copy[..5], b"first");
        assert_eq!(&copy[4096..4102], b"second");
        assert!(copy[8192..].iter().all(|b| *b == 0));
        assert!(image.extract("system", &target).is_err());
        assert_eq!(copy, std::fs::read(target).unwrap());
        image.disk.file.set_len(64).unwrap();
        let changed = dir.path().join("changed.img");
        assert!(image.extract("system", &changed).is_err());
        assert!(!changed.exists());
    }
}
