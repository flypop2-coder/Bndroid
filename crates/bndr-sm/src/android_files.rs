//! Data supplied to one disposable install. Host and guest accept exactly
//! the same relative names. No modes, links or mount points on the wire.
pub const IMAGE: &str = "system/etc/bndroid-data.bin";
pub const MAGIC: &[u8; 8] = b"BNSEED01";
pub const MAX_FILES: usize = 16;
pub const MAX_BYTES: usize = 96 * 1024 * 1024;

pub fn relative(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 128
        && path.split('/').count() <= 5
        && path.split('/').all(|part| {
            !part.is_empty()
                && part.len() <= 92
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

pub fn conflict(a: &str, b: &str) -> bool {
    let n = a.len().min(b.len());
    a.as_bytes()[..n].eq_ignore_ascii_case(&b.as_bytes()[..n])
        && (a.len() == b.len()
            || a.as_bytes().get(n) == Some(&b'/')
            || b.as_bytes().get(n) == Some(&b'/'))
}

fn take<'a>(rest: &mut &'a [u8], size: usize) -> Result<&'a [u8], i64> {
    let (field, tail) = rest.split_at_checked(size).ok_or(22)?;
    *rest = tail;
    Ok(field)
}
fn name<'a>(input: &mut &'a [u8]) -> Result<&'a str, i64> {
    let n = take(input, 1)?[0];
    core::str::from_utf8(take(input, usize::from(n))?).map_err(|_| 22)
}

pub fn unpack<'a>(
    mut input: &'a [u8],
    owner: &str,
    mut add: impl FnMut(&'a str, &'a [u8]) -> Result<(), i64>,
) -> Result<(usize, usize), i64> {
    if take(&mut input, MAGIC.len())? != MAGIC || owner.is_empty() || name(&mut input)? != owner {
        return Err(13);
    }
    let count = usize::from(take(&mut input, 1)?[0]);
    if !(1..=MAX_FILES).contains(&count) {
        return Err(22);
    }
    let mut names = [""; MAX_FILES];
    let mut remaining = MAX_BYTES;
    for i in 0..count {
        let path = name(&mut input)?;
        if !relative(path) || names[..i].iter().any(|other| conflict(path, other)) {
            return Err(22);
        }
        names[i] = path;
        let len = u32::from_le_bytes(take(&mut input, 4)?.try_into().map_err(|_| 22)?) as usize;
        if len == 0 {
            return Err(22);
        }
        remaining = remaining.checked_sub(len).ok_or(28)?;
        add(path, take(&mut input, len)?)?;
    }
    if !input.is_empty() {
        return Err(22);
    }
    Ok((count, MAX_BYTES - remaining))
}
