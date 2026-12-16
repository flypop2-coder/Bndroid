//! Session-local notifications and on-screen text toasts. Never inflate
//! RemoteViews or execute a PendingIntent in the manager.
use super::channels::Channels;
use crate::package::{bit, bounded, check};
use bndr_binder::{codes::*, *};
use bndr_sm::android_clip;
use std::collections::VecDeque;
const LIMIT: i32 = 48 * 1024;
struct Alert {
    tag: Option<String>,
    id: i32,
    when: i64,
    body: Frame,
}
struct Toast {
    token: Handle,
    callback: Option<Handle>,
    text: Frame,
    id: i32,
    duration: i64,
    until: Option<i64>,
    cancelled: bool,
}
impl Toast {
    fn read(p: &Parcel, class: Class) -> Result<Self> {
        let token = p.object()?;
        check(token.remote())?;
        p.expect(1)?;
        let at = p.pos();
        let plain = bit(p)?;
        let len = bounded(p, 1, 4096)?;
        let size = 8 + ((len + 4) & !3) + if plain { 0 } else { 4 };
        check(size <= 4096)?;
        let bytes = p.flat(at, size)?;
        check(android_clip::plain_text(&bytes))?;
        p.seek(at + size)?;
        let duration = if bit(p)? { 3500 } else { 2000 };
        bit(p)?;
        p.expect(0)?;
        let callback = p.binder()?;
        if let Some(b) = &callback {
            check(b.remote())?;
            b.associate(class)?
        }
        p.finish()?;
        Ok(Self {
            token,
            callback,
            text: Frame::from_flat(&bytes)?,
            id: 0,
            duration,
            until: None,
            cancelled: false,
        })
    }
    fn callback(&self, code: u32) {
        if let Some(b) = &self.callback
            && let Err(e) = b.oneway(code, |_| Ok(()))
        {
            eprintln!("APK_TOAST_CALLBACK_FAILED status={e}")
        }
    }
}
pub struct Notifications {
    callback: Class,
    channels: Channels,
    alerts: Vec<Alert>,
    queue: VecDeque<Toast>,
    generation: i32,
}
fn reply(out: &mut Parcel, n: i32) -> Result {
    out.success()?;
    out.put_int(n)
}
impl Notifications {
    pub fn new() -> Result<Self> {
        Ok(Self {
            callback: Class::define(c"android.app.ITransientNotificationCallback")?,
            channels: Channels::default(),
            alerts: Vec::new(),
            queue: VecDeque::new(),
            generation: 0,
        })
    }
    fn enqueue(&mut self, p: &Parcel, out: &mut Parcel) -> Result {
        let Ok(mut toast) = Toast::read(p, self.callback) else {
            return reply(out, 0);
        };
        if let Some(old) = self
            .queue
            .iter_mut()
            .find(|t| !t.cancelled && t.token == toast.token)
        {
            if old.until.is_none() {
                old.duration = toast.duration
            }
            return reply(out, 1);
        }
        if self.queue.len() == 5 || self.generation == i32::MAX {
            return reply(out, 0);
        }
        self.generation += 1;
        toast.id = self.generation;
        self.queue.push_back(toast);
        reply(out, 1)
    }
    fn post(&mut self, pkg: &str, enabled: bool, p: &Parcel, out: &mut Parcel) -> Result {
        if p.name().as_deref() != Ok(pkg) {
            return out.status(Security);
        }
        let (Ok(tag), Ok(id), Ok(1)) = (p.optional(), p.int(), p.int()) else {
            return out.status(IllegalArgument);
        };
        let at = p.pos();
        let len = p.remaining() - 4;
        if len < 4
            || p.int() != Ok(1)
            || p.seek(p.size() - 4).is_err()
            || p.int() != Ok(0)
            || !p.end()
        {
            return out.status(IllegalArgument);
        }
        if self.store(enabled, tag, id, p, at, len).is_err() {
            return out.status(IllegalArgument);
        }
        out.success()
    }

    pub(crate) fn remove_service(&mut self, id: i32) {
        self.alerts
            .retain(|alert| alert.tag.is_some() || alert.id != id);
    }

    pub(crate) fn store(
        &mut self,
        enabled: bool,
        tag: Option<String>,
        id: i32,
        p: &Parcel,
        at: i32,
        len: i32,
    ) -> Result {
        if !enabled || self.channels.empty() {
            println!("APK_NOTIFICATION_BLOCKED id={id}");
            return Ok(());
        }
        if len > LIMIT {
            return Err(BAD_VALUE);
        }
        let slot = self.alerts.iter().position(|a| a.id == id && a.tag == tag);
        let total = self
            .alerts
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != slot)
            .map(|(_, a)| a.body.size())
            .sum::<i32>()
            + len;
        if total > LIMIT || slot.is_none() && self.alerts.len() >= 8 {
            return Ok(());
        }
        let Ok(body) = p.slice(at, len) else {
            return Err(BAD_VALUE);
        };
        if let Some(i) = slot {
            self.alerts.remove(i);
        }
        self.alerts.push(Alert {
            tag,
            id,
            when: time::wall(),
            body,
        });
        println!(
            "APK_NOTIFICATION_POST update={} active={}",
            u8::from(slot.is_some()),
            self.alerts.len()
        );
        Ok(())
    }
    fn list(&self, pkg: &str, out: &mut Parcel) -> Result {
        reply(out, 1)?;
        out.put_int(self.alerts.len() as i32)?;
        if !self.alerts.is_empty() {
            out.put_name("android.service.notification.StatusBarNotification")?
        }
        for a in self.alerts.iter().rev() {
            out.put_int(1)?;
            out.put_name(pkg)?;
            out.put_name(pkg)?;
            out.put_int(a.id)?;
            out.put_int(a.tag.is_some().into())?;
            if let Some(tag) = &a.tag {
                out.put_name(tag)?
            }
            out.put_int(calling_uid() as i32)?;
            out.put_int(calling_pid())?;
            out.copy(&a.body)?;
            out.put_int(0)?;
            out.put_long(a.when)?;
            out.put_int(0)?;
            out.put_int(0)?;
        }
        Ok(())
    }
    pub fn query(
        &mut self,
        pkg: &str,
        screen: bool,
        enabled: bool,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        if p.name().as_deref() != Ok(pkg) {
            return out.status(Security);
        }
        match code {
            NOTIFY_CHANNELS | NOTIFY_CHANNEL | NOTIFY_CREATE | NOTIFY_DELETE | NOTIFY_GROUPS
            | NOTIFY_GROUPS_EMPTY | NOTIFY_GROUPS_CREATE | NOTIFY_GROUP | NOTIFY_GROUP_DELETE => {
                self.channels.query(pkg, code, p, out)
            }
            // This package owns its notifications. No independently
            // installed notification delegate is available in this session.
            NOTIFY_SET_DELEGATE => {
                let delegate = p.read_string(255)?;
                p.finish()?;
                if delegate.is_some() {
                    return out.status(Security);
                }
                out.success()
            }
            NOTIFY_GET_DELEGATE => {
                p.finish()?;
                out.success()?;
                out.put_string(None)
            }
            NOTIFY_POST => self.post(pkg, screen && enabled, p, out),
            NOTIFY_DISMISS | NOTIFY_DISMISS_ALL | NOTIFY_ACTIVE => {
                let filter = if code == NOTIFY_DISMISS {
                    if p.name().as_deref() != Ok(pkg) {
                        return out.status(Security);
                    }
                    let (Ok(tag), Ok(id)) = (p.optional(), p.int()) else {
                        return out.status(IllegalArgument);
                    };
                    Some((tag, id))
                } else {
                    None
                };
                if p.int() != Ok(0) || !p.end() {
                    return out.status(Security);
                }
                if code == NOTIFY_ACTIVE {
                    return self.list(pkg, out);
                }
                let before = self.alerts.len();
                self.alerts.retain(|a| {
                    filter
                        .as_ref()
                        .is_some_and(|(tag, id)| a.id != *id || a.tag != *tag)
                });
                let active = self.alerts.len();
                if active != before {
                    println!(
                        "APK_NOTIFICATION_REMOVE count={} active={active}",
                        before - active
                    )
                }
                out.success()
            }
            NOTIFY_TEXT if screen => self.enqueue(p, out),
            NOTIFY_TEXT | NOTIFY_CUSTOM => reply(out, 0),
            NOTIFY_CANCEL => {
                let (Ok(token), true) = (p.object(), p.end()) else {
                    return out.status(IllegalArgument);
                };
                if let Some(i) = self
                    .queue
                    .iter()
                    .position(|t| !t.cancelled && t.token == token)
                {
                    if i == 0 && self.queue[i].until.is_some() {
                        self.queue[i].cancelled = true
                    } else {
                        self.queue.remove(i);
                    }
                }
                out.success()
            }
            NOTIFY_ENABLED | NOTIFY_PACKAGE | NOTIFY_PAUSED | NOTIFY_BUBBLES | NOTIFY_POLICY
            | NOTIFY_IMPORTANCE => {
                if code == NOTIFY_PACKAGE && p.int() != Ok(calling_uid() as i32) {
                    return out.status(Security);
                }
                if !p.end() {
                    return out.status(IllegalArgument);
                }
                reply(
                    out,
                    match code {
                        NOTIFY_IMPORTANCE if enabled => 3,
                        NOTIFY_ENABLED | NOTIFY_PACKAGE if enabled => 1,
                        _ => 0,
                    },
                )
            }
            _ => {
                eprintln!("APK_NOTIFICATION_UNSUPPORTED code={code}");
                Err(UNKNOWN)
            }
        }
    }
    // Callbacks follow the frame acknowledgement, including cancellation
    // and expiry. Polling the head alone never starts the timer.
    pub fn update(&mut self, code: u32, p: &Parcel, out: &mut Parcel, now: i64) -> Result {
        let (Ok(shown @ 0..), true) = (p.int(), p.end()) else {
            return out.status(IllegalArgument);
        };
        if now < 0 {
            return out.status(IllegalArgument);
        }
        let Some(head) = self.queue.front_mut() else {
            return if code == 2 {
                reply(out, 0)
            } else {
                out.success()
            };
        };
        let remove = head.cancelled || head.until.is_some_and(|end| now >= end);
        if code == 2 {
            reply(out, if remove { 0 } else { head.id })?;
            if !remove && head.id != shown {
                out.copy(&head.text)?
            }
            return Ok(());
        }
        if code != 3 {
            return Err(UNKNOWN);
        }
        if shown == 0
            && remove
            && let Some(until) = head.until
        {
            println!(
                "APK_TOAST_HIDE id={} reason={} elapsed_ms={}",
                head.id,
                if head.cancelled { "cancel" } else { "timeout" },
                now - until + head.duration
            );
            head.callback(TOAST_HIDDEN);
            self.queue.pop_front();
        } else if shown == head.id && head.until.is_none() {
            head.until = Some(now + head.duration);
            head.callback(TOAST_SHOWN);
        }
        out.success()
    }
}
