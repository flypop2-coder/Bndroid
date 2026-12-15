//! Immutable, process-local PendingIntent tokens. A token's identity owns
//! both the current payload and any scheduled one-shot delivery.
use super::{Clocks, Deadline, Receivers};
use crate::package::{self, BroadcastRoute, Call, Package, check};
use crate::tasks;
use bndr_binder::{codes::*, *};
const ONCE: i32 = 0x40000000;
const NO_CREATE: i32 = 0x20000000;
const CANCEL: i32 = 0x10000000;
const UPDATE: i32 = 0x08000000;
const IMMUTABLE: i32 = 0x04000000;
enum Delivery {
    Broadcast(BroadcastRoute, Frame),
    Activity(Call, Option<Vec<u8>>),
}
impl Delivery {
    fn kind(&self) -> i32 {
        match self {
            Self::Broadcast(..) => 1,
            Self::Activity(..) => 2,
        }
    }
    fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Broadcast(a, _), Self::Broadcast(b, _)) => {
                a.scoped == b.scoped
                    && component(a) == component(b)
                    && a.action == b.action
                    && a.identifier == b.identifier
            }
            (Self::Activity(a, left), Self::Activity(b, right)) => {
                left == right && a.target.name == b.target.name && a.launch == b.launch
            }
            _ => false,
        }
    }
}
struct Pending {
    token: Handle,
    delivery: Delivery,
    request: i32,
    once: bool,
    alarm: Option<Deadline>,
}
pub struct Senders {
    class: Class,
    slots: Vec<Pending>,
}
fn answer(out: &mut Parcel, token: Option<&Handle>) -> Result {
    out.success()?;
    out.put_binder(token)
}
fn parse(pkg: &Package, p: &Parcel, kind: i32) -> Result<(i32, i32, Delivery)> {
    p.optional()?;
    check(p.binder()?.is_none())?;
    p.expect(-1)?;
    let request = p.int()?;
    p.expect(1)?;
    let delivery = match kind {
        1 => {
            let (route, intent) = pkg.broadcast(p)?;
            Delivery::Broadcast(route, intent)
        }
        2 if pkg.id.screen => {
            let (call, action) = pkg.pending_activity(p)?;
            Delivery::Activity(call, action)
        }
        _ => return Err(BAD_VALUE),
    };
    p.expect(-1)?;
    let flags = p.int()?;
    check(
        flags & IMMUTABLE != 0 && flags & !(ONCE | NO_CREATE | CANCEL | UPDATE | IMMUTABLE) == 0,
    )?;
    p.expect(0)?;
    p.expect(0)?;
    p.finish()?;
    Ok((request, flags, delivery))
}
fn payload(p: &Parcel) -> Result<i32> {
    check(p.binder()?.is_none())?;
    let result = p.int()?;
    p.expect(0)?;
    p.expect(-1)?;
    check(p.binder()?.is_none())?;
    p.expect(-1)?;
    p.expect(0)?;
    p.finish()?;
    Ok(result)
}
fn component(route: &BroadcastRoute) -> Option<usize> {
    route.target.as_ref().map(|r| r.component)
}
impl Senders {
    pub fn new() -> Result<Self> {
        Ok(Self {
            class: Class::define(c"android.content.IIntentSender")?,
            slots: Vec::new(),
        })
    }
    fn lookup(&self, p: &Parcel) -> Option<usize> {
        let token = p.object().ok()?;
        self.slots.iter().position(|s| s.token == token)
    }
    fn obtain(&mut self, pkg: &Package, p: &Parcel, out: &mut Parcel) -> Result {
        let (Ok(kind @ 1..=5), Ok(owner)) = (p.int(), p.name()) else {
            return out.status(Security);
        };
        if owner != pkg.id.name {
            return out.status(Security);
        }
        let at = p.pos();
        let Ok((request, flags, delivery)) = parse(pkg, p, kind) else {
            println!(
                "APK_SENDER_UNAVAILABLE type={kind} consumed={} remaining={}",
                p.pos() - at,
                p.remaining()
            );
            return answer(out, None);
        };
        let once = flags & ONCE != 0;
        let slot = self.slots.iter().position(|s| {
            s.request == request && s.once == once && s.delivery.same_target(&delivery)
        });
        if let Some(i) = slot
            && flags & CANCEL == 0
        {
            let item = &mut self.slots[i];
            if flags & UPDATE != 0 {
                item.delivery = delivery
            }
            println!(
                "APK_PENDING_REUSE updated={}",
                u8::from(flags & UPDATE != 0)
            );
            return answer(out, Some(&item.token));
        }
        if flags & NO_CREATE != 0 {
            if let Some(i) = slot {
                self.slots.remove(i);
            }
            println!("APK_PENDING_MISS");
            return answer(out, None);
        }
        if slot.is_none() && self.slots.len() >= 32 {
            return out.status(IllegalState);
        }
        let token = self.class.token()?;
        answer(out, Some(&token))?;
        let item = Pending {
            token,
            delivery,
            request,
            once,
            alarm: None,
        };
        if let Some(i) = slot {
            self.slots[i] = item
        } else {
            self.slots.push(item)
        }
        println!(
            "APK_PENDING_CREATE once={} replaced={} live={}",
            u8::from(once),
            u8::from(slot.is_some()),
            self.slots.len()
        );
        Ok(())
    }
    fn dispatch(
        &mut self,
        index: usize,
        receivers: &Receivers,
        pkg: &Package,
        app: &Handle,
        result: i32,
        alarm: bool,
    ) -> i32 {
        let item = &mut self.slots[index];
        if alarm {
            item.alarm = None
        }
        let Delivery::Broadcast(route, intent) = &item.delivery else {
            return -1;
        };
        let sent = receivers
            .send(pkg, app, route, intent, result)
            .unwrap_or(-1);
        if item.once {
            self.slots.remove(index);
        }
        println!(
            "APK_PENDING_SEND alarm={} delivered={sent} live={}",
            u8::from(alarm),
            self.slots.len()
        );
        if sent < 0 { -1 } else { 0 }
    }
    pub fn query(
        &mut self,
        receivers: &Receivers,
        stack: &mut tasks::Stack,
        cx: &mut tasks::Context,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        let pkg = &*cx.pkg;
        let app = cx.app;
        if code == ACTIVITY_SENDER {
            return self.obtain(pkg, p, out);
        }
        if code == ACTIVITY_SEND && package::application(p, app).is_err() {
            return out.status(Security);
        }
        let slot = self.lookup(p);
        if code == ACTIVITY_SEND {
            let Ok(result) = payload(p) else {
                return out.status(Unsupported);
            };
            let value = if let Some(i) = slot {
                if let Delivery::Activity(stored, _) = &self.slots[i].delivery {
                    let call = Call {
                        target: stored.target.clone(),
                        intent: stored.intent.slice(0, stored.intent.size())?,
                        request: -1,
                        result: None,
                        nested: false,
                        launch: stored.launch,
                    };
                    if self.slots[i].once {
                        self.slots.remove(i);
                    }
                    return stack.send_activity(cx, call, out);
                }
                self.dispatch(i, receivers, pkg, app, result, false)
            } else {
                println!("APK_PENDING_CANCELED");
                -1
            };
            out.success()?;
            return out.put_int(value);
        }
        if !p.end() {
            return out.status(IllegalArgument);
        }
        if code == ACTIVITY_CANCEL_SENDER {
            if let Some(i) = slot {
                self.slots.remove(i);
                println!(
                    "APK_PENDING_CANCEL live={} scheduled={}",
                    self.slots.len(),
                    self.scheduled()
                )
            }
            return out.success();
        }
        let Some(i) = slot else {
            return out.status(IllegalState);
        };
        out.success()?;
        out.put_int(1)?;
        out.put_name(&pkg.id.name)?;
        out.put_int(calling_uid() as i32)?;
        out.put_bool(true)?;
        out.put_int(self.slots[i].delivery.kind())
    }
    fn scheduled(&self) -> usize {
        self.slots.iter().filter(|s| s.alarm.is_some()).count()
    }
    pub fn alarm(&mut self, p: &Parcel, out: &mut Parcel, kind: i32, time: i64) -> Result {
        let slot = self.lookup(p);
        if !matches!(p.binder(), Ok(None)) {
            return out.status(IllegalArgument);
        }
        if kind == -1 {
            if !p.end() {
                return out.status(IllegalArgument);
            }
            if let Some(i) = slot {
                self.slots[i].alarm = None
            }
            println!("APK_PENDING_UNSCHEDULE scheduled={}", self.scheduled());
            return out.success();
        }
        let Some(i) = slot else {
            return out.status(Unsupported);
        };
        if !matches!(self.slots[i].delivery, Delivery::Broadcast(..))
            || !matches!(kind, 1 | 3)
            || p.int() != Ok(-1)
            || p.int() != Ok(0)
            || p.int() != Ok(0)
            || !p.end()
        {
            return out.status(Unsupported);
        }
        self.slots[i].alarm = Some(Deadline {
            time,
            elapsed: kind == 3,
        });
        println!(
            "APK_PENDING_SCHEDULE elapsed={} scheduled={}",
            u8::from(kind == 3),
            self.scheduled()
        );
        out.success()
    }
    pub(super) fn due(
        &mut self,
        receivers: &Receivers,
        pkg: &Package,
        app: &Handle,
        clocks: Clocks,
    ) -> Option<i64> {
        let mut i = 0;
        let mut wait = None;
        while i < self.slots.len() {
            if let Some(deadline) = self.slots[i].alarm {
                let delay = deadline.delay(clocks);
                if delay <= 0 {
                    let remove = self.slots[i].once;
                    self.dispatch(i, receivers, pkg, app, 0, true);
                    if remove {
                        continue;
                    }
                } else {
                    wait = Some(delay.min(wait.unwrap_or(i64::MAX)))
                }
            }
            i += 1
        }
        wait
    }
    pub fn unschedule_all(&mut self) {
        for item in &mut self.slots {
            item.alarm = None
        }
    }
}
