//! The original file is opened once. A caller can replace its name without
//! changing the privately staged bytes used for validation and installation.
use anyhow::{Context, Result, ensure};
use bndr_sm::verified_manifest::Sha256;
use rustix::fs::{Mode, OFlags, open};
use serde::Serialize;
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(super) struct Source {
    pub file: File,
    pub size: u64,
    modified: SystemTime,
}
impl Source {
    pub fn open(path: &Path, limit: u64, reason: &'static str) -> Result<Self> {
        let fd = open(
            path,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW,
            Mode::empty(),
        )
        .context("Invalid APK member")?;
        let file = File::from(fd);
        let stat = file.metadata()?;
        ensure!(stat.is_file(), "Invalid APK member");
        ensure!((1..=limit).contains(&stat.len()), reason);
        Ok(Self {
            file,
            size: stat.len(),
            modified: stat.modified()?,
        })
    }
    pub fn confirm(&self) -> Result<()> {
        let after = self.file.metadata()?;
        ensure!(
            after.len() == self.size && after.modified()? == self.modified,
            "Input changed during staging"
        );
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub struct Snapshot {
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
}

pub(super) fn copy(mut input: impl Read, size: u64, path: &Path) -> Result<Snapshot> {
    let mut file = File::create_new(path)?;
    let mut hash = Sha256::new();
    let mut left = size;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let count = input.read(&mut buf)?;
        if count == 0 {
            break;
        }
        left = left
            .checked_sub(count as u64)
            .context("Input changed during staging")?;
        file.write_all(&buf[..count])?;
        hash.update(&buf[..count]);
    }
    ensure!(left == 0, "Input changed during staging");
    Ok(Snapshot {
        path: path.to_path_buf(),
        size,
        sha256: crate::hex_digest(hash.finalize()),
    })
}

pub fn capture(source: &Path, target: &Path, limit: u64) -> Result<Snapshot> {
    let mut input = Source::open(source, limit, "APK exceeds the temporary rootfs budget")?;
    let staged = copy(&mut input.file, input.size, target)?;
    input.confirm()?;
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};
    #[test]
    fn bounded_and_non_overwriting() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let (path, link, target) = (dir.join("input"), dir.join("link"), dir.join("out"));
        let bytes = vec![17; 1024 * 1024 + 23];
        fs::write(&path, &bytes).unwrap();
        symlink(&path, &link).unwrap();
        let size = bytes.len() as u64;
        assert!(capture(&link, &target, size).is_err());
        assert!(capture(&path, &target, size - 1).is_err());
        let staged = capture(&path, &target, size).unwrap();
        fs::write(&path, b"other").unwrap();
        assert!(capture(&path, &target, size).is_err());
        assert_eq!(staged.sha256, crate::digest(&bytes));
        assert_eq!(fs::read(target).unwrap(), bytes);
    }
}
