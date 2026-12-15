//! Only the Framework writes Android Parcelable layouts. The Rust manager
//! consumes length-prefixed records or replays them onto the original AIDL.
use super::*;
use bndr_abi::android::installer::*;

// Launch templates carry several Binder references each. A large
// installation may reach the 256-object limit well before the byte
// limit. Keep the method's lifecycle records in bounded groups.
const RECORDS_PER_PART: usize = 32;

pub struct Wire<'a, 'j> {
    pub vm: &'a Vm<'j>,
    pub obj: Obj,
    recycle: bool,
}
impl<'a, 'j> Wire<'a, 'j> {
    pub fn new(vm: &'a Vm<'j>) -> Result<Self> {
        let obj = vm.factory("android/os/Parcel", "obtain", "()Landroid/os/Parcel;", &[])?;
        Ok(Self {
            vm,
            obj,
            recycle: true,
        })
    }
    pub fn borrowed(vm: &'a Vm<'j>, obj: Obj) -> Self {
        Self {
            vm,
            obj,
            recycle: false,
        }
    }
    pub fn request(vm: &'a Vm<'j>, manager: &Obj) -> Result<Self> {
        let obj = vm.factory(
            "android/os/Parcel",
            "obtain",
            "(Landroid/os/IBinder;)Landroid/os/Parcel;",
            &[o(manager)],
        )?;
        vm.void(
            &obj,
            "writeInterfaceToken",
            "(Ljava/lang/String;)V",
            &[o(&vm.string(CONTROL_DESCRIPTOR.to_str()?)?)],
        )?;
        Ok(Self {
            vm,
            obj,
            recycle: true,
        })
    }
    pub fn transact(&self, manager: &Obj, code: u32) -> Result<Self> {
        let reply = Self::new(self.vm)?;
        ensure!(
            self.vm.boolean(
                manager,
                "transact",
                "(ILandroid/os/Parcel;Landroid/os/Parcel;I)Z",
                &[n(code as i32), o(&self.obj), o(&reply.obj), n(0)]
            )?,
            "manager transaction {code}"
        );
        self.vm.void(&reply.obj, "readException", "()V", &[])?;
        Ok(reply)
    }
    pub fn end(&self) -> Result<()> {
        ensure!(
            self.vm.int(&self.obj, "dataAvail", "()I", &[])? == 0,
            "unexpected reply data"
        );
        Ok(())
    }
    pub fn binder(&self) -> Result<Obj> {
        let b = self
            .vm
            .object(&self.obj, "readStrongBinder", "()Landroid/os/IBinder;", &[])?;
        ensure!(!b.is_null(), "missing Binder capability");
        Ok(b)
    }
    pub fn pos(&self) -> Result<i32> {
        self.vm.int(&self.obj, "dataPosition", "()I", &[])
    }
    pub fn size(&self) -> Result<i32> {
        self.vm.int(&self.obj, "dataSize", "()I", &[])
    }
    pub fn seek(&self, v: i32) -> Result<()> {
        self.vm.void(&self.obj, "setDataPosition", "(I)V", &[n(v)])
    }
    pub fn append(&self, other: &Wire, start: i32, len: i32) -> Result<()> {
        self.vm.void(
            &self.obj,
            "appendFrom",
            "(Landroid/os/Parcel;II)V",
            &[o(&other.obj), n(start), n(len)],
        )
    }
    pub fn has_fds(&self) -> Result<bool> {
        self.vm.boolean(&self.obj, "hasFileDescriptors", "()Z", &[])
    }
    pub fn int(&self, x: i32) -> Result<()> {
        self.vm.void(&self.obj, "writeInt", "(I)V", &[n(x)])
    }
    pub fn count(&self, x: usize) -> Result<()> {
        self.int(x.try_into()?)
    }
    pub fn long(&self, x: i64) -> Result<()> {
        self.vm.void(&self.obj, "writeLong", "(J)V", &[long(x)])
    }
    pub fn string(&self, s: &str) -> Result<()> {
        self.vm.void(
            &self.obj,
            "writeString",
            "(Ljava/lang/String;)V",
            &[o(&self.vm.string(s)?)],
        )
    }
    pub fn patch(&self, at: i32, value: i32) -> Result<()> {
        let end = self.pos()?;
        self.seek(at)?;
        self.int(value)?;
        self.seek(end)
    }
    pub fn typed(&self, x: &Obj) -> Result<()> {
        self.vm.void(
            &self.obj,
            "writeTypedObject",
            "(Landroid/os/Parcelable;I)V",
            &[o(x), n(0)],
        )
    }
    pub fn item(&self, x: &Obj) -> Result<()> {
        let start = self.pos()?;
        self.int(0)?;
        self.typed(x)?;
        self.patch(start, self.pos()? - start - 4)
    }
    pub fn flat(&self) -> Result<Vec<u8>> {
        self.vm
            .bytes(&self.vm.object(&self.obj, "marshall", "()[B", &[])?)
    }
    pub fn publish(&self, manager: &Obj, boundaries: &mut Vec<i32>) -> Result<()> {
        let size = self.size()?;
        if size <= PART && boundaries.len() <= RECORDS_PER_PART {
            return self.transact(manager, PUBLISH)?.end();
        }
        // A record can contain Binder objects and open fds. Never cut one
        // in two, even if it means leaving spare room in a frame.
        boundaries.push(size);
        let base = boundaries[0];
        for (offset, length) in chunks(boundaries, PART)? {
            let part = Self::request(self.vm, manager)?;
            part.int(VERSION)?;
            part.int(size - base)?;
            part.int(offset)?;
            part.append(self, base + offset, length)?;
            part.transact(manager, PUBLISH_PART)?.end()?;
        }
        Ok(())
    }
}
impl Drop for Wire<'_, '_> {
    fn drop(&mut self) {
        if self.recycle && !self.vm.pending() {
            let _ = self.vm.void(&self.obj, "recycle", "()V", &[]);
        }
    }
}

fn chunks(boundaries: &[i32], capacity: i32) -> Result<Vec<(i32, i32)>> {
    let (&base, &end) = boundaries
        .first()
        .zip(boundaries.last())
        .context("empty handoff")?;
    ensure!(
        base >= 0
            && end > base
            && end - base <= MAX_INSTALL
            && boundaries.windows(2).all(|w| w[0] <= w[1]),
        "package handoff extent base={base} end={end} records={}",
        boundaries.len()
    );
    let mut start = base;
    let mut parts = Vec::new();
    while start < end {
        let first = boundaries.partition_point(|&x| x <= start);
        let limit = boundaries.partition_point(|&x| x - start <= capacity);
        let next = boundaries[limit.min(first + RECORDS_PER_PART) - 1];
        ensure!(
            next > start && parts.len() < MAX_PARTS as usize,
            "record exceeds Binder window at {start}/{end} next={} parts={}",
            boundaries[first],
            parts.len()
        );
        parts.push((start - base, next - start));
        start = next;
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skips_token_and_respects_records() {
        assert_eq!(
            chunks(&[12, 28, 28, 64, 68, 116], 52).unwrap(),
            vec![(0, 52), (52, 52)]
        );
        for bad in [&[4, 32, 88][..], &[0, 5, 4, 12], &[0, MAX_INSTALL + 4], &[]] {
            assert!(chunks(bad, 52).is_err())
        }
    }
}
