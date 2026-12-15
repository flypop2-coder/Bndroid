use super::{FDT_BEGIN_NODE, FDT_END, FDT_END_NODE, FDT_NOP, FDT_PROP, Fdt, FdtError, align_up_4};

pub(super) enum Event<'a> {
    Begin(&'a [u8]),
    Property(&'a [u8], &'a [u8]),
    End,
}

impl Fdt<'_> {
    pub(super) fn walk<'a>(
        &'a self,
        mut visit: impl FnMut(usize, Event<'a>) -> Result<(), FdtError>,
    ) -> Result<(), FdtError> {
        let bytes = self.structure();
        let (mut cursor, mut depth) = (0, 0);
        let (mut root, mut properties) = (false, false);
        while cursor < bytes.len() {
            match self.structure_u32(&mut cursor)? {
                FDT_BEGIN_NODE => {
                    let name = self.structure_cstr(&mut cursor)?;
                    if depth == 0 {
                        if root || !name.is_empty() {
                            return Err(FdtError::InvalidToken);
                        }
                        root = true;
                    }
                    visit(depth, Event::Begin(name))?;
                    depth += 1;
                    properties = true;
                }
                FDT_PROP if properties => {
                    let length = self.structure_u32(&mut cursor)? as usize;
                    let name = self.string_at(self.structure_u32(&mut cursor)? as usize)?;
                    let end = cursor.checked_add(length).ok_or(FdtError::Truncated)?;
                    let value = bytes.get(cursor..end).ok_or(FdtError::Truncated)?;
                    visit(depth - 1, Event::Property(name, value))?;
                    cursor = align_up_4(end).ok_or(FdtError::Truncated)?;
                }
                FDT_END_NODE if depth > 0 => {
                    depth -= 1;
                    properties = false;
                    visit(depth, Event::End)?;
                }
                FDT_NOP => {}
                FDT_END if root && depth == 0 => return Ok(()),
                _ => return Err(FdtError::InvalidToken),
            }
        }
        Err(FdtError::Truncated)
    }
}
