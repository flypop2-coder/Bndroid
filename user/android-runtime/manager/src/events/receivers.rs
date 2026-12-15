//! Dynamic registrations, sticky battery state and explicit local receivers.
use crate::package::{self, BroadcastRoute, Package, bit, bounded, check};
use bndr_binder::{codes::*, *};
use bndr_sm::android_broadcast::{self, Actions};

struct Subscription {
    target: Handle,
    actions: Option<Box<Actions>>,
    tick: bool,
    battery: bool,
}
#[derive(Default)]
pub struct Receivers {
    slots: Vec<Subscription>,
    next_minute: Option<i64>,
}
struct Filter {
    actions: Actions,
    local: usize,
    tick: bool,
    battery: bool,
}

fn constraints(p: &Parcel) -> Result<bool> {
    let mut matched = true;
    // Categories, schemes, static and resolved MIME types, MIME groups.
    for i in 0..5 {
        if !bit(p)? {
            continue;
        }
        let count = bounded(p, 0, 64)?;
        let mut empty = false;
        for _ in 0..count {
            empty |= p.optional()?.ok_or(BAD_VALUE)?.is_empty()
        }
        if count != 0 && (i >= 2 || i == 1 && !empty) {
            matched = false
        }
    }
    for i in 0..3 {
        for _ in 0..bounded(p, 0, 32)? {
            matched = false;
            p.optional()?.ok_or(BAD_VALUE)?;
            if i == 1 {
                p.optional()?.ok_or(BAD_VALUE)?;
                bit(p)?;
                bounded(p, -1, 65535)?;
            } else {
                bounded(p, 0, 4)?;
                for _ in 0..bounded(p, -1, 2048)? {
                    p.int()?;
                }
            }
        }
    }
    Ok(matched)
}
impl Filter {
    fn read(p: &Parcel, pkg: &str, mut actions: Actions) -> Result<Self> {
        let (mut local, mut tick, mut battery) = (0, false, false);
        let mut names = Vec::new();
        p.expect(1)?;
        for _ in 0..bounded(p, 0, 64)? {
            let name = p.name()?;
            tick |= name == "android.intent.action.TIME_TICK";
            battery |= name == "android.intent.action.BATTERY_CHANGED";
            names.push(name);
        }
        let matched = constraints(p)?;
        p.int()?;
        bit(p)?;
        bit(p)?;
        bit(p)?;
        bounded(p, 0, 2)?;
        p.int()?;
        p.expect(0)?;
        p.expect(0)?;
        let permission = p.optional()?;
        p.expect(0)?;
        let flags = bounded(p, 0, 7)?;
        check(flags & 4 == 0 || flags & 3 == 0)?;
        p.finish()?;
        if !matched {
            println!("APK_RECEIVER_FILTER requires_data=1")
        }
        if !matched || permission.is_some() {
            tick = false;
            battery = false
        } else {
            for name in names {
                local = if flags & 4 != 0 {
                    actions.register_private(pkg.as_bytes(), name.as_bytes())
                } else {
                    actions.register(pkg.as_bytes(), name.as_bytes())
                }
                .ok_or(BAD_VALUE)?;
            }
        }
        Ok(Self {
            actions,
            local,
            tick,
            battery,
        })
    }
}
fn deliver(app: &Handle, target: &Handle, intent: &Parcel, sticky: bool, result: i32) -> Result {
    app.oneway(APPLICATION_RECEIVER, |msg| {
        msg.put_binder(Some(target))?;
        msg.copy(intent)?;
        for x in [result, -1, 0, 0, sticky.into(), 1, 0, 2, -1, -1] {
            msg.put_int(x)?
        }
        Ok(())
    })
}
fn absent(pkg: &Package, p: &Parcel, start: i32) -> Result {
    let plain = &pkg.data()?.catalog.broadcast[0].plain;
    let base = plain.size();
    check((64..=256).contains(&base) && base <= p.size() - start)?;
    p.seek(start + 4)?;
    let action = (bounded(p, 1, 255)? + 4) & !3;
    check(base + action <= p.size() - start)?;
    p.seek(start + 28 + action)?;
    let mut len = base + action;
    match p.int()? {
        // No package restriction. An explicit ComponentName encodes two
        // UTF-16 strings in place of the null component word.
        -1 => {
            for _ in 0..2 {
                let n = bounded(p, 1, 255)?;
                let padded = (2 * n + 5) & !3;
                check(padded <= p.remaining())?;
                p.seek(p.pos() + padded)?;
                len += padded;
            }
            len += 4;
        }
        n @ 1..=255 => len += (n + 4) & !3,
        _ => return Err(BAD_VALUE),
    }
    check(len <= p.size() - start)?;
    check(android_broadcast::absent_peer(
        pkg.id.name.as_bytes(),
        &p.flat(start, len)?,
        &plain.flat(0, base)?,
    ))?;
    p.seek(start + len)
}
fn tail(p: &Parcel) -> Result {
    p.expect(-1)?;
    check(p.binder()?.is_none())?;
    for x in [-1, -1, 0, -1, -1, -1, -1, 0, 0, 0, 0] {
        p.expect(x)?
    }
    p.finish()
}

impl Receivers {
    pub fn query(
        &mut self,
        pkg: &Package,
        app: &Handle,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        if code == ACTIVITY_BROADCAST {
            return self.broadcast(pkg, app, p, out);
        }
        let add = code == ACTIVITY_RECEIVER;
        if add
            && (package::application(p, app).is_err()
                || p.name().as_deref() != Ok(pkg.id.name.as_str())
                || p.optional().is_err()
                || p.optional().is_err())
        {
            return out.status(Security);
        }
        let Ok(target) = p.binder() else {
            return out.status(IllegalArgument);
        };
        if target.as_ref().is_some_and(|b| !b.remote()) {
            return out.status(IllegalArgument);
        }
        if !add {
            let Some(target) = target.filter(|_| p.end()) else {
                return out.status(IllegalArgument);
            };
            let label = match self.slots.iter().find(|s| s.target == target) {
                Some(s) if s.battery => "BATTERY",
                Some(s) if s.actions.is_some() => "BROADCAST",
                _ => "RECEIVER",
            };
            let n = self.slots.len();
            self.slots.retain(|s| s.target != target);
            if !self.slots.iter().any(|s| s.tick) {
                self.next_minute = None
            }
            println!("APK_{label}_UNREGISTER removed={}", n - self.slots.len());
            return out.success();
        }
        let slot = self
            .slots
            .iter_mut()
            .find(|s| Some(&s.target) == target.as_ref());
        let actions = slot
            .as_ref()
            .and_then(|s| s.actions.as_deref())
            .cloned()
            .unwrap_or_else(Actions::empty);
        let Ok(f) = Filter::read(p, &pkg.id.name, actions) else {
            println!(
                "APK_RECEIVER_REJECTED add=1 offset={} size={} error=-3",
                p.pos(),
                p.size()
            );
            return out.status(IllegalArgument);
        };
        let battery = &pkg.data()?.catalog.battery;
        if let Some(target) = target {
            if f.battery && deliver(app, &target, battery, true, 0).is_err() {
                return out.status(IllegalState);
            }
            let entry = match slot {
                Some(old) => old,
                None => {
                    if self.slots.len() >= 32 {
                        return out.status(IllegalState);
                    }
                    if f.local == 0 {
                        println!(
                            "APK_{}_REGISTER tick={}",
                            if f.battery { "BATTERY" } else { "RECEIVER" },
                            u8::from(f.tick)
                        )
                    }
                    self.slots.push(Subscription {
                        target,
                        actions: None,
                        tick: false,
                        battery: false,
                    });
                    self.slots.last_mut().ok_or(FAILED)?
                }
            };
            if f.local > 0 {
                entry.actions = Some(Box::new(f.actions));
                println!("APK_BROADCAST_REGISTER actions={}", f.local)
            }
            entry.tick |= f.tick;
            entry.battery |= f.battery;
        }
        out.success()?;
        if f.battery {
            println!("APK_BATTERY_STICKY present=0 plugged=1");
            out.copy(battery)
        } else {
            out.put_int(0)
        }
    }
    fn broadcast(&self, pkg: &Package, app: &Handle, p: &Parcel, out: &mut Parcel) -> Result {
        if package::application(p, app).is_err() || p.optional().is_err() {
            return out.status(Security);
        }
        let at = p.pos();
        let broadcast = pkg.broadcast(p);
        let widget = broadcast.is_err() && pkg.empty_widget_update(p, at).is_ok();
        let media = broadcast.is_err() && !widget && pkg.media_announcement(p, at).is_ok();
        if broadcast.is_err() && !widget && !media && absent(pkg, p, at).is_err() {
            return out.status(Security);
        }
        if tail(p).is_err() {
            return out.status(IllegalArgument);
        }
        if let Ok((route, intent)) = broadcast {
            let Ok(sent) = self.send(pkg, app, &route, &intent, -1) else {
                return out.status(IllegalState);
            };
            println!(
                "APK_BROADCAST_SEND scoped={} delivered={sent}",
                u8::from(route.scoped)
            );
        } else if media {
            println!("APK_MEDIA_ANNOUNCEMENT delivered=0");
        } else if widget {
            println!("APK_WIDGET_UPDATE hosts=0 delivered=0")
        } else {
            println!("APK_BROADCAST_ABSENT delivered=0")
        }
        out.success()?;
        out.put_int(0)
    }
    pub fn send(
        &self,
        pkg: &Package,
        app: &Handle,
        route: &BroadcastRoute,
        intent: &Parcel,
        result: i32,
    ) -> Result<i32> {
        if let Some(t) = &route.target {
            if pkg.data()?.catalog.components[t.component].state.get() == 2 {
                return Ok(0);
            }
            app.oneway(APPLICATION_MANIFEST_RECEIVER, |msg| {
                msg.copy(intent)?;
                msg.copy(&t.info)?;
                msg.copy(&t.compatibility)?;
                for x in [result, -1, 0, 0, 1, 0, 2, -1, -1] {
                    msg.put_int(x)?
                }
                Ok(())
            })?;
            println!("APK_MANIFEST_RECEIVER scheduled=1");
            return Ok(1);
        }
        let mut sent = 0;
        for slot in &self.slots {
            if slot
                .actions
                .as_ref()
                .is_some_and(|a| a.contains(route.action.as_bytes()))
            {
                deliver(app, &slot.target, intent, false, result)?;
                sent += 1
            }
        }
        Ok(sent)
    }
    pub fn tick(&mut self, pkg: &Package, app: &Handle, now: i64) -> Option<i64> {
        if now < 0 || !self.slots.iter().any(|s| s.tick) {
            return None;
        }
        let next = now.checked_add(60000 - now % 60000)?;
        let tick = &pkg.data().ok()?.tick;
        if self.next_minute.is_some_and(|time| time <= now) {
            let sent = self
                .slots
                .iter()
                .filter(|s| s.tick && deliver(app, &s.target, tick, false, 0).is_ok())
                .count();
            println!("APK_RECEIVER_MINUTE delivered={sent}");
        }
        self.next_minute = Some(next);
        Some(next - now)
    }
}
