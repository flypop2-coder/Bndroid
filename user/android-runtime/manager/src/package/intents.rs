//! Object-free Intent matching. Untrusted callers may vary only the fields
//! specified by the parser. A failed candidate always restores the cursor.
use super::*;
use bndr_sm::{android_broadcast, android_content, android_extras, android_navigation::Launch};

pub struct Call {
    pub target: Rc<Target>,
    pub intent: Frame,
    pub request: i32,
    pub result: Option<Frame>,
    pub nested: bool,
    pub launch: Launch,
}
#[derive(Clone)]
pub struct BroadcastRoute {
    pub target: Option<Rc<Receiver>>,
    pub action: String,
    pub identifier: String,
    pub scoped: bool,
}

pub fn authority(key: &android_content::Key) -> Result<&str> {
    let end = key
        .authority
        .iter()
        .position(|&c| c == 0)
        .ok_or(BAD_VALUE)?;
    std::str::from_utf8(&key.authority[..end]).map_err(|_| BAD_VALUE)
}
fn trial<T>(p: &Parcel, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let at = p.pos();
    let result = f();
    if result.is_err() {
        p.seek(at)?
    }
    result
}
fn extent(p: &Parcel, at: i32, before: i32) -> Result<i32> {
    check(p.size() - at >= before + 4)?;
    p.seek(at + before)?;
    let map = bounded(p, 1, 16384 - 12)?;
    check(map & 3 == 0 && map + 12 <= p.size() - at - before)?;
    Ok(map + 12)
}
fn prefix_body(src: &Parcel, bytes: &[u8]) -> Result<Frame> {
    let flat = src.flat(0, 20)?;
    for (word, value) in flat.chunks_exact(4).zip([1i32, -1, 0, -1, -1]) {
        check(word == value.to_le_bytes())?
    }
    let mut body = Frame::from_flat(bytes)?;
    body.seek(bytes.len() as i32)?;
    body.append(src, 20, src.size() - 20)?;
    Ok(body)
}
impl Target {
    fn decoded(
        &self,
        p: &Parcel,
        prefix: Option<&[u8]>,
        startup: Option<&Filter>,
    ) -> Result<(Frame, bool, Launch)> {
        let normal = &self.normal.filter;
        if let Some(entry) = startup {
            let (mut intent, nested) = match normal.parse(p) {
                Ok(body) => (body, false),
                Err(_) => (normal.startup(p, entry)?, true),
            };
            let launch = self.mode.implicit();
            self.deliver_flags(&mut intent, self.normal.flags, 0, launch)?;
            return Ok((intent, nested, launch));
        }
        self.flagged(p, &self.normal, prefix)
    }
    fn flagged(
        &self,
        p: &Parcel,
        layout: &IntentLayout,
        prefix: Option<&[u8]>,
    ) -> Result<(Frame, bool, Launch)> {
        let normal = &layout.filter;
        let shift = prefix.map_or(0, |v| v.len() as i32 - 20);
        let at = p.pos() + layout.flags + shift;
        check(at >= p.pos() && at <= p.size() - 4)?;
        let flags = i32::from_le_bytes(p.flat(at, 4)?.try_into().map_err(|_| BAD_VALUE)?);
        let launch = Launch::explicit(flags, self.mode).ok_or(BAD_VALUE)?;
        let with_flags;
        let filter = if flags == 0 {
            normal
        } else {
            let patch = |template: &Parcel| -> Result<Frame> {
                let mut out = template.slice(0, template.size())?;
                out.seek(layout.flags)?;
                out.put_int(flags)?;
                out.seek(0)?;
                Ok(out)
            };
            with_flags = Filter {
                plain: patch(&normal.plain)?,
                sample: patch(&normal.sample)?,
                before: normal.before,
                length: normal.length,
            };
            &with_flags
        };
        let mut intent = match prefix {
            None => filter.parse(p)?,
            Some(bytes) => filter.prefixed(p, bytes)?,
        };
        self.deliver_flags(&mut intent, layout.flags + shift, flags, launch)?;
        Ok((intent, false, launch))
    }
    fn deliver_flags(&self, intent: &mut Frame, slot: i32, flags: i32, launch: Launch) -> Result {
        let delivery = launch.delivered_flags(flags);
        if delivery != flags {
            check(intent.flat(slot, 4)? == flags.to_le_bytes())?;
            intent.seek(slot)?;
            intent.put_int(delivery)?;
            intent.seek(0)?;
        }
        Ok(())
    }
}
impl Filter {
    pub fn parse(&self, p: &Parcel) -> Result<Frame> {
        self.deliver(p, self)
    }
    pub(super) fn extras(&self, p: &Parcel) -> Result<Vec<u8>> {
        let start = p.pos();
        let extra = extent(p, start, self.before)?;
        let length = self.before + extra + self.after();
        let bytes = p.flat(start, length)?;
        let before = self.before as usize;
        let end = before + extra as usize;
        let sample = self.sample.flat(0, self.sample.size())?;
        check(
            bytes[..before] == sample[..before]
                && bytes[end..] == sample[before + self.length as usize..],
        )?;
        p.seek(start + length)?;
        Ok(bytes[before..end].to_vec())
    }
    pub fn deliver(&self, p: &Parcel, to: &Self) -> Result<Frame> {
        trial(p, || {
            if matching(p, &self.plain).is_ok() {
                return to.plain.slice(0, to.plain.size());
            }
            let bundle = self.extras(p)?;
            check(android_extras::valid(&bundle))?;
            to.with_bundle(&bundle)
        })
    }
    pub fn prefixed(&self, p: &Parcel, bytes: &[u8]) -> Result<Frame> {
        check(self.before >= 20)?;
        Self {
            plain: prefix_body(&self.plain, bytes)?,
            sample: prefix_body(&self.sample, bytes)?,
            before: self.before + bytes.len() as i32 - 20,
            length: self.length,
        }
        .parse(p)
    }
    fn startup(&self, p: &Parcel, entry: &Self) -> Result<Frame> {
        trial(p, || {
            let start = p.pos();
            check(
                self.before <= 16384
                    && entry.sample.size() <= 16384
                    && entry.before > 4
                    && entry.after() > 0,
            )?;
            let extra = extent(p, start, self.before)?;
            let total = self.before + extra;
            let data = p.flat(start, total)?;
            check(data[..self.before as usize] == self.sample.flat(0, self.before)?)?;
            let sample = entry.sample.flat(0, entry.sample.size())?;
            let name = android_extras::startup(
                &data[self.before as usize..],
                &sample[4..entry.before as usize],
                &sample[(entry.before + entry.length) as usize..],
            )
            .ok_or(BAD_VALUE)?;
            check((2..=256).contains(&name.len()) && name.len() % 2 == 0)?;
            let mut key = Vec::new();
            for unit in name.chunks_exact(2) {
                check(unit[1] == 0 && (0x20..=0x7e).contains(&unit[0]))?;
                key.push(unit[0]);
            }
            p.seek(start + total)?;
            p.expect(0)?;
            if self.after() == 8 {
                p.expect(1)?;
                check(p.binder()?.is_none())?;
                p.expect(1)?;
                p.expect(1)?;
                p.expect(key.len() as i32)?;
                key.resize((key.len() + 4) & !3, 0);
                check(p.flat(p.pos(), key.len() as i32)? == key)?;
                p.seek(p.pos() + key.len() as i32)?;
                p.expect(0)?;
            } else {
                check(self.after() == 4)?
            }
            let tail = p.pos() - start - total;
            check((4..=256).contains(&tail))?;
            p.flat(start + total, tail)?;
            p.slice(start, p.pos() - start)
        })
    }
}
fn padded(p: &Parcel, max: i32) -> Result<(i32, i32)> {
    let n = p.int()?;
    if n == -1 {
        return Ok((n, 0));
    }
    check((1..=max).contains(&n))?;
    Ok((n, (n + 4) & !3))
}

impl Package {
    // The public AppWidgetManager returns no IDs in this session. Match
    // the complete explicit component against the parser-built filter,
    // including the platform-specific tail. Never relay this system action.
    pub fn empty_widget_update(&self, p: &Parcel, at: i32) -> Result {
        let catalog = &self.data()?.catalog;
        let action = b"android.appwidget.action.APPWIDGET_UPDATE";
        let mut prefix = Vec::from(1i32.to_le_bytes());
        prefix.extend((action.len() as i32).to_le_bytes());
        prefix.extend(action);
        prefix.resize((prefix.len() + 4) & !3, 0);
        for word in [0i32, -1, -1] {
            prefix.extend(word.to_le_bytes());
        }
        p.seek(at)?;
        check(p.flat(at, prefix.len() as i32)? == prefix)?;
        for receiver in &catalog.receivers {
            if !catalog
                .widgets
                .iter()
                .any(|entry| entry.component == receiver.component)
            {
                continue;
            }
            let filter = &receiver.filter;
            let before = filter.before + prefix.len() as i32 - 20;
            if filter.before < 20 || before > 4096 {
                continue;
            }
            let Ok(extra) = extent(p, at, before) else {
                continue;
            };
            if extra > 96 {
                continue;
            }
            let bytes = p.flat(at + before, extra)?;
            if !android_extras::empty_widget_update(&bytes) {
                continue;
            }
            let body = filter.with_bundle(&bytes)?;
            let frame = prefix_body(&body, &prefix)?;
            p.seek(at)?;
            if matching(p, &frame).is_ok() {
                return Ok(());
            }
        }
        Err(BAD_VALUE)
    }
    pub fn broadcast(&self, p: &Parcel) -> Result<(BroadcastRoute, Frame)> {
        let catalog = &self.data()?.catalog;
        let start = p.pos();
        p.expect(1)?;
        let (size, action_bytes) = padded(p, 255)?;
        let end = 8 + action_bytes;
        check(end + 12 <= p.size() - start)?;
        p.seek(start + end)?;
        p.expect(0)?;
        p.expect(-1)?;
        let (id, n) = padded(p, 255)?;
        let bytes = p.flat(start, end + 12 + n)?;
        let mut route = BroadcastRoute {
            target: None,
            action: String::new(),
            identifier: String::new(),
            scoped: false,
        };
        if size > 0 {
            let width =
                android_broadcast::decode_action(self.id.name.as_bytes(), &bytes[..end as usize])
                    .ok_or(BAD_VALUE)?;
            route.action =
                String::from_utf8(bytes[8..8 + width].to_vec()).map_err(|_| BAD_VALUE)?;
        }
        if id > 0 {
            let (value, pad) = bytes[(end + 12) as usize..].split_at(id as usize);
            check(value.iter().all(u8::is_ascii_graphic) && pad.iter().all(|v| *v == 0))?;
            route.identifier = String::from_utf8(value.to_vec()).map_err(|_| BAD_VALUE)?;
        }
        p.seek(start)?;
        if size > 0 && id < 0 {
            for (index, filter) in catalog.broadcast.iter().enumerate() {
                if let Ok(intent) = filter.prefixed(p, &bytes) {
                    route.scoped = index == 1;
                    return Ok((route, intent));
                }
            }
        }
        for target in &catalog.receivers {
            if let Ok(intent) = target.filter.prefixed(p, &bytes) {
                route.target = Some(target.clone());
                return Ok((route, intent));
            }
        }
        Err(BAD_VALUE)
    }
    fn data_prefix(&self, p: &Parcel) -> Result<Vec<u8>> {
        let data = self.data()?;
        let start = p.pos();
        p.expect(1)?;
        let end = 8 + padded(p, 64)?.1;
        check(end + 16 <= p.size() - start)?;
        p.seek(start + end)?;
        check(matches!(p.int()?, 1 | 3))?;
        let len = end + 16 + ((bounded(p, 1, 1024)? + 4) & !3);
        check(len <= 1120)?;
        let bytes = p.flat(start, len)?;
        let key = android_content::activity_data(&bytes).ok_or(BAD_VALUE)?;
        let authority = authority(&key)?;
        check(
            (authority == "com.android.contacts" && data.catalog.grants.contacts & 1 != 0)
                || data
                    .providers
                    .iter()
                    .any(|pr| pr.has(authority) && !data.catalog.disabled(&pr.component)),
        )?;
        Ok(bytes)
    }
    pub fn destination(
        &self,
        app: &Handle,
        caller: &Handle,
        p: &Parcel,
        startup: bool,
    ) -> Result<Call> {
        application(p, app)?;
        check(p.name()? == self.id.name)?;
        p.expect(-1)?;
        let start = p.pos();
        let data = self.data()?;
        let tasks = data.tasks()?;
        let prefix = if startup {
            None
        } else {
            self.data_prefix(p).ok()
        };
        p.seek(start)?;
        for target in &tasks.targets {
            if data.catalog.disabled(&target.name) {
                continue;
            }
            if let Some(example) = target.forwarded_main.as_ref()
                && let Ok((body, _, launch)) = trial(p, || target.flagged(p, example, None))
            {
                let call = Call::read(p, caller, target, body, false, launch)?;
                check(call.request < 0)?;
                println!("APK_MAIN_FORWARDED startup={}", u8::from(startup));
                return Ok(call);
            }
            let entry = if startup {
                Some(&tasks.children()?.entry)
            } else {
                None
            };
            if let Ok((intent, nested, launch)) =
                trial(p, || target.decoded(p, prefix.as_deref(), entry))
            {
                let call = Call::read(p, caller, target, intent, nested, launch)?;
                if prefix.is_some() {
                    println!("APK_CONTENT_START result={}", u8::from(call.request >= 0))
                }
                return Ok(call);
            }
        }
        for resolution in &data.catalog.resolutions {
            let Query::Action(route) = &resolution.query else {
                continue;
            };
            let component = &data.catalog.components[resolution.component];
            if component.state.get() == 2 {
                continue;
            }
            let target = tasks
                .targets
                .iter()
                .find(|t| t.name == component.name)
                .ok_or(BAD_VALUE)?;
            if let Ok(intent) = route.launch.deliver(p, &route.delivery) {
                let launch = target.mode.implicit();
                let call = Call::read(p, caller, target, intent, false, launch)?;
                println!("APK_ACTION_START result={}", u8::from(call.request >= 0));
                return Ok(call);
            }
        }
        Err(BAD_VALUE)
    }
    pub fn share(&self) -> Option<&Share> {
        let data = self.installed.as_ref()?;
        if data.catalog.disabled(&self.id.launcher) {
            return None;
        }
        data.tasks.as_ref()?.children.as_ref()?.share.as_ref()
    }
}
impl Call {
    fn read(
        p: &Parcel,
        caller: &Handle,
        target: &Rc<Target>,
        intent: Frame,
        nested: bool,
        launch: Launch,
    ) -> Result<Self> {
        p.expect(-1)?;
        application(p, caller)?;
        p.expect(-1)?;
        let request = bounded(p, -1, i32::MAX)?;
        p.expect(0)?;
        p.expect(0)?;
        p.expect(0)?;
        p.finish()?;
        check(!launch.searches() || request == -1)?;
        Ok(Self {
            target: target.clone(),
            intent,
            request,
            result: None,
            nested,
            launch,
        })
    }
    pub fn finish(&mut self, children: &Children, p: &Parcel, code: i32, present: i32) -> Result {
        check(self.result.is_none() && matches!(present, 0 | 1))?;
        let intent = if present != 0 {
            p.seek(p.pos() - 4)?;
            Some(children.reply.parse(p)?)
        } else {
            None
        };
        p.expect(0)?;
        p.finish()?;
        if self.request >= 0 {
            let mut body = Frame::new()?;
            body.put_int(self.request)?;
            body.put_int(code)?;
            if let Some(intent) = intent {
                body.copy(&intent)?
            } else {
                body.put_int(0)?
            }
            self.result = Some(body);
        }
        Ok(())
    }
}
