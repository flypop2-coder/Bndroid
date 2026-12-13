//! Android 16 ClipData.newPlainText wire contract. Only a single flat item
//! with no payload other than text may be retained in the session.
use crate::android_parcel::{Cursor, units};

pub const MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Layout {
    /// Both lengths include the typed object's presence word. The native
    /// adapter validates the caller suffix and never copies it into replies.
    pub description: i32,
    pub clip: i32,
    pub has_text: bool,
}

fn expect(input: &mut Cursor<'_>, expected: i32) -> Option<()> {
    (input.word()? == expected).then_some(())
}

// Android JNI String8 can encode NUL and paired UTF-16 surrogates using
// modified UTF-8. Accept these and ordinary UTF-8, never a lone surrogate.
fn valid_string8(mut bytes: &[u8]) -> bool {
    loop {
        match core::str::from_utf8(bytes) {
            Ok(value) => return !value.as_bytes().contains(&0),
            Err(error) => {
                if bytes[..error.valid_up_to()].contains(&0) {
                    return false;
                }
                bytes = match &bytes[error.valid_up_to()..] {
                    [0xc0, 0x80, rest @ ..]
                    | [
                        0xed,
                        0xa0..=0xaf,
                        0x80..=0xbf,
                        0xed,
                        0xb0..=0xbf,
                        0x80..=0xbf,
                        rest @ ..,
                    ] => rest,
                    _ => return false,
                };
            }
        }
    }
}

fn text(input: &mut Cursor<'_>, nullable: bool) -> Option<bool> {
    let kind = input.word()?;
    let size = input.word()?;
    if kind == 1 && size == -1 && nullable {
        return Some(false);
    }
    let size = usize::try_from(size).ok()?;
    let value = input.take(size)?;
    if !valid_string8(value) || input.take(4 - size % 4)?.iter().any(|&b| b != 0) {
        return None;
    }
    match kind {
        1 => {}
        0 => expect(input, 0)?, // Editable subsequence with no ParcelableSpan
        _ => return None,
    }
    Some(size != 0)
}

/// Validate one complete, nonempty TextUtils CharSequence after the AIDL
/// presence word has been consumed. The notification service supplies no
/// spans, callbacks or other objects to a text overlay.
pub fn plain_text(bytes: &[u8]) -> bool {
    let mut input = Cursor(bytes);
    bytes.len() <= 4096 && text(&mut input, false) == Some(true) && input.0.is_empty()
}

/// Parse only the typed ClipData prefix. A valid suffix must be checked by
/// the service for this operation and may never contain Binder objects.
pub fn decode(bytes: &[u8]) -> Option<Layout> {
    if bytes.len() > MAX_BYTES || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut input = Cursor(bytes);
    expect(&mut input, 1)?;
    text(&mut input, true)?;
    expect(&mut input, 1)?; // one MIME type
    if !units(input.string(10)?).eq("text/plain".encode_utf16()) {
        return None;
    }
    expect(&mut input, -1)?; // no PersistableBundle
    input.take(8)?; // caller timestamp is replaced by the service
    expect(&mut input, 0)?; // no styled text
    if !matches!(input.word()?, 1 | 2) {
        return None;
    }
    expect(&mut input, 0)?; // empty confidence Bundle
    let description = (bytes.len() - input.0.len()) as i32;
    expect(&mut input, 0)?; // no icon
    expect(&mut input, 1)?; // item count
    let has_text = text(&mut input, false)?;
    expect(&mut input, -1)?; // no HTML
    for _ in 0..5 {
        // Intent, IntentSender, URI, ActivityInfo and TextLinks
        expect(&mut input, 0)?;
    }
    Some(Layout {
        description,
        clip: (bytes.len() - input.0.len()) as i32,
        has_text,
    })
}

/// A cross-process snapshot is a complete ClipData object. AIDL identity
/// suffixes, padding after the last field and extra objects are forbidden.
pub fn complete(bytes: &[u8]) -> bool {
    decode(bytes).is_some_and(|layout| layout.clip as usize == bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn words(data: &mut Vec<u8>, values: &[i32]) {
        data.extend(values.iter().copied().flat_map(i32::to_le_bytes));
    }

    #[test]
    fn snapshots_exclude_suffixes_and_truncated_or_non_text_items() {
        for editable in [true, false] {
            let mut value = plain("41 件 · 記録 · 메모 📝".as_bytes(), editable);
            let extent = decode(&value).unwrap().clip as usize;
            value.truncate(extent);
            assert!(complete(&value));
            assert!(!complete(&value[..extent - 4]));
            words(&mut value, &[1, 0]);
            assert!(!complete(&value));
            value.truncate(extent);
            value[extent - 12] = 1;
            assert!(!complete(&value));
        }
    }

    fn plain(body: &[u8], editable: bool) -> Vec<u8> {
        let mut data = Vec::new();
        words(&mut data, &[1, 1, -1, 1, 10]);
        data.extend("text/plain".encode_utf16().flat_map(u16::to_le_bytes));
        words(
            &mut data,
            &[
                0,
                -1,
                0,
                0,
                0,
                1,
                0,
                0,
                1,
                i32::from(!editable),
                body.len() as i32,
            ],
        );
        data.extend(body);
        data.resize(data.len() + 4 - body.len() % 4, 0);
        if editable {
            words(&mut data, &[0]);
        }
        words(&mut data, &[-1, 0, 0, 0, 0, 0]);
        data
    }

    #[test]
    fn overlay_text_rejects_null_empty_styled_and_trailing_data() {
        for value in [[1, 2, 0x4241], [0, 2, 0x4241]] {
            let mut data = Vec::new();
            words(&mut data, &value);
            if value[0] == 0 {
                words(&mut data, &[0]);
            }
            assert!(plain_text(&data));
            assert!(!plain_text(&data[..data.len() - 1]));
            words(&mut data, &[0]);
            assert!(!plain_text(&data));
        }
        for invalid in [[1, -1, 0, 0], [1, 0, 0, 0], [0, 1, 65, 11], [0, 1, 255, 0]] {
            let mut data = Vec::new();
            words(&mut data, &invalid);
            assert!(!plain_text(&data));
        }
    }

    #[test]
    fn description_and_item_stop_before_identity() {
        for value in [
            b"".as_slice(),
            "随手记\n🙂".as_bytes(),
            b"\xc0\x80\xed\xa0\xbd\xed\xb9\x82",
        ] {
            for editable in [true, false] {
                let mut bytes = plain(value, editable);
                let layout = Layout {
                    description: 68,
                    clip: bytes.len() as i32,
                    has_text: !value.is_empty(),
                };
                for end in 0..bytes.len() {
                    assert_eq!(decode(&bytes[..end]), None);
                }
                words(&mut bytes, &[123, 234]);
                assert_eq!(decode(&bytes), Some(layout));
            }
        }
    }

    #[test]
    fn nested_payloads_invalid_lengths_and_nontext_are_rejected() {
        let bytes = plain(b"hi", true);
        for at in [
            0, 4, 8, 12, 16, 20, 40, 44, 56, 60, 64, 68, 72, 76, 80, 87, 88, 92, 96, 100, 104, 108,
            112,
        ] {
            let mut altered = bytes.clone();
            altered[at] = 42;
            assert_eq!(decode(&altered), None, "byte {at}");
        }
        for bad in [
            b"\0".as_slice(),
            b"\xc1\x80",
            b"\xed\xa0\xbd",
            b"\xed\xb9\x82",
            b"\xff",
        ] {
            assert_eq!(decode(&plain(bad, false)), None);
        }
        assert_eq!(decode(&plain(&[b'x'; MAX_BYTES], false)), None);
    }
}
