//! Only relay opaque values within the authenticated application. Bound
//! each retained slice and never instantiate media classes in the manager.
use super::*;

// Android 16 appends a has-intent boolean after the data of nonempty
// Bundles. It is outside the length field. Keep subsequent values aligned.
pub(super) fn bundle_body(p: &Parcel, limit: i32) -> Result {
    let size = bounded(p, 0, limit)?;
    if size != 0 {
        check(size % 4 == 0 && matches!(p.int()?, 0x4c444e42 | 0x4c444e44))?;
        check(size <= p.remaining() - 4)?;
        p.seek(p.pos() + size)?;
        bit(p)?;
    }
    Ok(())
}

pub(super) fn bundle(p: &Parcel) -> Result<Frame> {
    let start = p.pos();
    if bit(p)? {
        bundle_body(p, 64 * 1024)?;
    }
    p.slice(start, p.pos() - start)
}

pub(super) fn value(p: &Parcel, limit: i32) -> Result<Frame> {
    let start = p.pos();
    check((4..=limit).contains(&p.remaining()))?;
    if bit(p)? {
        check(p.remaining() > 0)?;
        p.seek(p.size())?;
    }
    p.finish()?;
    p.slice(start, p.pos() - start)
}

pub(super) fn metadata(p: &Parcel) -> Result<Frame> {
    let start = p.pos();
    if bit(p)? {
        // MediaMetadata.writeToParcel writes a Bundle then its bitmap limit.
        bundle_body(p, 256 * 1024)?;
        p.int()?;
    }
    let data = p.slice(start, p.pos() - start)?;
    let _duration = p.long()?;
    p.read_string(16 * 1024)?;
    p.finish()?;
    Ok(data)
}

pub(super) fn optional(out: &mut Parcel, data: &Option<Frame>) -> Result {
    out.success()?;
    match data {
        Some(data) => out.copy(data),
        None => out.put_int(0),
    }
}
