//! Action-only filters for the attached Android application. Unknown system
//! actions are not local subscriptions. No app can synthesize platform events.
const CAPACITY: usize = 4096;
const MAX_COUNT: usize = 64;
const MAX_NAME: usize = 255;

pub fn allowed(package: &[u8], name: &[u8]) -> bool {
    if package.is_empty() || name.len() > MAX_NAME || name.starts_with(b"android.intent.") {
        return false;
    }
    let Some(suffix) = name
        .strip_prefix(package)
        .and_then(|s| s.strip_prefix(b"."))
    else {
        return false;
    };
    suffix.split(|c| *c == b'.').all(|word| {
        !word.is_empty()
            && word
                .iter()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'$'))
    })
}

// One length byte per action, zero marks the end. Store the full name
// so that similar actions and hash collisions cannot alias a subscription.
#[repr(C)]
pub struct Actions {
    bytes: [u8; CAPACITY],
}

impl Actions {
    #[cfg(test)]
    const fn empty() -> Self {
        Self {
            bytes: [0; CAPACITY],
        }
    }

    fn items(&self) -> impl Iterator<Item = &[u8]> {
        let mut bytes = self.bytes.as_slice();
        core::iter::from_fn(move || {
            let (&len, rest) = bytes.split_first()?;
            if len == 0 {
                return None;
            }
            let (name, tail) = rest.split_at_checked(len.into())?;
            bytes = tail;
            Some(name)
        })
    }

    pub fn contains(&self, name: &[u8]) -> bool {
        self.items().any(|item| item == name)
    }

    /// Ignore unrelated platform actions, including those handled separately
    /// by the system clock and battery controller. Reject a full local filter.
    pub fn register(&mut self, package: &[u8], name: &[u8]) -> Option<usize> {
        let mut used = 0;
        let mut count = 0;
        let mut found = false;
        for item in self.items() {
            count += 1;
            used += item.len() + 1;
            found |= name == item;
        }
        if found || !allowed(package, name) {
            return Some(count);
        }
        if count >= MAX_COUNT || used + 1 + name.len() > CAPACITY {
            return None;
        }
        self.bytes[used] = name.len() as u8;
        self.bytes[used + 1..used + 1 + name.len()].copy_from_slice(name);
        Some(count + 1)
    }
}

/// A typed Intent begins with the object-present word and an action encoded
/// with Parcel.writeString8. No embedded NULs or hidden bytes in the padding.
pub fn decode_action(package: &[u8], bytes: &[u8]) -> Option<usize> {
    let mut data = crate::android_parcel::Cursor(bytes);
    if data.word()? != 1 {
        return None;
    }
    let size = usize::try_from(data.word()?).ok()?;
    let name = data.take(size)?;
    (allowed(package, name) && data.0.len() == 4 - size % 4 && data.0.iter().all(|c| *c == 0))
        .then_some(size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn wire(s: &[u8]) -> Vec<u8> {
        let mut bytes = 1i32.to_le_bytes().to_vec();
        bytes.extend((s.len() as i32).to_le_bytes());
        bytes.extend(s);
        bytes.resize(bytes.len() + 4 - s.len() % 4, 0);
        bytes
    }

    #[test]
    fn names_require_an_exact_package_boundary_and_clean_ascii() {
        for name in [
            "pkg",
            "pkg.",
            "pkg..event",
            "pkg.event.",
            "pkg.a/b",
            "pkg.a\0b",
            "pkg.a b",
            "pkg.字",
            "pkg2.A",
            "other.pkg.A",
        ] {
            assert!(!allowed(b"pkg", name.as_bytes()));
        }
        assert!(!allowed(b"android", b"android.intent.action.TIME_TICK"));
        assert!(!allowed(
            b"android.intent",
            b"android.intent.action.BATTERY_CHANGED"
        ));
        assert!(allowed(b"test.app", b"test.app.ACTION_CHANGED.v2"));
    }

    #[test]
    fn actions_reject_nulls_truncation_and_bad_padding() {
        for s in ["app.A", "app.BB", "app.CCC", "app.DDDD"] {
            let mut data = wire(s.as_bytes());
            assert_eq!(decode_action(b"app", &data), Some(s.len()));
            for n in 0..data.len() {
                assert_eq!(decode_action(b"app", &data[..n]), None);
            }
            data.push(0);
            assert_eq!(decode_action(b"app", &data), None);
            data.pop();
            *data.last_mut().unwrap() = 1;
            assert_eq!(decode_action(b"app", &data), None);
        }
        let mut data = wire(b"app.A");
        data[0] = 0;
        assert_eq!(decode_action(b"app", &data), None);
        data[0] = 1;
        data[4..8].copy_from_slice(&(-1i32).to_le_bytes());
        assert_eq!(decode_action(b"app", &data), None);
    }

    #[test]
    fn registration_unions_filters_and_deduplicates_at_capacity() {
        let mut actions = Actions::empty();
        assert_eq!(actions.register(b"p", b"other.A"), Some(0));
        for n in 0..MAX_COUNT {
            let key = std::format!("p.{n}");
            assert_eq!(actions.register(b"p", key.as_bytes()), Some(n + 1));
        }
        assert_eq!(actions.register(b"p", b"p.1"), Some(MAX_COUNT));
        assert_eq!(actions.register(b"p", b"p.64"), None);
        assert!(actions.contains(b"p.63"));
        assert!(!actions.contains(b"p.64"));
        assert!(!actions.contains(b"p."));
    }

    #[test]
    fn packed_filter_handles_the_last_byte_and_rejects_overflow() {
        let mut actions = Actions::empty();
        let mut name = [b'a'; MAX_NAME];
        name[1] = b'.';
        for n in 0..16 {
            name[2] = b'A' + n;
            assert_eq!(actions.register(b"a", &name), Some(usize::from(n) + 1));
        }
        assert!(actions.contains(&name));
        assert_eq!(actions.register(b"a", b"a.other"), None);
        assert_eq!(actions.register(b"a", &name), Some(16));
    }
}
