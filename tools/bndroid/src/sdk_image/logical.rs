//! Android liblp slot zero on a single device, with linear, read-only
//! extents. Offsets in the metadata tables are relative to the super
//! partition, not the outer disk.
use super::{Partitions, Reader, SECTOR, u32le, u64le};
use anyhow::{Context, Result, ensure};
use bndr_sm::verified_manifest::sha256;
use std::collections::BTreeMap;

const BLOCK: u64 = 4096;
const AREA: u64 = 3 * BLOCK;

fn checksum(record: &[u8], field: usize) -> Result<()> {
    let mut zero = record.to_vec();
    zero[field..field + 32].fill(0);
    ensure!(
        sha256(&zero) == record[field..field + 32],
        "invalid Android partition header checksum"
    );
    Ok(())
}

fn records(blob: &[u8], at: usize, width: usize) -> Result<Vec<&[u8]>> {
    let length = u32le(blob, at + 4) as usize;
    let size = u32le(blob, at + 8) as usize;
    ensure!(size == width && length <= 4096, "invalid metadata layout");
    let start = u32le(blob, at) as usize;
    let table = &blob[u32le(blob, 8) as usize..];
    let data = table
        .get(start..start + length * width)
        .context("invalid metadata table bounds")?;
    Ok(data.chunks_exact(width).collect())
}

fn directory(image: &Reader, base: u64, length: u64) -> Result<(Vec<u8>, u64)> {
    ensure!(length >= AREA, "truncated super partition");
    let geometry = image.block(base + BLOCK, BLOCK)?;
    ensure!(
        geometry == image.block(base + 2 * BLOCK, BLOCK)?,
        "liblp geometry copies disagree"
    );
    ensure!(
        u32le(&geometry, 0) == 0x616c_4467 && u32le(&geometry, 4) == 52,
        "unsupported liblp geometry"
    );
    checksum(&geometry[..52], 8)?;
    let max = u64::from(u32le(&geometry, 40));
    let slots = u64::from(u32le(&geometry, 44));
    ensure!(
        (SECTOR..=4 * 1024 * 1024).contains(&max)
            && max.is_multiple_of(SECTOR)
            && (1..=4).contains(&slots)
            && u32le(&geometry, 48) == BLOCK as u32,
        "unsupported liblp geometry limits"
    );
    let reserved = AREA + 2 * slots * max;
    ensure!(reserved <= length, "truncated metadata area");
    let mut data = image.block(base + AREA, max)?;
    ensure!(
        data == image.block(base + AREA + slots * max, max)?,
        "liblp slot-zero copies disagree"
    );
    let version = u32le(&data, 4);
    let minor = version >> 16;
    let size = u32le(&data, 8) as usize;
    ensure!(
        u32le(&data, 0) == 0x414c_5030
            && version & 65535 == 10
            && minor <= 2
            && size == if minor == 2 { 256 } else { 128 },
        "unsupported metadata version"
    );
    checksum(&data[..size], 12)?;
    let table = u32le(&data, 44) as usize;
    ensure!(
        table <= data.len() - size && sha256(&data[size..size + table]) == data[48..80],
        "invalid liblp table checksum"
    );
    data.truncate(size + table);
    let mut ranges = BTreeMap::new();
    for field in [80, 92, 104, 116] {
        let first = u64::from(u32le(&data, field));
        let span = u64::from(u32le(&data, field + 4)) * u64::from(u32le(&data, field + 8));
        ensure!(
            first <= table as u64 && span <= table as u64 - first,
            "invalid table extent"
        );
        if span > 0 {
            super::reserve(&mut ranges, first, first + span).context("overlapping liblp tables")?;
        }
    }
    Ok((data, reserved))
}

pub(super) fn parse(image: &Reader, base: u64, length: u64) -> Result<Partitions> {
    let (directory, reserved) = directory(image, base, length)?;
    let entries = records(&directory, 80, 52)?;
    let extents = records(&directory, 92, 24)?;
    let groups = records(&directory, 104, 48)?;
    let devices = records(&directory, 116, 64)?;
    ensure!(
        devices.len() == 1,
        "only single-device super images are supported"
    );
    let first = u64le(devices[0], 0);
    let size = u64le(devices[0], 16);
    ensure!(
        size <= length && first >= reserved.div_ceil(SECTOR) && first <= size / SECTOR,
        "invalid liblp block device"
    );
    let mut result = Partitions::new();
    let mut occupied = BTreeMap::new();
    for partition in entries {
        let field = std::str::from_utf8(&partition[..36])?;
        let name = field.trim_end_matches('\0');
        ensure!(
            !name.is_empty()
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && !result.contains_key(name)
                && u32le(partition, 36) == 1,
            "unsupported logical partition"
        );
        let start = u32le(partition, 40) as usize;
        let count = u32le(partition, 44) as usize;
        let group = u32le(partition, 48) as usize;
        ensure!(
            group < groups.len()
                && count > 0
                && count <= extents.len()
                && start <= extents.len() - count,
            "invalid logical extent list"
        );
        let mut spans = Vec::new();
        for extent in &extents[start..start + count] {
            let blocks = u64le(extent, 0);
            let lba = u64le(extent, 12);
            ensure!(
                u32le(extent, 8) == 0
                    && u32le(extent, 20) == 0
                    && blocks > 0
                    && blocks.is_multiple_of(8)
                    && lba >= first
                    && lba <= size / SECTOR
                    && blocks <= size / SECTOR - lba,
                "unsupported or out-of-bounds logical extent"
            );
            super::reserve(&mut occupied, lba, lba + blocks)
                .context("overlapping logical extents")?;
            spans.push((base + lba * SECTOR, blocks * SECTOR));
        }
        result.insert(name.to_owned(), spans);
    }
    ensure!(!result.is_empty(), "empty logical partition directory");
    Ok(result)
}
