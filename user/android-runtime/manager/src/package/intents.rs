//! Object-free Intent matching. Untrusted callers may vary only the fields
//! specified by the parser. A failed candidate always restores the cursor.
use super::*;
use bndr_sm::{
    android_broadcast, android_content, android_extras,
    android_navigation::{self, Launch},
};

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
        let Some(entry) = startup else {
            return self.flagged(p, &self.normal, prefix);
        };
        let normal = &self.normal.filter;
        let shifted;
        let (filter, slot) = if let Some(bytes) = prefix {
            shifted = normal.with_prefix(bytes)?;
            (&shifted, self.normal.flags + bytes.len() as i32 - 20)
        } else {
            (normal, self.normal.flags)
        };
        check(slot >= 20 && slot <= filter.before - 4)?;
        let flags = i32::from_le_bytes(
            p.flat(p.pos() + slot, 4)?
                .try_into()
                .map_err(|_| BAD_VALUE)?,
        );
        // Without NEW_TASK, CLEAR_TASK does not clear the caller's task.
        // Only a verified entry wrapper may carry this form.
        let patched;
        let (filter, launch) = if flags == 0 {
            (filter, self.mode.implicit())
        } else {
            let allowed = android_navigation::SINGLE_TOP
                | android_navigation::CLEAR_TASK
                | android_navigation::NO_ANIMATION;
            check(self.ordinary_task && flags & !allowed == 0)?;
            patched = filter.with_flags(slot, flags)?;
            (
                &patched,
                Launch::explicit(flags & !android_navigation::CLEAR_TASK, self.mode)
                    .ok_or(BAD_VALUE)?,
            )
        };
        let (mut intent, nested) = match filter.parse(p) {
            Ok(body) => (body, false),
            Err(_) => (filter.startup(p, entry)?, true),
        };
        check(nested || flags & android_navigation::CLEAR_TASK == 0)?;
        self.deliver_flags(&mut intent, slot, flags, launch)?;
        Ok((intent, nested, launch))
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
            with_flags = normal.with_flags(layout.flags, flags)?;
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
    pub(crate) fn result_intent(&self, p: &Parcel) -> Result<Frame> {
        match explicit_action(p)? {
            Some(prefix) => self.prefixed(p, &prefix),
            None => self.parse(p),
        }
    }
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
    fn with_flags(&self, slot: i32, flags: i32) -> Result<Self> {
        let patch = |template: &Parcel| -> Result<Frame> {
            check(template.flat(slot, 4)? == [0; 4])?;
            let mut body = template.slice(0, template.size())?;
            body.seek(slot)?;
            body.put_int(flags)?;
            body.seek(0)?;
            Ok(body)
        };
        Ok(Self {
            plain: patch(&self.plain)?,
            sample: patch(&self.sample)?,
            before: self.before,
            length: self.length,
        })
    }
    // Intent.setPackage() adds a String8 immediately after the two flag
    // words. Match only the exact installed package and keep both the
    // component and all trailing fields from the framework template.
    fn with_package(&self, at: i32, name: &str) -> Result<Self> {
        check(name.is_ascii() && !name.is_empty() && name.len() <= 255)?;
        let mut bytes = (name.len() as i32).to_le_bytes().to_vec();
        bytes.extend_from_slice(name.as_bytes());
        bytes.resize((bytes.len() + 4) & !3, 0);
        let data = Frame::from_flat(&bytes)?;
        let patch = |src: &Parcel| -> Result<Frame> {
            check(at >= 28 && at + 4 <= self.before && src.flat(at, 4)? == [0xff; 4])?;
            let mut body = src.slice(0, at)?;
            body.seek(at)?;
            body.copy(&data)?;
            body.append(src, at + 4, src.size() - at - 4)?;
            Ok(body)
        };
        Ok(Self {
            plain: patch(&self.plain)?,
            sample: patch(&self.sample)?,
            before: self.before + data.size() - 4,
            length: self.length,
        })
    }

    fn with_prefix(&self, bytes: &[u8]) -> Result<Self> {
        check(self.before >= 20)?;
        Ok(Self {
            plain: prefix_body(&self.plain, bytes)?,
            sample: prefix_body(&self.sample, bytes)?,
            before: self.before + bytes.len() as i32 - 20,
            length: self.length,
        })
    }
    pub fn prefixed(&self, p: &Parcel, bytes: &[u8]) -> Result<Frame> {
        self.with_prefix(bytes)?.parse(p)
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
// Narrow the set of templates before reading a variable-length Intent.
// This is only a lookup hint. The complete template is validated afterwards.
pub(super) fn component_hint(p: &Parcel, package: &str) -> Result<(String, i32)> {
    component_header(p, package, false)
}

pub(super) fn component_header(
    p: &Parcel,
    package: &str,
    diagnostic: bool,
) -> Result<(String, i32)> {
    let at = p.pos();
    let answer = (|| {
        let skip = |p: &Parcel| -> Result {
            let n = bounded(p, -1, 8192)?;
            if n >= 0 {
                p.seek(p.pos() + ((n + 4) & !3))?;
            }
            Ok(())
        };
        p.expect(1)?;
        skip(p)?; // action
        let action = p.pos() - at > 8;
        let uri = p.int()?;
        match uri {
            0 => {}
            1..=3 => skip(p)?,
            _ => return Err(BAD_VALUE),
        }
        skip(p)?; // type
        skip(p)?; // identifier
        let flags = p.int()?;
        let extended = p.int()?;
        let before = p.pos();
        skip(p)?; // explicit package
        let scoped = p.pos() - before > 4;
        let owner = p.optional()?;
        if diagnostic && owner.as_deref() != Some(package) {
            // Count only routing fields. Never emit an arbitrary action,
            // package, URL, component or application payload.
            let route = if owner.is_some() {
                "foreign"
            } else {
                "implicit"
            };
            eprintln!(
                "APK_ACTIVITY_ROUTE kind={route} action={action} uri={uri} flags={flags:x} extended={extended:x} scoped={scoped}"
            );
        }
        check(owner.as_deref() == Some(package))?;
        Ok((p.name()?, flags))
    })();
    p.seek(at)?;
    answer
}

pub(super) fn explicit_action(p: &Parcel) -> Result<Option<Vec<u8>>> {
    let at = p.pos();
    p.expect(1)?;
    let (len, padding) = padded(p, 255)?;
    let bytes = if len >= 0 {
        let bytes = p.flat(at, 20 + padding)?;
        android_navigation::explicit_action(&bytes).then_some(bytes)
    } else {
        None
    };
    p.seek(at)?;
    Ok(bytes)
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
    /// Android media clients announce audio effect sessions even when no
    /// effects panel is installed. Check the complete, implicit Intent and
    /// scalar extras. These actions are never delivered to local receivers.
    pub fn media_announcement(&self, p: &Parcel, at: i32) -> Result {
        p.seek(at)?;
        p.expect(1)?;
        let (size, padded) = padded(p, 255)?;
        check(size > 0)?;
        p.seek(at + 8 + padded)?;
        p.expect(0)?;
        p.expect(-1)?;
        p.expect(-1)?;
        let action = p.flat(at + 8, size)?;
        check(matches!(
            action.as_slice(),
            b"android.media.action.OPEN_AUDIO_EFFECT_CONTROL_SESSION"
                | b"android.media.action.CLOSE_AUDIO_EFFECT_CONTROL_SESSION"
                | b"com.android.music.metachanged"
                | b"com.android.music.playstatechanged"
                | b"com.android.music.playbackcomplete"
                | b"com.android.music.queuechanged"
        ))?;
        let bytes = p.flat(at, 20 + padded)?;
        check(
            bytes[8 + size as usize..8 + padded as usize]
                .iter()
                .all(|b| *b == 0),
        )?;
        p.seek(at)?;
        self.data()?.catalog.broadcast[0].prefixed(p, &bytes)?;
        Ok(())
    }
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
        let mut must_scope = false;
        if size > 0 {
            let action = &bytes[..end as usize];
            let width = if let Some(n) =
                android_broadcast::decode_action(self.id.name.as_bytes(), action)
            {
                n
            } else {
                check(id < 0)?;
                must_scope = true;
                android_broadcast::decode_private_action(action).ok_or(BAD_VALUE)?
            };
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
                if index == 0 && must_scope {
                    continue;
                }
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
        if android_content::app_route(&bytes)
            || android_content::local_link(&bytes)
            || android_content::web_view(&bytes)
        {
            return Ok(bytes);
        }
        let key = android_content::activity_data(&bytes).ok_or(BAD_VALUE)?;
        let authority = authority(&key)?;
        check(
            (authority == "com.android.contacts" && data.catalog.grants.contacts & 1 != 0)
                || data
                    .providers
                    .iter()
                    .any(|pr| pr.available(authority) && !data.catalog.disabled(&pr.component)),
        )?;
        Ok(bytes)
    }
    /// Only immutable, explicit, same-package activities with a measured
    /// launch template. No foreign URI, fill-in, result or permission grants.
    pub fn pending_activity(&self, p: &Parcel) -> Result<(Call, Option<Vec<u8>>)> {
        let data = self.data()?;
        let prefix = explicit_action(p)?;
        {
            let target = &data.tasks()?.targets.candidate(p)?;
            check(target.ordinary_task && !data.catalog.disabled(&target.name))?;
            let (intent, nested, launch) = trial(p, || target.decoded(p, prefix.as_deref(), None))?;
            check(
                !nested
                    && matches!(
                        launch,
                        Launch::Push | Launch::SingleTop | Launch::SingleTask
                    ),
            )?;
            Ok((
                Call {
                    target: target.clone(),
                    intent,
                    request: -1,
                    nested: false,
                    result: None,
                    launch,
                },
                prefix,
            ))
        }
    }

    /// Return to the exact launcher, including its measured flags and
    /// categories. No incoming URI grants, foreign components or options.
    pub fn relaunch(&self, app: &Handle, caller: &Handle, p: &Parcel) -> Result<Call> {
        application(p, app)?;
        check(p.name()? == self.id.name)?;
        p.expect(-1)?;
        let data = self.data()?;
        let tasks = data.tasks()?;
        let target = &tasks.targets.target(&self.id.launcher)?;
        check(target.ordinary_task)?;
        check(target.forwarded_main.is_some() && !data.catalog.disabled(&target.name))?;
        let intent = tasks.children()?.entry.parse(p)?;
        let call = Call::read(p, caller, target, intent, false, target.mode.implicit())?;
        check(call.request < 0)?;
        Ok(call)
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
            explicit_action(p)?
        } else {
            self.data_prefix(p).ok()
        };
        p.seek(start)?;
        if let Ok(target) = &tasks.targets.candidate(p)
            && !data.catalog.disabled(&target.name)
        {
            if startup
                && target.name != self.id.launcher
                && let Some(document) = &target.forwarded_document
                && let Ok(intent) = document.parse(p)
            {
                let (mime, options) = tasks.children()?.document.as_ref().ok_or(BAD_VALUE)?;
                check(p.name()? == *mime)?;
                application(p, caller)?;
                p.expect(-1)?;
                let request = bounded(p, -1, i32::MAX)?;
                p.expect(0)?;
                p.expect(0)?;
                let at = p.pos();
                if p.boolean()? {
                    p.seek(at)?;
                    matching(p, options)?;
                }
                p.finish()?;
                println!("APK_DOCUMENT_FORWARDED result={}", u8::from(request >= 0));
                // Fresh task, distinct target and no other document
                // instance. Its reply is scoped to the original caller.
                return Ok(Call {
                    target: target.clone(),
                    intent,
                    request,
                    nested: false,
                    result: None,
                    launch: Launch::Push,
                });
            }
            if let Some(example) = target.forwarded_main.as_ref()
                && let Ok((body, _, launch)) = trial(p, || target.flagged(p, example, None))
            {
                let call = if startup && launch == Launch::Reset {
                    // A fresh MAIN/LAUNCHER reset creates an independent
                    // root. No result belongs to the retired splash.
                    Call::read_main_reset(p, caller, target, body)?
                } else {
                    Call::read(p, caller, target, body, false, launch)?
                };
                check(call.request < 0)?;
                println!("APK_MAIN_FORWARDED startup={}", u8::from(startup));
                return Ok(call);
            }
            let entry = if startup {
                Some(&tasks.children()?.entry)
            } else {
                None
            };
            if let Some(link) = prefix.as_deref().filter(|v| android_content::web_view(v))
                && !startup
                && target.mode.implicit() == Launch::Push
                && let Ok(body) = trial(p, || {
                    let packaged = target
                        .normal
                        .filter
                        .with_package(target.normal.flags + 8, &self.id.name)?;
                    let scoped = packaged.with_prefix(link)?;
                    if let Ok(intent) = scoped.parse(p) {
                        return Ok(intent);
                    }
                    let bundle = scoped.extras(p)?;
                    check(android_extras::local_activity(&bundle, &self.id.name))?;
                    scoped.with_bundle(&bundle)
                })
            {
                let call = Call::read(p, caller, target, body, false, Launch::Push)?;
                println!("APK_CONTENT_START result={}", u8::from(call.request >= 0));
                return Ok(call);
            }
            let decoded = trial(p, || target.decoded(p, prefix.as_deref(), entry));
            if decoded.is_err()
                && !startup
                && prefix.as_deref().is_none_or(android_content::local_link)
                && target.mode.implicit() == Launch::Push
                && target.ordinary_task
                && let Ok(intent) = trial(p, || {
                    // Preserve only the explicit local delivery. No flags,
                    // provider access, foreign targets, ClipData or grants.
                    let shifted;
                    let filter = if let Some(data) = &prefix {
                        shifted = target.normal.filter.with_prefix(data)?;
                        &shifted
                    } else {
                        &target.normal.filter
                    };
                    let bundle = filter.extras(p)?;
                    check(android_extras::local_activity(&bundle, &self.id.name))?;
                    filter.with_bundle(&bundle)
                })
            {
                let call = Call::read(p, caller, target, intent, false, Launch::Push)?;
                println!(
                    "APK_ACTIVITY_LOCAL_EXTRAS result={}",
                    u8::from(call.request >= 0)
                );
                return Ok(call);
            }
            if let Ok((intent, nested, launch)) = decoded {
                let call = Call::read(p, caller, target, intent, nested, launch)?;
                if !startup && prefix.is_some() {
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
            if let Ok(intent) = route.launch.deliver(p, &route.delivery) {
                let target = &tasks.targets.target(&component.name)?;
                let launch = target.mode.implicit();
                let call = Call::read(p, caller, target, intent, false, launch)?;
                println!("APK_ACTION_START result={}", u8::from(call.request >= 0));
                return Ok(call);
            }
        }
        p.seek(start)?;
        tasks.targets.report_miss(p, &data.catalog);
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
    fn read_main_reset(
        p: &Parcel,
        caller: &Handle,
        target: &Rc<Target>,
        intent: Frame,
    ) -> Result<Self> {
        check(target.ordinary_task)?;
        p.expect(-1)?;
        application(p, caller)?;
        p.expect(-1)?;
        let request = bounded(p, -1, i32::MAX)?;
        let only_if_needed = bit(p)?; // START_FLAG_ONLY_IF_NEEDED
        check(request < 0 || only_if_needed)?;
        p.expect(0)?;
        p.expect(0)?;
        p.finish()?;
        Ok(Self {
            target: target.clone(),
            intent,
            request: -1,
            result: None,
            nested: false,
            launch: Launch::Reset,
        })
    }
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
    // A retired caller's already-encoded reply stays with the slot until
    // the original parent resumes. Its replacement is not a result caller.
    pub fn result_slot(&self) -> i32 {
        if self.result.is_some() {
            0
        } else {
            self.request
        }
    }

    pub fn finish(
        &self,
        children: &Children,
        p: &Parcel,
        code: i32,
        present: i32,
    ) -> Result<Option<Frame>> {
        check((self.request < 0 || self.result.is_none()) && matches!(present, 0 | 1))?;
        let intent = if present != 0 {
            p.seek(p.pos() - 4)?;
            // A result is delivered to the existing caller, never resolved
            // as a new launch. Preserve a private action, matching all other
            // fields to the measured empty Intent and scalar Bundle layout.
            Some(children.reply.result_intent(p)?)
        } else {
            None
        };
        // All Call records here are nested Activities. Android's
        // FINISH_TASK_WITH_ROOT_ACTIVITY (finishAndRemoveTask) removes
        // the task only at its root. A child still finishes normally
        // and must deliver any pending result back to its caller.
        check(matches!(p.int()?, 0 | 1))?;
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
            return Ok(Some(body));
        }
        Ok(None)
    }
}
