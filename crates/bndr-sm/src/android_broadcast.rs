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
    action_words(suffix)
}

// Library actions often retain their own namespace when the containing
// APK is renamed. These names require an explicit, same-package route.
fn private_action(name: &[u8]) -> bool {
    name.len() <= MAX_NAME
        && name.contains(&b'.')
        && !name.starts_with(b"android.")
        && !name.starts_with(b"com.android.")
        && action_words(name)
}

fn action_words(name: &[u8]) -> bool {
    name.split(|c| *c == b'.').all(|word| {
        !word.is_empty()
            && word
                .iter()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'$'))
    })
}

// One length byte per action, zero marks the end. Store the full name
// so that similar actions and hash collisions cannot alias a subscription.
#[derive(Clone)]
pub struct Actions {
    bytes: [u8; CAPACITY],
}

impl Actions {
    pub const fn empty() -> Self {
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
        self.store(name, allowed(package, name))
    }

    pub fn register_private(&mut self, package: &[u8], name: &[u8]) -> Option<usize> {
        self.store(name, allowed(package, name) || private_action(name))
    }

    fn store(&mut self, name: &[u8], accepted: bool) -> Option<usize> {
        let mut used = 0;
        let mut count = 0;
        let mut found = false;
        for item in self.items() {
            count += 1;
            used += item.len() + 1;
            found |= name == item;
        }
        if found || !accepted {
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
    read_action(bytes, |name| allowed(package, name))
}

/// Only use after matching a package-directed template owned by this app.
pub fn decode_private_action(bytes: &[u8]) -> Option<usize> {
    read_action(bytes, private_action)
}

fn read_action(bytes: &[u8], accept: impl FnOnce(&[u8]) -> bool) -> Option<usize> {
    let mut data = crate::android_parcel::Cursor(bytes);
    if data.word()? != 1 {
        return None;
    }
    let size = usize::try_from(data.word()?).ok()?;
    let name = data.take(size)?;
    (accept(name) && data.0.len() == 4 - size % 4 && data.0.iter().all(|c| *c == 0)).then_some(size)
}

/// Plain package- or component-directed broadcast to an uninstalled peer. The caller
/// checks the AIDL envelope separately. Never relay this Intent or turn it
/// into an implicit local send. Validate all fields against the platform's
/// own empty external Intent except action, package and two routing flags.
pub fn absent_peer(owner: &[u8], wire: &[u8], template: &[u8]) -> bool {
    use crate::android_parcel::Cursor;
    fn string8<'a>(cursor: &mut Cursor<'a>) -> Option<&'a [u8]> {
        let n = usize::try_from(cursor.word()?).ok()?;
        if !(1..=MAX_NAME).contains(&n) {
            return None;
        }
        let bytes = cursor.take(n)?;
        cursor
            .take(4 - n % 4)?
            .iter()
            .all(|c| *c == 0)
            .then_some(bytes)
    }
    fn package_name(name: &[u8]) -> bool {
        name.contains(&b'.')
            && name.split(|c| *c == b'.').all(|part| {
                part.first().is_some_and(u8::is_ascii_alphabetic)
                    && part.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
            })
    }
    fn ascii<'a>(cursor: &mut Cursor<'_>, buf: &'a mut [u8; MAX_NAME]) -> Option<&'a [u8]> {
        let bytes = cursor.string(MAX_NAME)?;
        for (value, slot) in crate::android_parcel::units(bytes).zip(buf.iter_mut()) {
            *slot = u8::try_from(value).ok()?;
        }
        Some(&buf[..bytes.len() / 2])
    }
    fn parse(data: &[u8], plain: &[u8], owner: &[u8]) -> Option<()> {
        let mut original = Cursor(plain);
        let mut incoming = Cursor(data);
        if original.word()? != 1 || original.word()? != -1 || incoming.word()? != 1 {
            return None;
        }
        let action = string8(&mut incoming)?;
        // URI, MIME type, identifier, flags, extended flags, package.
        if incoming.take(12)? != original.take(12)?
            || original.word()? != 0
            || !matches!(incoming.word()?, 0 | 0x10 | 0x20)
            || incoming.word()? != original.word()?
            || original.word()? != -1
        {
            return None;
        }
        let mut package_buf = [0; MAX_NAME];
        let package = if incoming.0.starts_with(&(-1i32).to_le_bytes()) {
            if incoming.word()? != -1 || original.word()? != -1 {
                return None;
            }
            let pkg = ascii(&mut incoming, &mut package_buf)?;
            let mut class_buf = [0; MAX_NAME];
            let class = ascii(&mut incoming, &mut class_buf)?;
            if !action_words(class) || class.contains(&b'-') {
                return None;
            }
            pkg
        } else {
            string8(&mut incoming)?
        };
        (original.0.len() >= 32
            && original.0 == incoming.0
            && package != owner
            && package_name(package)
            && private_action(action))
        .then_some(())
    }
    !owner.is_empty() && parse(wire, template, owner).is_some()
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
    fn absent_broadcast_requires_a_distinct_package_and_a_plain_external_intent() {
        let words = |values: &[i32]| {
            values
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<_>>()
        };
        let suffix = words(&[-1, 0, 0, 0, 0, -2, -1, 0, 0]);
        let mut template = words(&[1, -1, 0, -1, -1, 0, 0, -1]);
        template.extend(&suffix);
        let make = |action: &[u8], target: &[u8], flags| {
            let mut bytes = wire(action);
            bytes.extend(words(&[0, -1, -1, flags, 0]));
            bytes.extend(&wire(target)[4..]);
            bytes.extend(&suffix);
            bytes
        };
        let accepted = |bytes: &[u8]| absent_peer(b"org.app", bytes, &template);
        for flag in [0, 16, 32] {
            let bytes = make(b"org.library.QUERY", b"org.missing", flag);
            assert!(accepted(&bytes));
            for end in 0..bytes.len() {
                assert!(!accepted(&bytes[..end]));
            }
            for at in [0, 4, 25, 28, 44, 48, 63, 64, bytes.len() - 1] {
                let mut altered = bytes.clone();
                altered[at] ^= 128;
                assert!(!accepted(&altered));
            }
        }
        for target in [
            "org.app",
            "",
            "org..other",
            ".org",
            "org.1app",
            "foo",
            "pkg.a/b",
        ] {
            assert!(!accepted(&make(b"org.app.TEST", target.as_bytes(), 0)));
        }
        for action in [
            "android.intent.action.TIME_TICK",
            "org..name",
            "",
            "org.\0name",
        ] {
            assert!(!accepted(&make(action.as_bytes(), b"org.other", 0)));
        }
        assert!(!accepted(&make(b"org.app.TEST", b"org.other", 1)));
    }

    #[test]
    fn absent_component_checks_both_utf16_fields_and_complete_template() {
        fn make(package: &str, class: &str) -> Vec<u8> {
            let mut intent = wire(b"org.lib.REFRESH");
            for word in [0i32, -1, -1, 0, 4, -1] {
                intent.extend(word.to_le_bytes());
            }
            for value in [package, class] {
                let units = value.encode_utf16();
                intent.extend((units.clone().count() as i32).to_le_bytes());
                intent.extend(units.flat_map(u16::to_le_bytes));
                intent.resize((intent.len() + 5) & !3, 0);
            }
            for word in [0i32, 0, 0, 0, -2, -1, 0, 0] {
                intent.extend(word.to_le_bytes());
            }
            intent
        }
        let template = [1i32, -1, 0, -1, -1, 0, 4, -1, -1, 0, 0, 0, 0, -2, -1, 0, 0]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect::<Vec<_>>();
        let accepted = |data: &[u8]| absent_peer(b"org.app", data, &template);
        let mut good = make("org.peer", "Receiver");
        assert!(accepted(&good));
        assert!(accepted(&make("org.missing", "org.lib.Foo$Receiver")));
        assert!(!accepted(&make("org.app", "Receiver")));
        assert!(!accepted(&make("org.peer", "")));
        assert!(!accepted(&make("org.peer", "Bad/Receiver")));
        assert!(!accepted(&make("org.peer", "Bad\0Receiver")));
        assert!(!accepted(&make("org..peer", "Receiver")));
        for end in 0..good.len() {
            assert!(!accepted(&good[..end]));
        }
        good.extend(0i32.to_le_bytes());
        assert!(!accepted(&good));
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
