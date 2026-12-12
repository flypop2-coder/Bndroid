//! Local ContentObserver routing for Android 16 typed Uri parcels.
//! A package can only name one of its installed authorities. The adapter
//! also permits read-only observation of the static settings authority.
use crate::android_parcel::Cursor;

pub const MAX_URI: usize = 1024;

#[derive(Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Key {
    pub authority: [u8; 256],
    path: [u8; MAX_URI],
}

/// Parse a complete object-free StringUri or HierarchicalUri. Android
/// matches by authority and decoded path segments, ignoring query and
/// fragment. Refuse ambiguous user-qualified authorities and separators.
pub fn decode(bytes: &[u8]) -> Option<Key> {
    let mut input = Cursor(bytes);
    if input.word()? != 1 || !matches!(input.word()?, 1 | 3) {
        return None;
    }
    let size = usize::try_from(input.word()?).ok()?;
    if size > MAX_URI {
        return None;
    }
    let raw = input.take(size)?;
    if input.0.len() != 4 - size % 4
        || input.0.iter().any(|&b| b != 0)
        || !raw.iter().all(u8::is_ascii_graphic)
    {
        return None;
    }
    let location = raw
        .strip_prefix(b"content://")?
        .split(|&b| matches!(b, b'?' | b'#'))
        .next()?;
    let mut segments = location.split(|&b| b == b'/');
    let authority = segments.next()?;
    if authority.is_empty()
        || authority.len() >= 256
        || !authority
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(b))
    {
        return None;
    }
    let mut out = Key {
        authority: [0; 256],
        path: [0; MAX_URI],
    };
    out.authority[..authority.len()].copy_from_slice(authority);
    let mut n = 0;
    for part in segments.filter(|part| !part.is_empty()) {
        out.path[n] = b'/';
        n += 1;
        let start = n;
        let mut chars = part.iter().copied();
        while let Some(mut b) = chars.next() {
            if b == b'%' {
                let hi = char::from(chars.next()?).to_digit(16)?;
                let lo = char::from(chars.next()?).to_digit(16)?;
                b = (hi * 16 + lo) as u8;
            }
            if b == b'/' || b == b'\\' || b.is_ascii_control() {
                return None;
            }
            out.path[n] = b;
            n += 1;
        }
        let segment = &out.path[start..n];
        if matches!(segment, b"." | b"..") || core::str::from_utf8(segment).is_err() {
            return None;
        }
    }
    Some(out)
}

impl Key {
    fn path(&self) -> &[u8] {
        self.path.split(|&c| c == 0).next().unwrap_or_default()
    }

    pub fn receives(&self, changed: &Self, descendants: bool, skip_descendants: bool) -> bool {
        if self.authority != changed.authority {
            return false;
        }
        let registered = self.path();
        let event = changed.path();
        if event.len() > registered.len() {
            // A deeper change only reaches an ancestor that opted in.
            descendants && event.starts_with(registered) && event[registered.len()] == b'/'
        } else {
            // A change of a parent also invalidates more specific rows.
            !(descendants && skip_descendants)
                && registered.starts_with(event)
                && (registered == event || registered[event.len()] == b'/')
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec::Vec;

    fn parcel(uri: &str) -> Vec<u8> {
        let mut data = Vec::new();
        for word in [1, 3, uri.len() as i32] {
            data.extend(word.to_le_bytes());
        }
        data.extend(uri.as_bytes());
        data.resize((data.len() + 4) & !3, 0);
        data
    }
    fn key(uri: &str) -> Key {
        decode(&parcel(uri)).unwrap()
    }

    #[test]
    fn matches_only_at_segment_and_authority_boundaries() {
        let base = key("content://org.sample/row");
        let child = key("content://org.sample/row/12?mode=test#item");
        assert_eq!(child, key("content://org.sample//row/%31%32/"));
        assert!(!base.receives(&child, false, false));
        assert!(base.receives(&child, true, false));
        assert!(child.receives(&base, false, false));
        assert!(base.receives(&base, false, true));
        assert!(!base.receives(&base, true, true));
        assert!(!base.receives(&key("content://org.sample/rows"), true, false));
        assert!(!child.receives(&key("content://org.sample2/row"), true, false));
        assert!(key("content://org.sample").receives(&child, true, false));
        assert!(child.receives(&key("content://org.sample"), false, false));
    }

    #[test]
    fn rejects_invalid_authorities_escapes_types_and_padding() {
        for uri in [
            "content://",
            "file:///tmp/data",
            "content://1@settings/system",
            "content://a%2Eb/path",
            "content://a/%00",
            "content://a/%2f",
            "content://a/..",
            "content://a/%",
            "content://a/%c0%80",
            "content://a/\0",
        ] {
            assert!(decode(&parcel(uri)).is_none());
        }
        let mut value = parcel("content://org.sample/2");
        value[4] = 1;
        assert!(decode(&value).is_some());
        for i in 0..value.len() {
            assert!(decode(&value[..i]).is_none());
        }
        value[4] = 2;
        assert!(decode(&value).is_none());
        value[4] = 1;
        *value.last_mut().unwrap() = 1;
        assert!(decode(&value).is_none());
        assert!(decode(&parcel(&"a".repeat(MAX_URI + 1))).is_none());
    }
}
