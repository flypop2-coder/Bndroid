//! Validator for the flat Android 16 Bundle carried by a single-task Intent.
//! Only scalar wire values are admitted. The native adapter first isolates
//! the parcel with Binder's object-free marshaller.
use core::char::decode_utf16;

const MAX_KEYS: usize = 32;
pub const MAX_BYTES: usize = 16 * 1024;
const BUNDLE_MAGIC: i32 = 0x4c44_4e42;

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (value, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(value)
    }

    fn word(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn string(&mut self, limit: usize) -> Option<&'a [u8]> {
        let length = usize::try_from(self.word()?).ok()?;
        if length > limit {
            return None;
        }
        let data = self.take(length * 2)?;
        let pad = if length.is_multiple_of(2) { 4 } else { 2 };
        if self.take(pad)?.iter().any(|&b| b != 0) || decode_utf16(units(data)).any(|c| c.is_err())
        {
            return None;
        }
        Some(data)
    }
}

fn units(bytes: &[u8]) -> impl Iterator<Item = u16> + '_ {
    bytes
        .chunks_exact(2)
        .map(|u| u16::from_le_bytes([u[0], u[1]]))
}

/// Check an entire nonempty Java Bundle including its length, magic and
/// trailing hasIntent bit. Null and empty Bundles have separate encodings.
pub fn valid(bytes: &[u8]) -> bool {
    bytes.len() <= MAX_BYTES && validate(Cursor(bytes)).is_some()
}

fn validate(mut input: Cursor<'_>) -> Option<()> {
    let size = usize::try_from(input.word()?).ok()?;
    if input.word()? != BUNDLE_MAGIC || size % 4 != 0 {
        return None;
    }
    let mut map = Cursor(input.take(size)?);
    if input.word()? != 0 || !input.0.is_empty() {
        return None;
    }
    let count = usize::try_from(map.word()?).ok()?;
    if !(1..=MAX_KEYS).contains(&count) {
        return None;
    }
    let mut keys: [&[u8]; MAX_KEYS] = [&[]; MAX_KEYS];
    let mut previous_hash = i32::MIN;
    for i in 0..count {
        let key = map.string(128)?;
        if key.is_empty() || keys[..i].contains(&key) {
            return None;
        }
        // ArrayMap serializes entries in signed Java String.hashCode order.
        let hash = units(key).fold(0i32, |h, u| h.wrapping_mul(31).wrapping_add(i32::from(u)));
        if hash < previous_hash {
            return None;
        }
        keys[i] = key;
        previous_hash = hash;
        match map.word()? {
            -1 => {} // null
            0 => {
                map.string(4096)?;
            } // String
            1 | 7 => {
                map.take(4)?;
            } // Integer, Float
            6 | 8 => {
                map.take(8)?;
            } // Long, Double
            9 if matches!(map.word()?, 0 | 1) => {} // Boolean
            _ => return None,
        }
    }
    map.0.is_empty().then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn bundle(entries: &[(i32, i32, &[i32])]) -> Vec<u8> {
        let mut words = std::vec![0i32, BUNDLE_MAGIC, entries.len() as i32];
        for &(key, tag, value) in entries {
            words.extend([1, key, tag]);
            words.extend_from_slice(value);
        }
        words[0] = (words.len() as i32 - 2) * 4;
        words.push(0);
        words.into_iter().flat_map(i32::to_le_bytes).collect()
    }

    #[test]
    fn scalar_map_must_match_the_exact_wire_extent() {
        let data = bundle(&[
            (65, -1, &[]),
            (66, 0, &[2, 0x6570_8ba1, 0]),
            (67, 1, &[42]),
            (68, 6, &[1, 2]),
            (69, 7, &[0]),
            (70, 8, &[0, 0]),
            (71, 9, &[1]),
        ]);
        assert!(valid(&data));
        for end in 0..data.len() {
            assert!(!valid(&data[..end]));
        }
        let mut extra = data.clone();
        extra.extend([0; 4]);
        assert!(!valid(&extra));
        for index in [0, 4, 8, 12, 18, data.len() - 4] {
            let mut changed = data.clone();
            changed[index] ^= 1;
            assert!(!valid(&changed));
        }
    }

    #[test]
    fn reject_nested_values_bad_strings_and_noncanonical_keys() {
        for tag in [2, 3, 4, 5, 10, 11, 15, 21, 32, -2] {
            assert!(!valid(&bundle(&[(65, tag, &[0])])));
        }
        assert!(!valid(&bundle(&[(65, 0, &[1, 0xd800])])));
        assert!(!valid(&bundle(&[(65, 0, &[i32::MAX])])));
        assert!(!valid(&bundle(&[(65, 0, &[1, 0x1_0041])])));
        assert!(!valid(&bundle(&[(65, 9, &[2])])));
        assert!(!valid(&bundle(&[(65, 1, &[1]), (65, 1, &[2])])));
        assert!(!valid(&bundle(&[(66, 1, &[1]), (65, 1, &[2])])));
        let keys: [(i32, i32, &[i32]); 33] = core::array::from_fn(|i| (65 + i as i32, -1, &[][..]));
        assert!(valid(&bundle(&keys[..32])));
        assert!(!valid(&bundle(&keys)));
        assert!(!valid(&bundle(&[])));
    }
}
