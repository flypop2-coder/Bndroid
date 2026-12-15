//! GPT for raw 512-byte-sector SDK disks. Compare the two independently
//! validated directory copies before trusting a super partition's location.
use super::{Reader, SECTOR, u32le, u64le};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq)]
struct Directory {
    id: [u8; 16],
    first: u64,
    last: u64,
    entries: Vec<u8>,
}
fn copy(image: &Reader, primary: bool) -> Result<Directory> {
    let tail = image.size / SECTOR - 1;
    let (here, other) = if primary { (1, tail) } else { (tail, 1) };
    let mut header = image.block(here * SECTOR, SECTOR)?;
    ensure!(&header[..8] == b"EFI PART", "missing GPT header");
    let size = u32le(&header, 12) as usize;
    ensure!(
        u32le(&header, 8) == 0x10000 && (92..=512).contains(&size) && u32le(&header, 20) == 0,
        "unsupported GPT header"
    );
    let checksum = u32le(&header, 16);
    header[16..20].fill(0);
    ensure!(
        crc32fast::hash(&header[..size]) == checksum,
        "invalid GPT header CRC"
    );
    let first = u64le(&header, 40);
    let last = u64le(&header, 48);
    ensure!(
        u64le(&header, 24) == here
            && u64le(&header, 32) == other
            && first >= 2
            && first <= last
            && last < tail,
        "invalid GPT geometry"
    );
    let lba = u64le(&header, 72);
    let count = u32le(&header, 80);
    ensure!(
        (1..=4096).contains(&count) && u32le(&header, 84) == 128,
        "unsupported GPT entries"
    );
    let length = u64::from(count) * 128;
    let end = lba
        .checked_add(length.div_ceil(SECTOR))
        .context("GPT entry overflow")?;
    ensure!(
        if primary {
            lba >= 2 && end <= first
        } else {
            lba > last && end <= tail
        },
        "GPT entries overlap data or headers"
    );
    let entries = image.block(lba * SECTOR, length)?;
    ensure!(
        crc32fast::hash(&entries) == u32le(&header, 88),
        "invalid GPT entry CRC"
    );
    Ok(Directory {
        id: header[56..72].try_into().unwrap(),
        first,
        last,
        entries,
    })
}
pub(super) fn container(image: &Reader) -> Result<(u64, u64)> {
    let main = copy(image, true)?;
    ensure!(main == copy(image, false)?, "GPT copies disagree");
    let mut ranges = BTreeMap::new();
    let mut found = None;
    for item in main.entries.chunks_exact(128) {
        if item[..16] == [0; 16] {
            continue;
        }
        let first = u64le(item, 32);
        let last = u64le(item, 40);
        ensure!(
            first >= main.first && first <= last && last <= main.last,
            "GPT partition outside usable area"
        );
        super::reserve(&mut ranges, first, last + 1).context("overlapping GPT partitions")?;
        let units = item[56..128]
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect::<Vec<_>>();
        let label = String::from_utf16(&units).context("invalid GPT partition label")?;
        if label.trim_end_matches('\0') == "super" {
            ensure!(found.is_none(), "multiple super partitions");
            found = Some((first * SECTOR, (last - first + 1) * SECTOR));
        }
    }
    found.context("missing super partition")
}
