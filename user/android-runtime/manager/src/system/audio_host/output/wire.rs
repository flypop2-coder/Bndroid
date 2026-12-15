//! SDK 36.1 native AIDL. Accept streaming PCM only. No direct, offloaded,
//! capture, or client-shared input mapping is opened by the service.
use super::*;
use std::os::fd::OwnedFd;

const LAYOUT: i32 = 3;
const CHANNEL_STEREO: i32 = 3;
const TYPE_PCM: i32 = 1;
const PCM16: i32 = 1;

pub(super) fn parcelable(p: &Parcel) -> Result<i32> {
    p.expect(1)?;
    let at = p.pos();
    let n = bounded(p, 4, 65536)?;
    check(n % 4 == 0 && n <= p.size() - at)?;
    Ok(at + n)
}
pub(super) fn skip(p: &Parcel, end: i32) -> Result {
    check(p.pos() <= end)?;
    p.seek(end)
}
pub(super) fn write(out: &mut Parcel, body: impl FnOnce(&mut Parcel) -> Result) -> Result {
    out.put_int(1)?;
    let start = out.pos();
    out.put_int(0)?;
    body(out)?;
    let end = out.pos();
    out.seek(start)?;
    out.put_int(end - start)?;
    out.seek(end)
}

pub(super) struct Request {
    pub spec: Spec,
    pub count: usize,
    pub notification: usize,
    pub session: i32,
}
impl Request {
    pub fn read(pkg: &str, p: &Parcel) -> Result<Self> {
        let end = parcelable(p)?;
        check(end == p.size())?;
        let attributes = parcelable(p)?;
        p.int()?; // content
        let usage = p.int()?;
        check((0..=17).contains(&usage))?;
        skip(p, attributes)?;
        let config = parcelable(p)?;
        let base = parcelable(p)?;
        let rate = match p.int()? {
            0 => RATE,
            hz @ 8000..=96000 => hz as usize,
            _ => return Err(BAD_VALUE),
        };
        p.expect(1)?;
        p.expect(LAYOUT)?;
        let channels = match p.int()? {
            1 => 1,
            CHANNEL_STEREO => 2,
            _ => return Err(BAD_VALUE),
        };
        let format = parcelable(p)?;
        p.expect(TYPE_PCM)?;
        let kind = match p.int()? {
            0 => Sample::Unsigned,
            PCM16 => Sample::Short,
            4 => Sample::Float,
            _ => return Err(BAD_VALUE),
        };
        skip(p, format)?;
        skip(p, base)?;
        skip(p, config)?;
        // Attribution has no authority here. The authenticated Binder
        // identity and the installed package control all track access.
        let client = parcelable(p)?;
        skip(p, client)?;
        p.expect(0)?; // no static SharedFileRegion
        bounded(p, 0, 1024)?;
        let speed = f32::from_bits(p.int()? as u32);
        check(speed.is_finite() && (0.1..=8.).contains(&speed))?;
        let callback = p.object()?;
        check(callback.remote())?;
        let name = p.optional()?;
        check(name.is_none_or(|s| s.is_empty() || s == pkg))?;
        let flags = p.int()?;
        // A software mixer cannot accept direct or compressed-offload requests.
        check(flags & 0x11 == 0)?;
        let count = p.long()?;
        let notify = p.long()?;
        check((0..=65536).contains(&count) && (0..=65536).contains(&notify))?;
        p.expect(0)?; // default device
        let session = p.int()?;
        check(session == 0 || session > 0 && session & 7 == 1)?;
        p.finish()?;
        // A power-of-two capacity matches libaudioclient's wrap mask.
        let count = (count as usize).max(rate / 8).next_power_of_two();
        let notification = if notify == 0 {
            rate / 100
        } else {
            notify as usize
        }
        .clamp(1, count / 2);
        Ok(Self {
            spec: Spec {
                rate,
                channels,
                kind,
            },
            count,
            notification,
            session,
        })
    }
    pub fn reply(&self, out: &mut Parcel, handle: &Handle, port: i32) -> Result {
        out.success()?;
        write(out, |p| {
            p.put_int(0)?; // ordinary mixer flags
            p.put_long(self.count as i64)?;
            p.put_long(self.notification as i64)?;
            p.put_int(0)?; // no hardware routing ids
            p.put_int(self.session)?;
            p.put_int(self.spec.rate as i32)?;
            p.put_int(3)?; // MUSIC
            p.put_long(FRAMES as i64)?;
            p.put_int(RATE as i32)?;
            p.put_int(1)?;
            p.put_int(LAYOUT)?;
            p.put_int(CHANNEL_STEREO)?;
            format(p)?;
            p.put_int(LATENCY_MS)?;
            p.put_int(0)?;
            p.put_int(MIXER)?;
            p.put_int(port)?;
            p.put_binder(Some(handle))
        })
    }
}

pub(crate) fn format(out: &mut Parcel) -> Result {
    write(out, |p| {
        p.put_byte(TYPE_PCM as i8)?;
        p.put_byte(PCM16 as i8)?;
        p.put_string(Some(""))
    })
}

pub(super) fn shared(out: &mut Parcel, fd: &OwnedFd, len: usize) -> Result {
    out.success()?;
    write(out, |p| {
        p.put_fd(fd)?;
        p.put_long(0)?;
        p.put_long(len as i64)?;
        p.put_bool(true)
    })
}

pub(super) fn timestamp(out: &mut Parcel, frames: u32) -> Result {
    let now = bndr_binder::time::nanos(libc::CLOCK_MONOTONIC)?;
    answer(out, if frames == 0 { -libc::EAGAIN } else { 0 })?;
    write(out, |p| {
        p.put_long(i64::from(frames))?;
        p.put_long(now / 1_000_000_000)?;
        p.put_int((now % 1_000_000_000) as i32)
    })
}
