//! Local ContentObserver routing and same-package Activity data on Android 16.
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
    if input.word()? != 1 {
        return None;
    }
    uri_body(input.0, false)
}

/// The typed Intent prefix ends immediately after the null MIME type and
/// identifier. Uri.writeToParcel has no separate presence word here.
/// The manager still matches flags, component, extras and caller identity.
pub fn activity_data(bytes: &[u8]) -> Option<Key> {
    let mut input = Cursor(bytes);
    if input.word()? != 1 {
        return None;
    }
    let size = input.word()?;
    let mut quick_contact = false;
    if size != -1 {
        let len = usize::try_from(size).ok()?;
        let action = input.take(len)?;
        match action {
            b"android.intent.action.VIEW" | b"android.intent.action.EDIT" => {}
            b"android.provider.action.QUICK_CONTACT"
            | b"com.android.contacts.action.QUICK_CONTACT" => {
                quick_contact = true;
            }
            _ => return None,
        }
        if input.take(4 - len % 4)?.iter().any(|&b| b != 0) {
            return None;
        }
    }
    let uri = input.take(input.0.len().checked_sub(8)?)?;
    if input.word()? != -1 || input.word()? != -1 {
        return None;
    }
    let key = uri_body(uri, true)?;
    if quick_contact && (!key.is_contacts() || !key.path().starts_with(b"/contacts/")) {
        return None;
    }
    Some(key)
}

/// A private, same-package navigation route with no action, MIME type,
/// identifier, provider access, query or external handler.
pub fn app_route(bytes: &[u8]) -> bool {
    fn read(input: &mut Cursor<'_>) -> Option<()> {
        if input.word()? != 1 || input.word()? != -1 || input.word()? != 1 {
            return None;
        }
        let size = usize::try_from(input.word()?).ok()?;
        if size > MAX_URI {
            return None;
        }
        let rest = input.take(size)?.strip_prefix(b"app://")?;
        if !rest.split(|&b| b == b'/').all(|s| {
            !s.is_empty()
                && s != b"."
                && s != b".."
                && s.iter()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(b))
        }) {
            return None;
        }
        if input.take(4 - size % 4)?.iter().any(|&x| x != 0)
            || input.word()? != -1
            || input.word()? != -1
        {
            return None;
        }
        input.0.is_empty().then_some(())
    }
    read(&mut Cursor(bytes)).is_some()
}

/// Navigation data for an already verified, explicit, same-process
/// Activity. No intent resolution, file access or URI grant follows from
/// this check. In particular, content:// must use the provider checks.
pub fn local_link(bytes: &[u8]) -> bool {
    read_link(bytes, None)
}

/// VIEW is only delivered to the explicitly named, installed Activity.
/// Unlike app-specific links it cannot select an arbitrary scheme.
pub fn web_view(bytes: &[u8]) -> bool {
    read_link(bytes, Some(b"android.intent.action.VIEW"))
}

fn read_link(bytes: &[u8], action: Option<&[u8]>) -> bool {
    fn read(mut input: Cursor<'_>, action: Option<&[u8]>) -> Option<()> {
        if input.word()? != 1 {
            return None;
        }
        if let Some(action) = action {
            if input.word()? != action.len() as i32
                || input.take(action.len())? != action
                || input.take(4 - action.len() % 4)?.iter().any(|&b| b != 0)
            {
                return None;
            }
        } else if input.word()? != -1 {
            return None;
        }
        if !matches!(input.word()?, 1 | 3) {
            return None;
        }
        let size = usize::try_from(input.word()?).ok()?;
        if !(1..=MAX_URI).contains(&size) {
            return None;
        }
        let value = core::str::from_utf8(input.take(size)?).ok()?;
        if input.take(4 - size % 4)?.iter().any(|&v| v != 0)
            || input.word()? != -1
            || input.word()? != -1
            || !input.0.is_empty()
        {
            return None;
        }
        valid_link(value, action.is_some())
    }
    read(Cursor(bytes), action).is_some()
}

/// Inline web panels transfer just a URL. Never forward the source Intent,
/// selectors, cookies, caller-supplied headers or URI grants to the panel.
pub fn panel_url(value: &str) -> bool {
    value.len() <= MAX_URI && valid_link(value, true).is_some()
}

fn valid_link(value: &str, web: bool) -> Option<()> {
    let (scheme, location) = value.split_once("://")?;
    if web && !matches!(scheme, "http" | "https") {
        return None;
    }
    let mut chars = scheme.bytes();
    if !chars.next()?.is_ascii_alphabetic()
        || scheme.len() > 64
        || !chars.all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b))
        || [
            "content",
            "file",
            "android.resource",
            "android-app",
            "intent",
            "data",
            "javascript",
            "blob",
            "about",
            "jar",
            "ftp",
            "tel",
            "sms",
            "mailto",
            "market",
        ]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
    {
        return None;
    }
    let host = location.split(['/', '?', '#']).next()?;
    if host.is_empty()
        || host.len() > 255
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    {
        return None;
    }
    if location
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return None;
    }
    let mut data = location.bytes();
    while let Some(b) = data.next() {
        if b == b'%' {
            let hi = char::from(data.next()?).to_digit(16)?;
            let lo = char::from(data.next()?).to_digit(16)?;
            if (hi * 16 + lo) < 32 || hi * 16 + lo == 127 {
                return None;
            }
        }
    }
    Some(())
}

fn uri_body(bytes: &[u8], activity: bool) -> Option<Key> {
    let mut input = Cursor(bytes);
    if !matches!(input.word()?, 1 | 3) {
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
    // Observers ignore query and fragment. Activity data preserves the
    // original bytes. Only an explicit local contacts directory is allowed.
    if activity
        && raw
            .iter()
            .position(|&b| matches!(b, b'?' | b'#'))
            .is_some_and(|index| {
                !raw.starts_with(b"content://com.android.contacts/")
                    || &raw[index..] != b"?directory=0"
            })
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
    fn is_contacts(&self) -> bool {
        self.authority.split(|&c| c == 0).next() == Some(b"com.android.contacts".as_slice())
    }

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
    fn intent(action: Option<&str>, uri: &str) -> Vec<u8> {
        let mut bytes = 1i32.to_le_bytes().to_vec();
        bytes.extend(action.map_or(-1, |s| s.len() as i32).to_le_bytes());
        if let Some(value) = action {
            bytes.extend(value.as_bytes());
            bytes.resize((bytes.len() + 4) & !3, 0);
        }
        bytes.extend(&parcel(uri)[4..]);
        bytes.extend([0xff; 8]);
        bytes
    }

    #[test]
    fn explicit_web_view_is_limited_to_well_formed_web_locations() {
        let action = Some("android.intent.action.VIEW");
        let url = "https://example.org/doc?locale=ja#top";
        let good = intent(action, url);
        assert!(panel_url(url));
        assert!(!panel_url(&std::format!(
            "https://example.org/{}",
            "a".repeat(MAX_URI)
        )));
        assert!(web_view(&good));
        assert!(web_view(&intent(action, "http://localhost/")));
        assert!(!web_view(&intent(None, url)));
        assert!(!web_view(&intent(Some("android.intent.action.EDIT"), url)));
        for i in 0..good.len() {
            assert!(!web_view(&good[..i]));
        }
        for bad in [
            "reader://view/foo",
            "file://host/doc",
            "content://a.b/p",
            "https://a@b",
            "https://a/%0a",
        ] {
            assert!(!web_view(&intent(action, bad)));
            assert!(!panel_url(bad));
        }
    }
    #[test]
    fn explicit_navigation_accepts_queries_without_granting_an_authority() {
        for uri in [
            "reader://view/document?link=https%3A%2F%2Fexample.org%2Fterms",
            "https://example.org/doc?locale=ja#top",
        ] {
            let b = intent(None, uri);
            assert!(local_link(&b));
            assert!(!local_link(&intent(
                Some("android.intent.action.VIEW"),
                uri
            )));
            for n in 0..b.len() {
                assert!(!local_link(&b[..n]));
            }
            assert!(activity_data(&b).is_none());
        }
        for bad in [
            "content://org.app/list",
            "FILE://root/path",
            "intent://route",
            "data://uri",
            "javascript://entry",
            "http://user@host/path",
            "app://",
            "app://./test",
            "app://a/\\x",
            "app://a/%00",
            "app://a/%1",
            "app://x/%xx",
            "app://a b",
        ] {
            assert!(!local_link(&intent(None, bad)), "{bad}");
        }
    }

    #[test]
    fn activity_data_keeps_the_local_authority_and_decoded_path() {
        let uri = "content://org.example.notes/entry/%31";
        for action in [
            None,
            Some("android.intent.action.VIEW"),
            Some("android.intent.action.EDIT"),
        ] {
            let mut value = intent(action, uri);
            assert_eq!(
                activity_data(&value).unwrap(),
                key("content://org.example.notes/entry/1")
            );
            let tag = value.len() - parcel(uri).len() - 4;
            value[tag] = 1;
            assert_eq!(activity_data(&value).unwrap(), key(uri));
            for i in 0..value.len() {
                assert!(activity_data(&value[..i]).is_none());
            }
            value[tag] = 2;
            assert!(activity_data(&value).is_none());
        }
    }

    #[test]
    fn quick_contact_only_accepts_personal_contacts() {
        let uri = "content://com.android.contacts/contacts/lookup/local-1/1";
        for action in [
            "android.provider.action.QUICK_CONTACT",
            "com.android.contacts.action.QUICK_CONTACT",
        ] {
            assert_eq!(activity_data(&intent(Some(action), uri)).unwrap(), key(uri));
            let local = std::format!("{uri}?directory=0");
            assert_eq!(
                activity_data(&intent(Some(action), &local)).unwrap(),
                key(uri)
            );
            for bad in [
                "content://other/contacts/1",
                "content://com.android.contacts/contacts_corp/1",
                "content://com.android.contacts/contacts/1?directory=1",
                "content://com.android.contacts/contacts/1?directory=0&directory=1",
                "content://com.android.contacts/contacts/1?directory=0#fragment",
                "content://com.android.contacts/contacts/1%2f2",
            ] {
                assert!(activity_data(&intent(Some(action), bad)).is_none());
            }
        }
        assert!(activity_data(&intent(None, "content://other/contacts/1?directory=0")).is_none());
    }

    #[test]
    fn activity_data_requires_exact_action_uri_and_null_metadata() {
        let uri = "content://com.android.contacts/contacts/2";
        let view = Some("android.intent.action.VIEW");
        for action in [
            "android.intent.action.SEND",
            "",
            "android.intent.action.VIEW\0",
            "example",
        ] {
            assert!(activity_data(&intent(Some(action), uri)).is_none());
        }
        for data in [
            "file:///tmp/card",
            "content://1@work/2",
            "content://org/a%2fb",
            "content://org/2?other",
            "content://org/2#id",
            "content://org/..",
        ] {
            assert!(activity_data(&intent(view, data)).is_none());
        }
        let value = intent(view, uri);
        for at in [0, 4, 34, 35, value.len() - 8, value.len() - 4] {
            let mut bad = value.clone();
            bad[at] ^= 1;
            assert!(activity_data(&bad).is_none());
        }
        let mut long = value;
        long.extend([0xff; 4]);
        assert!(activity_data(&long).is_none());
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
