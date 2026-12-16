//! Local media foreground services. The manager never executes notification
//! actions and the service cannot outlive the owning application session.
use super::*;

const MEDIA_PLAYBACK: i32 = 2;
const FROM_MANIFEST: i32 = -1;
const REMOVE: i32 = 1;
const DETACH: i32 = 2;

pub(super) fn media_service(cx: &Context, target: usize) -> Result<i32> {
    let catalog = &cx.pkg.data()?.catalog;
    let declared = catalog
        .local
        .iter()
        .find(|s| s.installed == target)
        .ok_or(BAD_VALUE)?
        .foreground_types;
    check(
        catalog.grants.foreground
            && catalog.grants.media_playback
            && declared & MEDIA_PLAYBACK != 0,
    )?;
    Ok(declared)
}

#[derive(Default)]
pub(super) struct State {
    notification: Option<i32>,
    kind: i32,
}
impl State {
    pub(super) fn active(&self) -> bool {
        self.notification.is_some()
    }
    pub(super) fn clear(&mut self, alerts: &mut Notifications) {
        if let Some(id) = self.notification.take() {
            alerts.remove_service(id);
        }
        self.kind = 0;
    }
}

impl Services {
    pub(super) fn foreground(
        &mut self,
        cx: &Context,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
        alerts: &mut Notifications,
    ) -> Result {
        let Ok(slot) = self.component_token(cx, p) else {
            return out.status(Security);
        };
        let service = self.slot(slot)?;
        let state = &mut service.foreground;
        if code == ACTIVITY_FOREGROUND_TYPE {
            p.finish()?;
            out.success()?;
            return out.put_int(state.kind);
        }
        let id = p.int()?;
        if id == 0 {
            p.expect(0)?;
            let flags = p.int()?;
            let _kind = p.int()?;
            p.finish()?;
            if flags & !(REMOVE | DETACH) != 0 {
                return out.status(IllegalArgument);
            }
            if flags & REMOVE != 0 {
                state.clear(alerts);
            } else if flags & DETACH != 0 {
                state.notification = None;
            }
            state.kind = 0;
        } else {
            let Ok(declared) = media_service(cx, service.target) else {
                return out.status(Security);
            };
            if service.stopping || p.int() != Ok(1) {
                return out.status(IllegalState);
            }
            // Notification (version 1), then flags and foreground service type.
            let n = p.remaining() - 8;
            if !(4..=512 * 1024).contains(&n) || p.int() != Ok(1) {
                return out.status(IllegalArgument);
            }
            let at = p.pos() - 4;
            p.seek(at + n)?;
            p.expect(0)?;
            let requested = p.int()?;
            p.finish()?;
            let kind = if requested == FROM_MANIFEST {
                declared
            } else {
                requested
            };
            if kind != MEDIA_PLAYBACK {
                return out.status(IllegalArgument);
            }
            let enabled = cx.pkg.data()?.catalog.grants.notifications;
            if alerts.store(enabled, None, id, p, at, n).is_err() {
                return out.status(IllegalArgument);
            }
            if state.notification != Some(id) {
                state.clear(alerts);
            }
            state.kind = kind;
            state.notification = enabled.then_some(id);
        }
        println!("APK_SERVICE_FOREGROUND slot={slot} type={}", state.kind);
        out.success()
    }
}
