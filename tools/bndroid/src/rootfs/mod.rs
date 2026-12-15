//! Assemble the immutable guest catalog. The Android emulator, kernel
//! launch and application lifecycle are separate concerns.
mod application;
mod arguments;
mod art;
mod inventory;
mod payload;
mod ustar;
mod webview;
pub use art::{art, cache_launch};
mod bionic;
use anyhow::{Context, Result, ensure};
pub use bionic::bionic;
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;
use ustar::Catalog;

const MIB: usize = 1024 * 1024;

fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let file = fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let info = file.metadata()?;
    ensure!(
        info.is_file() && info.len() <= max as u64,
        "invalid size or type: {}",
        path.display()
    );
    let mut bytes = Vec::with_capacity(info.len() as usize);
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == info.len(),
        "input changed during read: {}",
        path.display()
    );
    Ok(bytes)
}

fn json(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&read(path, 8 * MIB)?)?)
}

fn verified(path: &Path, receipt: &Value, max: usize) -> Result<Vec<u8>> {
    let size = receipt["size"].as_u64().context("missing file length")?;
    ensure!(
        size <= max as u64,
        "input exceeds budget: {}",
        path.display()
    );
    let bytes = read(path, size as usize)?;
    ensure!(
        bytes.len() == size as usize && receipt["sha256"] == crate::digest(&bytes),
        "runtime input changed since extraction: {}",
        path.display()
    );
    Ok(bytes)
}
fn publish(path: &Path, data: &[u8]) -> Result<()> {
    let mut temp = NamedTempFile::new_in(path.parent().context("missing parent")?)?;
    temp.write_all(data)?;
    temp.persist(path)?;
    Ok(())
}
fn receipt(output: &Path, value: &Value) -> Result<()> {
    let mut record = serde_json::to_vec_pretty(value)?;
    record.push(b'\n');
    publish(&output.with_extension("json"), &record)
}

fn arm64(data: &[u8]) -> bool {
    data.starts_with(b"\x7fELF\x02\x01") && data.get(18..20) == Some(b"\xb7\0")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn frozen_inputs_are_checked_before_use() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("input");
        fs::write(&file, b"verified")?;
        let record = json!({"size":8,"sha256":crate::digest(b"verified")});
        assert_eq!(verified(&file, &record, 8)?, b"verified");
        assert!(verified(&file, &record, 7).is_err());
        fs::write(&file, b"replaced")?;
        assert!(verified(&file, &record, 8).is_err());
        assert!(!arm64(b"\x7fELF\x02\x01"));
        Ok(())
    }
}
