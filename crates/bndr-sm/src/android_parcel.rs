//! Bounded reads from object-free Android parcels.
use core::char::decode_utf16;

pub(crate) struct Cursor<'a>(pub(crate) &'a [u8]);

impl<'a> Cursor<'a> {
    pub(crate) fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (value, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(value)
    }

    pub(crate) fn word(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    pub(crate) fn string(&mut self, limit: usize) -> Option<&'a [u8]> {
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

pub(crate) fn units(bytes: &[u8]) -> impl Iterator<Item = u16> + '_ {
    bytes
        .chunks_exact(2)
        .map(|u| u16::from_le_bytes([u[0], u[1]]))
}
