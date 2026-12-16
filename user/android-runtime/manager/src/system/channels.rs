//! Notification channel edits are batched. Parse and size every replacement
//! before changing the live set, preserving channel order.
use bndr_binder::{codes::*, *};
use bndr_sm::android_channels::{MAX_BYTES, MAX_CHANNELS, Record, decode};
const CHANNEL: &str = "android.app.NotificationChannel";
const GROUP: &str = "android.app.NotificationChannelGroup";
const SLICE: &str = "android.content.pm.ParceledListSlice";
const MAX_GROUPS: usize = 32;
const MAX_GROUP_BYTES: usize = 12 * 1024;

struct Channel {
    id: String,
    group: Option<String>,
    body: Frame,
}
struct Group {
    id: String,
    header: Frame,
}

impl Group {
    fn read(p: &Parcel) -> Result<Self> {
        let start = p.pos();
        p.expect(1)?;
        let id = p.name()?;
        if id.encode_utf16().count() > 127 {
            return Err(BAD_VALUE);
        }
        p.expect(1)?;
        for required in [true, false] {
            if required || p.boolean()? {
                let text = p.read_string(4000)?.ok_or(BAD_VALUE)?;
                if (required && text.is_empty()) || text.encode_utf16().count() > 1000 {
                    return Err(BAD_VALUE);
                }
            }
        }
        let header = p.slice(start, p.pos() - start)?;
        // Channel membership is derived here, never supplied by the caller.
        if p.boolean()? {
            if p.name()? != SLICE {
                return Err(BAD_VALUE);
            }
            p.expect(0)?;
        }
        p.expect(0)?; // blocked
        p.expect(0)?; // user locked fields
        Ok(Self { id, header })
    }

    fn write(&self, channels: &[Channel], out: &mut Parcel) -> Result {
        out.copy(&self.header)?;
        out.put_int(1)?;
        out.put_name(SLICE)?;
        Channels::list(channels, Some(&self.id), out)?;
        out.put_int(0)?;
        out.put_int(0)
    }
}

#[derive(Default)]
pub struct Channels {
    items: Vec<Channel>,
    groups: Vec<Group>,
}
impl Channels {
    pub fn empty(&self) -> bool {
        self.items.is_empty()
    }
    fn group_batch(&mut self, p: &Parcel) -> Result {
        if !(8..=MAX_GROUP_BYTES as i32).contains(&p.remaining()) {
            return Err(BAD_VALUE);
        }
        let input = Frame::from_flat(&p.flat(p.pos(), p.remaining())?)?;
        input.seek(0)?;
        input.expect(1)?;
        let n = usize::try_from(input.int()?).map_err(|_| BAD_VALUE)?;
        if n > MAX_GROUPS || n != 0 && input.name()? != GROUP {
            return Err(BAD_VALUE);
        }
        let mut staged = Vec::<Group>::new();
        for _ in 0..n {
            input.expect(1)?;
            let group = Group::read(&input)?;
            if staged.iter().any(|g| g.id == group.id) {
                return Err(BAD_VALUE);
            }
            staged.push(group);
        }
        input.finish()?;
        let kept = self
            .groups
            .iter()
            .filter(|g| !staged.iter().any(|new| g.id == new.id));
        let mut total = 0;
        for (idx, group) in kept.chain(staged.iter()).enumerate() {
            total += group.header.size() as usize;
            if idx >= MAX_GROUPS || total > MAX_GROUP_BYTES {
                return Err(INVALID_OPERATION);
            }
        }
        for new in staged {
            if let Some(old) = self.groups.iter_mut().find(|g| g.id == new.id) {
                *old = new
            } else {
                self.groups.push(new)
            }
        }
        println!(
            "APK_CHANNEL_GROUPS_SAVED count={n} total={}",
            self.groups.len()
        );
        Ok(())
    }
    fn batch(&mut self, p: &Parcel) -> Result {
        if !(8..=MAX_BYTES as i32).contains(&p.remaining()) {
            return Err(BAD_VALUE);
        }
        let mut bytes = p.flat(p.pos(), p.remaining())?;
        let mut records = [Record::default(); MAX_CHANNELS];
        let count = decode(&bytes, &mut records).ok_or(BAD_VALUE)?;
        let mut staged = Vec::<Channel>::new();
        let mut total = self
            .items
            .iter()
            .map(|c| c.body.size() as usize)
            .sum::<usize>();
        let mut n = self.items.len();
        for r in &records[..count] {
            let group = r
                .group(&bytes)
                .map(|s| char::decode_utf16(s).collect::<std::result::Result<String, _>>())
                .transpose()
                .map_err(|_| BAD_VALUE)?;
            if let Some(id) = &group
                && !self.groups.iter().any(|g| &g.id == id)
            {
                return Err(BAD_VALUE);
            }
            let body = Frame::from_flat(r.normalized(&mut bytes).ok_or(BAD_VALUE)?)?;
            body.seek(0)?;
            body.expect(1)?;
            let id = body.name()?;
            // Android processes the slice in order. A repeated id updates
            // its staged channel and consumes just one slot in the quota.
            if let Some(previous) = staged.iter_mut().find(|c| c.id == id) {
                total = total - previous.body.size() as usize + body.size() as usize;
                *previous = Channel { id, group, body };
                continue;
            }
            if let Some(old) = self.items.iter().find(|c| c.id == id) {
                total -= old.body.size() as usize
            } else {
                n += 1
            }
            total += body.size() as usize;
            staged.push(Channel { id, group, body });
        }
        if n > MAX_CHANNELS || total > MAX_BYTES {
            return Err(INVALID_OPERATION);
        }
        for new in staged {
            if let Some(slot) = self.items.iter_mut().find(|ch| ch.id == new.id) {
                *slot = new
            } else {
                self.items.push(new)
            }
        }
        println!(
            "APK_CHANNELS_SAVED count={count} total={}",
            self.items.len()
        );
        Ok(())
    }
    fn list(channels: &[Channel], group: Option<&str>, out: &mut Parcel) -> Result {
        let entries = channels
            .iter()
            .filter(|c| group.is_none() || c.group.as_deref() == group);
        let count = entries.clone().count();
        out.put_int(count as i32)?;
        if count > 0 {
            out.put_name(CHANNEL)?
        }
        for entry in entries {
            out.put_int(1)?;
            out.copy(&entry.body)?;
        }
        Ok(())
    }
    fn group_query(&mut self, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        if matches!(code, NOTIFY_GROUPS | NOTIFY_GROUPS_EMPTY) {
            p.finish()?;
            out.success()?;
            out.put_int(1)?;
            out.put_int(self.groups.len() as i32)?;
            if !self.groups.is_empty() {
                out.put_name(GROUP)?
            }
            let channels = if code == NOTIFY_GROUPS {
                &self.items[..]
            } else {
                &[]
            };
            for group in &self.groups {
                out.put_int(1)?;
                group.write(channels, out)?;
            }
            return Ok(());
        }
        let id = p.name()?;
        p.finish()?;
        if code == NOTIFY_GROUP_DELETE {
            self.items.retain(|c| c.group.as_deref() != Some(&id));
            self.groups.retain(|g| g.id != id);
            return out.success();
        }
        let group = self.groups.iter().find(|g| g.id == id);
        out.success()?;
        out.put_bool(group.is_some())?;
        if let Some(group) = group {
            group.write(&self.items, out)?
        }
        Ok(())
    }
    pub fn query(&mut self, pkg: &str, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        if matches!(code, NOTIFY_CREATE | NOTIFY_GROUPS_CREATE) {
            let result = if code == NOTIFY_CREATE {
                self.batch(p)
            } else {
                self.group_batch(p)
            };
            return match result {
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
        if matches!(
            code,
            NOTIFY_GROUPS | NOTIFY_GROUPS_EMPTY | NOTIFY_GROUP | NOTIFY_GROUP_DELETE
        ) {
            return self.group_query(code, p, out);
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
            out.success()?;
            out.put_int(1)?;
            return Self::list(&self.items, None, out);
        }
        let (Ok(id), true) = (p.name(), p.end()) else {
            return out.status(IllegalArgument);
        };
        let slot = self.items.iter().position(|ch| ch.id == id);
        if code == NOTIFY_DELETE {
            if let Some(i) = slot {
                self.items.remove(i);
                println!("APK_CHANNELS_REMOVED total={}", self.items.len())
            }
            return out.success();
        }
        out.success()?;
        out.put_int(slot.is_some().into())?;
        if let Some(i) = slot {
            out.copy(&self.items[i].body)?
        }
        Ok(())
    }
}
