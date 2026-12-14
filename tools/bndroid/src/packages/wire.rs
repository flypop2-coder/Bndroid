//! Fixed-schema protobuf reader for the integer and bytes fields in toc.pb.
//! No descriptors, recursion, unknown targeting dimensions or megabyte strings.
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;

pub(super) const INVALID: &str = "Invalid APK device index";
pub(super) const UNSUPPORTED: &str = "Unsupported APK device targeting";

fn varint(data: &mut &[u8]) -> Result<u32> {
    let mut value = 0;
    for shift in (0..=28).step_by(7) {
        let (&byte, rest) = data.split_first().context(INVALID)?;
        *data = rest;
        ensure!(shift != 28 || byte <= 15, INVALID);
        value |= u32::from(byte & 127) << shift;
        if byte < 128 {
            ensure!(byte != 0 || shift == 0, INVALID);
            return Ok(value);
        }
    }
    bail!(INVALID)
}

#[derive(Default)]
pub(super) struct Fields<'a> {
    words: BTreeMap<u32, u32>,
    bytes: BTreeMap<u32, Vec<&'a [u8]>>,
}
impl<'a> Fields<'a> {
    pub fn get(&self, n: u32) -> &'a [u8] {
        self.all(n).first().copied().unwrap_or_default()
    }
    pub fn has(&self, n: u32) -> bool {
        self.bytes.contains_key(&n) || self.words.contains_key(&n)
    }
    pub fn all(&self, n: u32) -> &[&'a [u8]] {
        self.bytes.get(&n).map_or(&[], Vec::as_slice)
    }
    pub fn int(&self, n: u32) -> u32 {
        self.words.get(&n).copied().unwrap_or_default()
    }
}
pub(super) fn parse<'a>(
    mut data: &'a [u8],
    blobs: &[u32],
    ints: &[u32],
    repeated: &[u32],
) -> Result<Fields<'a>> {
    let mut fields = Fields::default();
    while !data.is_empty() {
        let tag = varint(&mut data)?;
        let (key, wire) = (tag >> 3, tag & 7);
        ensure!(
            key != 0 && (!fields.has(key) || repeated.contains(&key)),
            INVALID
        );
        ensure!(blobs.contains(&key) || ints.contains(&key), UNSUPPORTED);
        let value = varint(&mut data)?;
        if wire == 2 && blobs.contains(&key) {
            let (bytes, rest) = data.split_at_checked(value as usize).context(INVALID)?;
            let items = fields.bytes.entry(key).or_default();
            ensure!(items.len() < 128, INVALID);
            items.push(bytes);
            data = rest;
        } else if wire == 0 && ints.contains(&key) {
            fields.words.insert(key, value);
        } else {
            bail!(INVALID)
        }
    }
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_input_is_bounded() {
        for raw in [
            &[0][..],
            &[128; 5],
            &[138, 0, 0],
            &[10, 4, 0],
            &[8, 1],
            &[10, 255, 255, 255, 255, 16],
            &[10, 0].repeat(129),
        ] {
            assert!(parse(raw, &[1], &[], &[1]).is_err());
        }
        assert_eq!(
            parse(&[10, 0, 10, 1, 42], &[1], &[], &[1]).unwrap().all(1),
            [&[][..], &[42][..]]
        );
        assert!(parse(&[10, 0, 10, 1, 42], &[1], &[], &[]).is_err());
    }
}
