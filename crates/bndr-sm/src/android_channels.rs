//! Flat Android 16 ParceledListSlice<NotificationChannel> for one app.
//! Only accept fully inline records. Never follow a remote list retriever.
use crate::android_parcel::{Cursor, units};

pub const MAX_CHANNELS: usize = 64;
pub const MAX_BYTES: usize = 48 * 1024;
const CLASS: &str = "android.app.NotificationChannel";

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct Record {
    offset: u32,
    size: u32,
    bypass: u32,
    // Offset of the optional group ID relative to this record.
    group: u32,
}

impl Record {
    pub fn group<'a>(&self, bytes: &'a [u8]) -> Option<impl Iterator<Item = u16> + 'a> {
        let body = bytes
            .get(self.offset as usize..)?
            .get(..self.size as usize)?;
        let mut c = Cursor(body.get(self.group as usize..)?);
        if !flag(&mut c)? {
            return None;
        }
        Some(units(c.string(127)?))
    }

    /// Return just the channel body and clear its privileged DND bypass bit.
    /// Offsets are relative to the original inline list.
    pub fn normalized<'a>(&self, bytes: &'a mut [u8]) -> Option<&'a [u8]> {
        let body = bytes
            .get_mut(self.offset as usize..)?
            .get_mut(..self.size as usize)?;
        body.get_mut(self.bypass as usize..)?.get_mut(..4)?.fill(0);
        Some(body)
    }
}

fn flag(c: &mut Cursor<'_>) -> Option<bool> {
    match c.word()? {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn optional_string(c: &mut Cursor<'_>) -> Option<()> {
    if flag(c)? {
        c.string(1000)?;
    }
    Some(())
}

fn sound(c: &mut Cursor<'_>) -> Option<()> {
    if !matches!(c.word()?, 1..=3) {
        return None;
    }
    let len = usize::try_from(c.word()?).ok()?;
    if len > 2048
        || !c.take(len)?.iter().all(u8::is_ascii_graphic)
        || c.take(4 - len % 4)?.iter().any(|&b| b != 0)
    {
        return None;
    }
    Some(())
}

fn audio(c: &mut Cursor<'_>) -> Option<()> {
    c.take(4 * 4)?; // usage, content type, source, flags
    if c.word()? != 0 {
        return None; // Only inline, unflattened tags.
    }
    let count = usize::try_from(c.word()?).ok()?;
    if count > 16 {
        return None;
    }
    for _ in 0..count {
        c.string(128)?;
    }
    (c.word()? == -1977).then_some(()) // ATTR_PARCEL_IS_NULL_BUNDLE
}

// A NotificationChannel with a pattern may carry the corresponding
// VibrationEffect.Composed. Only bounded, non-repeating StepSegments are
// accepted. Never replay vendor effects or arbitrary Parcelables.
fn vibration(c: &mut Cursor<'_>) -> Option<()> {
    if c.word()? != 1 {
        return None;
    }
    let count = c.word()?;
    if !(1..=128).contains(&count) {
        return None;
    }
    let mut total = 0i64;
    for _ in 0..count {
        if c.word()? != 4 {
            return None;
        } // VAL_PARCELABLE
        let size = usize::try_from(c.word()?).ok()?;
        let mut item = Cursor(c.take(size)?);
        if !units(item.string(64)?).eq("android.os.vibrator.StepSegment".encode_utf16())
            || item.word()? != 3
        {
            return None;
        }
        let amplitude = f32::from_bits(item.word()? as u32);
        let frequency = f32::from_bits(item.word()? as u32);
        let duration = item.word()?;
        if !item.0.is_empty()
            || (amplitude != -1.0 && !(0.0..=1.0).contains(&amplitude))
            || frequency != 0.0
            || duration < 0
        {
            return None;
        }
        total += i64::from(duration);
    }
    ((1..=60_000).contains(&total) && c.word()? == -1).then_some(())
}

fn channel(c: &mut Cursor<'_>) -> Option<(usize, usize)> {
    let size = c.0.len();
    if !flag(c)? {
        return None;
    }
    let id = c.string(127)?;
    if id.is_empty() || units(id).any(|ch| ch == 0) || !flag(c)? || c.string(1000)?.is_empty() {
        return None;
    }
    optional_string(c)?; // description
    if !matches!(c.word()?, 0..=5) {
        return None;
    }
    let bypass = size - c.0.len();
    flag(c)?; // The adapter clears this field before storing the channel.
    c.word()?; // lockscreen visibility
    if flag(c)? {
        sound(c)?;
    }
    flag(c)?; // lights
    if c.word()? != 0 || flag(c)? {
        return None; // user-locked fields, task shown
    }
    flag(c)?; // vibrate
    flag(c)?; // badge
    if flag(c)? {
        return None; // deleted
    }
    let group = size - c.0.len();
    if flag(c)? {
        let id = c.string(127)?;
        if id.is_empty() || units(id).any(|ch| ch == 0) {
            return None;
        }
    }
    if flag(c)? {
        audio(c)?;
    }
    c.word()?; // light color
    flag(c)?; // blockable
    c.take(8)?; // bubbles and original importance
    if c.word()? != -1 || c.word()? != -1 || flag(c)? || flag(c)? {
        return None; // no conversation metadata
    }
    c.take(8)?; // deletion time
    if flag(c)? {
        return None; // default app importance lock
    }
    match c.word()? {
        -1 => (),
        n @ 0..=128 => {
            c.take(n as usize * 8)?;
        }
        _ => return None,
    }
    // notificationChannelVibrationEffectApi is enabled on this SDK.
    if flag(c)? {
        vibration(c)?;
    }
    Some((bypass, group))
}

pub fn decode(data: &[u8], records: &mut [Record]) -> Option<usize> {
    if data.len() > MAX_BYTES || !data.len().is_multiple_of(4) {
        return None;
    }
    let mut c = Cursor(data);
    if !flag(&mut c)? {
        return None;
    }
    let count = usize::try_from(c.word()?).ok()?;
    if count > MAX_CHANNELS || (count != 0 && !units(c.string(64)?).eq(CLASS.encode_utf16())) {
        return None;
    }
    for entry in records.get_mut(..count)? {
        if !flag(&mut c)? {
            return None;
        }
        let start = data.len() - c.0.len();
        let (bypass, group) = channel(&mut c)?;
        *entry = Record {
            offset: start as u32,
            size: (data.len() - c.0.len() - start) as u32,
            bypass: bypass as u32,
            group: group as u32,
        };
    }
    c.0.is_empty().then_some(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn words(data: &mut Vec<u8>, fields: &[i32]) {
        data.extend(fields.iter().flat_map(|x| x.to_le_bytes()));
    }

    fn string(data: &mut Vec<u8>, value: &str) {
        words(data, &[value.encode_utf16().count() as i32]);
        data.extend(value.encode_utf16().flat_map(|x| x.to_le_bytes()));
        data.extend([0; 2]);
        data.resize(data.len().next_multiple_of(4), 0);
    }

    fn sample() -> (Vec<u8>, usize) {
        let mut data = Vec::new();
        words(&mut data, &[1, 2]);
        string(&mut data, CLASS);
        let offset = data.len() + 4;
        for id in ["a", "提醒"] {
            words(&mut data, &[1, 1]);
            string(&mut data, id);
            words(&mut data, &[1]);
            string(&mut data, "时钟");
            words(&mut data, &[0, 3, 0, -1000, 1, 1, 4]);
            data.extend(b"test\0\0\0\0");
            words(
                &mut data,
                &[0, 0, 0, 0, 1, 0, 0, 1, 5, 4, -1, 0, 0, 0, -1977],
            );
            words(
                &mut data,
                &[0, 0, -1, -1000, -1, -1, 0, 0, -1, -1, 0, -1, 0],
            );
        }
        (data, offset)
    }

    #[test]
    fn exact_record_boundaries_and_utf16() {
        let (data, start) = sample();
        let mut entries = [Record::default(); MAX_CHANNELS];
        assert_eq!(decode(&data, &mut entries), Some(2));
        assert_eq!(entries[0].offset as usize, start);
        assert_eq!(entries[1].offset, entries[0].offset + entries[0].size + 4);
        assert_eq!((entries[1].offset + entries[1].size) as usize, data.len());
        assert_eq!(entries[1].size, entries[0].size + 4);
        assert_eq!(entries[0].bypass, 36);
        assert_eq!(entries[1].bypass, 40);
        assert_eq!(decode(&data, &mut entries[..1]), None);
        assert_eq!(decode(&[1, 0, 0, 0, 0, 0, 0, 0], &mut entries), Some(0));
    }

    #[test]
    fn malformed_and_partial_lists_do_not_publish() {
        let (data, start) = sample();
        let mut entries = [Record::default(); MAX_CHANNELS];
        for size in 0..data.len() {
            assert_eq!(decode(&data[..size], &mut entries), None);
        }
        for (offset, byte) in [
            (0, 0),
            (4, (MAX_CHANNELS + 1) as u8),
            (12, b'z'),
            (start - 4, 0),
            (start, 0),
            (start + 8, 0),
            (start + 11, 1),
            (start + 32, 6),
            (start + 36, 2),
            (data.len() - 4, 1),
        ] {
            let mut bad = data.clone();
            bad[offset] = byte;
            assert_eq!(decode(&bad, &mut entries), None, "offset {offset}");
        }
        let mut extra = data;
        words(&mut extra, &[0]);
        assert_eq!(decode(&extra, &mut entries), None);
    }
}
