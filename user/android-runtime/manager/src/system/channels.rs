//! Notification channel edits are batched. Parse and size every replacement
//! before changing the live set, preserving channel order.
use bndr_binder::{codes::*, *};
use bndr_sm::android_channels::{MAX_BYTES, MAX_CHANNELS, Record, decode};
struct Channel {
    id: String,
    body: Frame,
}
#[derive(Default)]
pub struct Channels(Vec<Channel>);
impl Channels {
    pub fn empty(&self) -> bool {
        self.0.is_empty()
    }
    fn batch(&mut self, p: &Parcel) -> Result {
        if !(8..=MAX_BYTES as i32).contains(&p.remaining()) {
            return Err(BAD_VALUE);
        }
        let mut bytes = p.flat(p.pos(), p.remaining())?;
        let mut records = [Record::default(); MAX_CHANNELS];
        let count = decode(&bytes, &mut records).ok_or(BAD_VALUE)?;
        let mut staged = Vec::<Channel>::new();
        let mut total = self.0.iter().map(|c| c.body.size() as usize).sum::<usize>();
        let mut n = self.0.len();
        for r in &records[..count] {
            let body = Frame::from_flat(r.normalized(&mut bytes).ok_or(BAD_VALUE)?)?;
            body.seek(0)?;
            body.expect(1)?;
            let id = body.name()?;
            if staged.iter().any(|c| c.id == id) {
                return Err(BAD_VALUE);
            }
            if let Some(old) = self.0.iter().find(|c| c.id == id) {
                total -= old.body.size() as usize
            } else {
                n += 1
            }
            total += body.size() as usize;
            staged.push(Channel { id, body });
        }
        if n > MAX_CHANNELS || total > MAX_BYTES {
            return Err(INVALID_OPERATION);
        }
        for new in staged {
            if let Some(slot) = self.0.iter_mut().find(|ch| ch.id == new.id) {
                *slot = new
            } else {
                self.0.push(new)
            }
        }
        println!("APK_CHANNELS_SAVED count={count} total={}", self.0.len());
        Ok(())
    }
    fn list(channels: &[Channel], out: &mut Parcel) -> Result {
        out.success()?;
        out.put_int(1)?;
        out.put_int(channels.len() as i32)?;
        if !channels.is_empty() {
            out.put_name("android.app.NotificationChannel")?
        }
        for ch in channels {
            out.put_int(1)?;
            out.copy(&ch.body)?
        }
        Ok(())
    }
    pub fn query(&mut self, pkg: &str, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        if code == NOTIFY_CREATE {
            return match self.batch(p) {
                Ok(()) => out.success(),
                Err(e) => {
                    eprintln!("APK_CHANNELS_REJECTED bytes={}", p.remaining());
                    out.status(if e == INVALID_OPERATION {
                        IllegalState
                    } else {
                        IllegalArgument
                    })
                }
            };
        }
        if matches!(code, NOTIFY_GROUPS | NOTIFY_GROUPS_EMPTY) {
            p.finish()?;
            return Self::list(&[], out);
        }
        if code == NOTIFY_CHANNEL && p.int() != Ok(0)
            || code != NOTIFY_DELETE && p.name().as_deref() != Ok(pkg)
        {
            return out.status(Security);
        }
        if code == NOTIFY_CHANNELS {
            if p.int() != Ok(0) || !p.end() {
                return out.status(Security);
            }
            return Self::list(&self.0, out);
        }
        let (Ok(id), true) = (p.name(), p.end()) else {
            return out.status(IllegalArgument);
        };
        let slot = self.0.iter().position(|ch| ch.id == id);
        if code == NOTIFY_DELETE {
            if let Some(i) = slot {
                self.0.remove(i);
                println!("APK_CHANNELS_REMOVED total={}", self.0.len())
            }
            return out.success();
        }
        out.success()?;
        out.put_int(slot.is_some().into())?;
        if let Some(i) = slot {
            out.copy(&self.0[i].body)?
        }
        Ok(())
    }
}
