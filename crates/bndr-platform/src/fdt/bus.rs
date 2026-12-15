//! Address translation for root simple buses. The root uses two address
//! cells. Child address and size widths belong to the bus, not the device.
use super::{FdtError, dt_string_equals, string_list_contains};

#[derive(Default)]
pub(super) struct SimpleBus<'a> {
    pub simple: bool,
    pub disabled: bool,
    pub children: bool,
    compatible: bool,
    status: bool,
    invalid: bool,
    widths: [Option<usize>; 2],
    ranges: Option<&'a [u8]>,
}

fn cell(data: &[u8]) -> Option<u64> {
    match data.len() {
        4 => Some(u32::from_be_bytes(data.try_into().ok()?) as u64),
        8 => Some(u64::from_be_bytes(data.try_into().ok()?)),
        _ => None,
    }
}

impl<'a> SimpleBus<'a> {
    pub fn property(&mut self, key: &[u8], bytes: &'a [u8]) -> Result<(), FdtError> {
        match key {
            b"compatible" => {
                self.invalid |= self.compatible;
                self.compatible = true;
                self.simple |= string_list_contains(bytes, b"simple-bus");
            }
            b"status" => {
                self.invalid |= self.status;
                self.status = true;
                self.disabled |=
                    !(dt_string_equals(bytes, b"okay") || dt_string_equals(bytes, b"ok"));
            }
            b"#address-cells" | b"#size-cells" => {
                let index = usize::from(key == b"#size-cells");
                self.invalid |= self.widths[index].is_some() || bytes.len() != 4;
                self.widths[index] = cell(bytes)
                    .filter(|n| matches!(n, 1 | 2))
                    .map(|n| n as usize);
            }
            b"ranges" => self.invalid |= self.ranges.replace(bytes).is_some(),
            _ => return Ok(()),
        }
        // DT properties must precede children. Never reinterpret a bus
        // after one of its children has already been translated.
        if self.children && self.simple {
            return Err(FdtError::InvalidToken);
        }
        Ok(())
    }

    pub fn cells(&self) -> Option<[usize; 2]> {
        if self.invalid {
            return None;
        }
        Some([self.widths[0]?, self.widths[1]?])
    }

    pub fn translate(&self, mut reg: [u64; 4]) -> Result<[u64; 4], FdtError> {
        let [address, size] = self.cells().ok_or(FdtError::UnsupportedCells)?;
        let ranges = self.ranges.ok_or(FdtError::UnsupportedCells)?;
        let tuple = 4 * (address + 2 + size);
        if !ranges.len().is_multiple_of(tuple) || ranges.len() > tuple * 64 {
            return Err(FdtError::UnsupportedCells);
        }
        for item in reg.chunks_exact_mut(2) {
            let base = item[0];
            let len = item[1];
            let end = base.checked_add(len).ok_or(FdtError::AddressTooLarge)?;
            if len == 0 || address == 1 && end > 1u64 << 32 {
                return Err(FdtError::InvalidGicInterruptController);
            }
            if ranges.is_empty() {
                continue;
            }
            let mut translated = None;
            for row in ranges.chunks_exact(tuple) {
                let (src, rest) = row.split_at(4 * address);
                let (dst, span) = rest.split_at(8);
                let child = cell(src).ok_or(FdtError::UnsupportedCells)?;
                let parent = cell(dst).ok_or(FdtError::UnsupportedCells)?;
                let bytes = cell(span).ok_or(FdtError::UnsupportedCells)?;
                let limit = child.checked_add(bytes).ok_or(FdtError::AddressTooLarge)?;
                parent.checked_add(bytes).ok_or(FdtError::AddressTooLarge)?;
                if bytes == 0 || address == 1 && limit > 1u64 << 32 {
                    return Err(FdtError::InvalidGicInterruptController);
                }
                if base >= limit || end <= child {
                    continue;
                }
                if translated.is_some() || base < child || end > limit {
                    return Err(FdtError::InvalidGicInterruptController);
                }
                translated = Some(parent + (base - child));
            }
            item[0] = translated.ok_or(FdtError::InvalidGicInterruptController)?;
        }
        Ok(reg)
    }
}
