//! Immutable framework-serialized components. This metadata is available for
//! package queries only. It never makes a component launchable.
use super::*;

pub(super) struct PackageInfo {
    base: Frame,
    at: i32,
    arrays: [Option<Frame>; 4],
}

impl Installed {
    pub fn summary(&self) -> &Parcel {
        &self.info.base
    }
}

impl PackageInfo {
    pub(super) fn read(p: &Parcel) -> Result<Self> {
        let base = item(p)?;
        let at = bounded(p, 4, base.size() - 16)?;
        check(at & 3 == 0 && base.flat(at, 16)? == [0xff; 16])?;
        let mut arrays = [None, None, None, None];
        for array in &mut arrays {
            let len = bounded(p, 0, installer::MAX_PACKAGE_REPLY)?;
            if len > 0 {
                check(len & 3 == 0)?;
                let frame = p.take_slice(len)?;
                frame.seek(0)?;
                let count = bounded(&frame, -1, installer::MAX_COMPONENTS)?;
                check(if count <= 0 {
                    len == 4
                } else {
                    len >= 4 + 4 * count
                })?;
                *array = Some(frame);
            }
        }
        Ok(Self { base, at, arrays })
    }

    pub(super) fn reply(&self, out: &mut Parcel, flags: i64, list: Option<&Parcel>) -> Result {
        let mut selected = [None; 4];
        let mut len = self.base.size();
        for (i, field) in selected.iter_mut().enumerate() {
            if flags & (1 << i) != 0 {
                let items = self.arrays[i].as_ref().ok_or(FAILED)?;
                len += items.size() - 4;
                *field = Some(items);
            }
        }
        // A one-item ParceledListSlice ends with the same typed PackageInfo.
        // Keep the framework-written list header and creator intact.
        if let Some(list) = list {
            let prefix = list.size() - self.base.size();
            check(
                prefix > 0
                    && list.flat(prefix, self.base.size())?
                        == self.base.flat(0, self.base.size())?,
            )?;
            out.append(list, 0, prefix)?;
        }
        if out.pos() + len > installer::MAX_PACKAGE_REPLY {
            return Err(FAILED);
        }
        out.append(&self.base, 0, self.at)?;
        for field in selected {
            match field {
                Some(array) => out.copy(array)?,
                None => out.put_int(-1)?,
            }
        }
        let end = self.at + 16;
        out.append(&self.base, end, self.base.size() - end)
    }
}
