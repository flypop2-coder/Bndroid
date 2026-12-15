//! Validator for the flat Android 16 Bundle carried by a single-task Intent.
//! Most calls accept only scalar wire values. At initial Activity launch
//! the manager may also allow one embedded copy of the installed entry
//! intent. All inputs are isolated with Binder's object-free marshaller.
use crate::android_parcel::{Cursor, units};

const MAX_KEYS: usize = 32;
pub const MAX_BYTES: usize = 16 * 1024;
const BUNDLE_MAGIC: i32 = 0x4c44_4e42;

/// Check an entire nonempty Java Bundle including its length, magic and
/// trailing hasIntent bit. Null and empty Bundles have separate encodings.
pub fn valid(bytes: &[u8]) -> bool {
    bytes.len() <= MAX_BYTES && validate(Cursor(bytes), None, None).is_some()
}

/// In a session with no widget hosts Android returns an empty int[] for
/// every provider. This exact Bundle cannot name a widget or carry any
/// additional extras, nested objects or Intent capabilities.
pub fn empty_widget_update(bytes: &[u8]) -> bool {
    fn parse(mut input: Cursor<'_>) -> Option<()> {
        let size = usize::try_from(input.word()?).ok()?;
        if input.word()? != BUNDLE_MAGIC || size % 4 != 0 {
            return None;
        }
        let mut map = Cursor(input.take(size)?);
        (input.word()? == 0
            && input.0.is_empty()
            && map.word()? == 1
            && units(map.string(32)?).eq("appWidgetIds".encode_utf16())
            && map.word()? == 18
            && map.word()? == 0
            && map.0.is_empty())
        .then_some(())
    }
    bytes.len() <= 96 && parse(Cursor(bytes)).is_some()
}

/// Only the text value crosses a paired task boundary. Validate the exact
/// Framework Bundle shape, including its final hasIntent bit. The receiver
/// supplies action, MIME type, flags, destination and referrer independently.
pub fn share_text(bytes: &[u8]) -> bool {
    fn parse(mut input: Cursor<'_>) -> Option<()> {
        let size = usize::try_from(input.word()?).ok()?;
        if input.word()? != BUNDLE_MAGIC || size % 4 != 0 {
            return None;
        }
        let mut map = Cursor(input.take(size)?);
        if input.word()? != 0
            || !input.0.is_empty()
            || map.word()? != 1
            || !units(map.string(64)?).eq("android.intent.extra.TEXT".encode_utf16())
            || map.word()? != 0
        {
            return None;
        }
        let value = map.string(8000)?;
        (!value.is_empty() && units(value).all(|c| c != 0) && map.0.is_empty()).then_some(())
    }
    bytes.len() <= MAX_BYTES && parse(Cursor(bytes)).is_some()
}

/// Only a startup call can carry an embedded Intent. The trusted template
/// comes from the verified launcher's Framework encoding, excluding its
/// typed-object presence word. No nested objects, grants or extra flags.
pub fn startup<'a>(bytes: &'a [u8], prefix: &[u8], suffix: &[u8]) -> Option<&'a [u8]> {
    if bytes.len() > MAX_BYTES || prefix.is_empty() || suffix.is_empty() {
        return None;
    }
    validate(Cursor(bytes), Some((prefix, suffix)), None)?
}

/// Direct activity-to-activity delivery within one installed process.
/// The manager never instantiates the app class. The caller must first
/// verify an explicit destination, an object-free Parcel, and no grants.
/// This validator must not be used for results, broadcasts or relays.
pub fn local_activity(bytes: &[u8], package: &str) -> bool {
    !package.is_empty()
        && bytes.len() <= MAX_BYTES
        && validate(Cursor(bytes), None, Some(package)).is_some()
}

fn application_class(raw: &[u8], package: &str) -> bool {
    // Optimizers can move private Parcelable classes into the default
    // package. Qualified names must use the installed package boundary.
    let qualified = units(raw).any(|c| c == u16::from(b'.'));
    let mut name = units(raw);
    if qualified {
        for expected in package.encode_utf16().chain([u16::from(b'.')]) {
            if name.next() != Some(expected) {
                return false;
            }
        }
    }
    let mut first = true;
    for c in name {
        match u8::try_from(c) {
            Ok(b'.') if !first => first = true,
            Ok(b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$') => first = false,
            Ok(b'0'..=b'9') if !first => (),
            _ => return false,
        }
    }
    !first
}

fn validate<'a>(
    mut input: Cursor<'a>,
    template: Option<(&[u8], &[u8])>,
    local: Option<&str>,
) -> Option<Option<&'a [u8]>> {
    validate_inner(&mut input, template, local, 0).filter(|_| input.0.is_empty())
}

fn validate_inner<'a>(
    input: &mut Cursor<'a>,
    template: Option<(&[u8], &[u8])>,
    local: Option<&str>,
    depth: u8,
) -> Option<Option<&'a [u8]>> {
    let size = usize::try_from(input.word()?).ok()?;
    if depth > 0 && size == 0 {
        return Some(None);
    }
    if input.word()? != BUNDLE_MAGIC || size % 4 != 0 {
        return None;
    }
    let mut map = Cursor(input.take(size)?);
    let has_intent = input.word()?;
    if has_intent != i32::from(template.is_some()) {
        return None;
    }
    let count = usize::try_from(map.word()?).ok()?;
    if !(1..=MAX_KEYS).contains(&count) {
        return None;
    }
    let mut keys: [&[u8]; MAX_KEYS] = [&[]; MAX_KEYS];
    let mut previous_hash = i32::MIN;
    let mut nested = None;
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
        let tag = map.word()?;
        match tag {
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
            3 if local.is_some() && depth < 3 => {
                validate_inner(&mut map, None, local, depth + 1)?;
            }
            5 if local.is_some() => {
                i16::try_from(map.word()?).ok()?;
            }
            20 if local.is_some() => {
                i8::try_from(map.word()?).ok()?;
            }
            29 if local.is_some() => {
                u16::try_from(map.word()?).ok()?;
            }
            13 | 14 | 18 | 19 | 23 | 28 | 30..=32 if local.is_some() => {
                let count = usize::try_from(map.word()?).ok()?;
                match tag {
                    13 => {
                        map.take(count)?;
                        if map.take((4 - count % 4) % 4)?.iter().any(|&b| b != 0) {
                            return None;
                        }
                    }
                    14 => {
                        if count > 256 {
                            return None;
                        }
                        for _ in 0..count {
                            if map.0.starts_with(&(-1i32).to_le_bytes()) {
                                map.word()?;
                            } else {
                                map.string(4096)?;
                            }
                        }
                    }
                    19 | 28 => {
                        map.take(count.checked_mul(8)?)?;
                    }
                    23 | 30 | 31 => {
                        for _ in 0..count {
                            let v = map.word()?;
                            match tag {
                                23 if !matches!(v, 0 | 1) => return None,
                                30 if i16::try_from(v).is_err() => return None,
                                31 if u16::try_from(v).is_err() => return None,
                                _ => {}
                            }
                        }
                    }
                    _ => {
                        map.take(count.checked_mul(4)?)?;
                    }
                }
            }
            4 if local.is_some() => {
                let length = usize::try_from(map.word()?).ok()?;
                if !length.is_multiple_of(4) {
                    return None;
                }
                let mut object = Cursor(map.take(length)?);
                if !application_class(object.string(255)?, local?) {
                    return None;
                }
                // Its remaining private data is length-delimited. Preserve
                // those bytes for the exact same class loader.
            }
            4 if nested.is_none() => {
                let (prefix, suffix) = template?;
                let length = usize::try_from(map.word()?).ok()?;
                let mut item = Cursor(map.take(length)?);
                if !units(item.string(64)?).eq("android.content.Intent".encode_utf16()) {
                    return None;
                }
                let extras = item.0.strip_prefix(prefix)?.strip_suffix(suffix)?;
                if extras != (-1i32).to_le_bytes() && !valid(extras) {
                    return None;
                }
                nested = Some(key);
            }
            9 if matches!(map.word()?, 0 | 1) => {} // Boolean
            _ => return None,
        }
    }
    map.0.is_empty().then_some(nested)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[test]
    fn widget_updates_are_typed_and_empty() {
        let mut data = Vec::new();
        for word in [44, BUNDLE_MAGIC, 1, 12] {
            data.extend(word.to_le_bytes());
        }
        data.extend("appWidgetIds".encode_utf16().flat_map(u16::to_le_bytes));
        for word in [0i32, 18, 0, 0] {
            data.extend(word.to_le_bytes())
        }
        assert!(empty_widget_update(&data));
        assert!(!valid(&data));
        for index in 0..data.len() {
            let mut changed = data.clone();
            changed[index] ^= 1;
            assert!(!empty_widget_update(&changed));
        }
        data.push(0);
        assert!(!empty_widget_update(&data));
    }

    #[test]
    fn share_is_one_string_with_no_extra_capabilities() {
        fn item(key: &str, value: &str) -> Vec<u8> {
            let mut data = Vec::new();
            for word in [0, BUNDLE_MAGIC, 1] {
                data.extend(word.to_le_bytes());
            }
            for s in [key, value] {
                data.extend((s.encode_utf16().count() as i32).to_le_bytes());
                data.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
                data.resize((data.len() + 5) & !3, 0);
                if s == key {
                    data.extend(0_i32.to_le_bytes());
                }
            }
            let size = (data.len() - 8) as i32;
            data[..4].copy_from_slice(&size.to_le_bytes());
            data.extend(0_i32.to_le_bytes());
            data
        }
        let name = "android.intent.extra.TEXT";
        let mut data = item(name, "a中 한국어 日本語🌻");
        assert!(share_text(&data));
        assert!(share_text(&item(name, &"a".repeat(8000))));
        for invalid in ["", "a\0b", &"x".repeat(8001)] {
            assert!(!share_text(&item(name, invalid)));
        }
        assert!(!share_text(&item("android.intent.extra.STREAM", "file")));
        for i in 0..data.len() {
            assert!(!share_text(&data[..i]));
        }
        let n = data.len();
        data[n - 4] = 1;
        assert!(!share_text(&data));
        data[n - 4] = 0;
        data[8] = 2;
        assert!(!share_text(&data));
    }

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
    fn app_objects_stay_in_explicit_local_deliveries() {
        let make = |class: &str, adjust: i32| {
            let mut bytes = (class.encode_utf16().count() as i32).to_le_bytes().to_vec();
            bytes.extend(class.encode_utf16().flat_map(u16::to_le_bytes));
            bytes.resize((bytes.len() + 5) & !3, 0);
            bytes.extend(17i32.to_le_bytes());
            let mut values = std::vec![bytes.len() as i32 + adjust];
            values.extend(
                bytes
                    .chunks_exact(4)
                    .map(|x| i32::from_le_bytes(x.try_into().unwrap())),
            );
            bundle(&[(97, 4, &values)])
        };
        for class in ["org.app.Options", "org.app.ui.State$Mode", "z4"] {
            let data = make(class, 0);
            assert!(local_activity(&data, "org.app"));
            assert!(!valid(&data));
            for end in 0..data.len() {
                assert!(!local_activity(&data[..end], "org.app"));
            }
            for adjust in [-4, -1, 1, 4] {
                assert!(!local_activity(&make(class, adjust), "org.app"));
            }
        }
        for class in [
            "",
            "org.app.",
            "org.application.Mode",
            "org.app..State",
            "android.content.Intent",
            "java.util.Date",
            "org.app.bad/name",
        ] {
            assert!(!local_activity(&make(class, 0), "org.app"));
        }
    }

    #[test]
    fn startup_only_accepts_one_verified_entry_with_scalar_extras() {
        let prefix = 1234i32.to_le_bytes();
        let suffix = 5678i32.to_le_bytes();
        let encode = |name: &str, extra: &[u8], twice: bool| {
            let mut body = (name.len() as i32).to_le_bytes().to_vec();
            body.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
            body.extend([0; 2]);
            body.resize(body.len().next_multiple_of(4), 0);
            body.extend(prefix);
            body.extend(extra);
            body.extend(suffix);
            let mut words = std::vec![body.len() as i32];
            words.extend(
                body.chunks_exact(4)
                    .map(|b| i32::from_le_bytes(b.try_into().unwrap())),
            );
            let entries = [(65, 4, &words[..]), (66, 4, &words[..])];
            let mut data = bundle(&entries[..if twice { 2 } else { 1 }]);
            let end = data.len() - 4;
            data[end..].copy_from_slice(&1i32.to_le_bytes());
            data
        };
        let scalar = bundle(&[(90, 9, &[1])]);
        let entry = encode("android.content.Intent", &scalar, false);
        assert_eq!(startup(&entry, &prefix, &suffix), Some(&[65, 0][..]));
        assert!(!valid(&entry));
        for end in 0..entry.len() {
            assert!(startup(&entry[..end], &prefix, &suffix).is_none());
        }
        assert!(startup(&entry, &suffix, &suffix).is_none());
        assert!(startup(&entry, &prefix, &prefix).is_none());
        for rejected in [
            encode("android.content.Intent", &entry, false),
            encode("android.content.Intent", &scalar, true),
            encode("android.content.Other", &scalar, false),
            encode("android.content.Intent", &[0; 8], false),
            scalar,
        ] {
            assert!(startup(&rejected, &prefix, &suffix).is_none());
        }
    }

    #[test]
    fn nested_local_bundles_and_arrays_require_exact_lengths_and_domains() {
        let words = |v: Vec<u8>| {
            v.chunks_exact(4)
                .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
                .collect::<Vec<_>>()
        };
        let child = words(bundle(&[(65, 13, &[2, 0x201]), (66, 18, &[2, 17, 19])]));
        let top = bundle(&[
            (65, 3, &child),
            (66, 23, &[2, 0, 1]),
            (67, 14, &[2, -1, 1, 84]),
        ]);
        assert!(local_activity(&top, "org.example"));
        assert!(!valid(&top));
        for end in 0..top.len() {
            assert!(!local_activity(&top[..end], "org.example"));
        }
        for (tag, value) in [
            (13, &[1, 256][..]),
            (14, &[257][..]),
            (23, &[1, 2][..]),
            (18, &[2, 1][..]),
            (19, &[i32::MAX][..]),
        ] {
            assert!(!local_activity(&bundle(&[(65, tag, value)]), "org.example"));
        }
        let mut nested = child;
        for _ in 0..3 {
            nested = words(bundle(&[(65, 3, &nested)]));
        }
        assert!(!local_activity(&bundle(&[(65, 3, &nested)]), "org.example"));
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
