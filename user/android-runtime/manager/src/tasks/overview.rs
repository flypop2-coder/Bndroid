//! Home, Recents and paired sharing. The same lifecycle transition parks
//! the visible Activity for gestures, moveTaskToBack and an accepted SEND.
use super::*;
#[cfg(feature = "paired")]
use crate::kernel::share;
use crate::system::System;

impl Stack {
    pub(super) fn available(&self, cx: &Context) -> bool {
        cx.started()
            && !self.draining
            && matches!(self.pending, Pending::Idle)
            && cx
                .pkg
                .data()
                .and_then(|d| d.preview())
                .is_ok_and(|d| d.pause.is_some())
    }
    pub(super) fn can_park(&self, cx: &Context) -> bool {
        self.available(cx) && self.overview == Overview::Active && self.resumed
    }
    pub(super) fn transition(&mut self, cx: &Context, park: bool) -> Result {
        self.overview = if park {
            self.last_visible = time::uptime();
            Overview::Pausing
        } else {
            Overview::Resuming
        };
        self.resumed = false;
        let tasks = cx.pkg.data()?.tasks()?;
        let send = if park {
            tasks.cover.lifecycle(cx.app, &self.template, self.top())
        } else {
            #[cfg(feature = "paired")]
            {
                self.resume_or_receive(cx)
            }
            #[cfg(not(feature = "paired"))]
            {
                tasks.resume.lifecycle(cx.app, &self.template, self.top())
            }
        };
        send.map_err(|_| FAILED)?;
        println!(
            "APK_OVERVIEW_{} depth={}",
            if park { "PARK" } else { "RESTORE" },
            self.visits.len()
        );
        Ok(())
    }
    pub fn grant(
        &mut self,
        api: Platform,
        cx: &Context,
        system: &mut System,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        if !cx.pkg.id.screen {
            return out.status(Security);
        }
        if code == 21 {
            // Deliver Android's normal enter-complete callback only after
            // scanout, once per Activity instance. A forwarding activity
            // can already be retiring by the time a frame is acknowledged.
            let token = p.object()?;
            p.finish()?;
            if cx.peer.pid == 0 || token != *self.top() {
                return out.status(Security);
            }
            if self.resumed
                && !self.draining
                && !self.exiting
                && self.overview == Overview::Active
                && !self.top_display_mut().enter_complete
            {
                cx.app
                    .oneway(APPLICATION_ENTER_COMPLETE, |tx| tx.put_binder(Some(&token)))?;
                self.top_display_mut().enter_complete = true;
                println!("APK_ENTER_COMPLETE depth={}", self.index());
            }
            return out.success();
        }
        if code == 20 {
            // Only an active foreground window may open a local web panel.
            let token = p.object()?;
            let link = p.read_string(bndr_sm::android_content::MAX_URI)?;
            p.finish()?;
            let allowed = cx.peer.pid != 0
                && token == *self.top()
                && !self.exiting
                && self.can_park(cx)
                && cx.pkg.data()?.catalog.webview.is_some()
                && link
                    .as_deref()
                    .is_some_and(bndr_sm::android_content::panel_url);
            out.success()?;
            return out.put_bool(allowed);
        }
        if code == 19 {
            // Query the current window at capture, or its direct predecessor
            // while the foreground is being dragged. Never expose a stale
            // token after CLEAR_TOP, a redirect, reordering or recreation.
            let token = p.object()?;
            let predecessor = p.boolean()?;
            p.finish()?;
            check(cx.peer.pid != 0 && self.home_ready)?;
            let depth = self.index().checked_sub(usize::from(predecessor));
            let allowed = depth.is_some_and(|i| {
                let prefs = if i == 0 {
                    &self.root_display
                } else {
                    &self.visits[i - 1].display
                };
                !prefs.hide_preview && *self.token(i) == token
            });
            out.success()?;
            return out.put_bool(allowed);
        }
        if code == 18 {
            // A local configuration relaunch keeps the current token but
            // replaces the Activity instance and its software window.
            let same = p.object().as_ref() == Ok(self.top());
            if !same || !p.end() || cx.peer.pid == 0 {
                return out.status(Security);
            }
            if !self.resumed || !self.available(cx) || self.overview != Overview::Active {
                return out.status(IllegalState);
            }
            self.resumed = false;
            self.recreating = true;
            println!("APK_RECREATE_BEGIN seq={} depth={}", cx.seq, self.index());
            return out.success();
        }
        if code == 17 {
            p.finish()?;
            if matches!(self.pending, Pending::PermissionQueued(_)) {
                if !self.resumed || !cx.started() || self.overview != Overview::Active {
                    return out.status(IllegalState);
                }
                self.queued_permission(cx)?;
            }
            return out.success();
        }
        if code == 16 {
            // Session-wide stop, separate from a normal Back/finish. Only
            // suppress future starts by the authenticated preview itself.
            if !p.end() || !self.resumed || !cx.started() || self.overview != Overview::Active {
                return out.status(IllegalState);
            }
            self.exiting = true;
            return out.success();
        }
        if code == 15 {
            if !p.end() {
                return out.status(Security);
            }
            if matches!(self.pending, Pending::Leaving) {
                self.pending = Pending::Idle;
                println!(
                    "APK_ACTIVITY_FINISH uid={} seq={} caller_pid={}",
                    cx.peer.uid, cx.seq, cx.peer.pid
                );
            }
            out.success()?;
            let retiring = matches!(self.pending, Pending::Retiring)
                || matches!(&self.pending, Pending::Clear{call,..} if !call.launch.reuse());
            return out.put_bool(retiring);
        }
        #[cfg(feature = "paired")]
        if (12..=13).contains(&code) && self.home_ready {
            return self.inbox(code, p, out);
        }
        if cx.pkg.data()?.preview()?.pause.is_none() {
            return out.status(Security);
        }
        match code {
            1 => {
                // Starting an Activity for result in onCreate schedules
                // a child before the first posted draw. The parent still
                // owns the display until its stop acknowledgement.
                let covering = self.available(cx)
                    && !cx.owner.returning_to_parent()
                    && self.visits.len() == 1
                    && self.serial == 1
                    && self.overview == Overview::Active
                    && self.visits.last().is_some_and(|visit| !visit.on_top);
                if !p.end() || !(self.resumed || covering) {
                    return out.status(Security);
                }
                if covering {
                    println!("APK_SURFACE_COVERING depth={}", self.visits.len());
                }
                let Some(surface) = api.find(PREVIEW_SERVICE) else {
                    return out.status(IllegalState);
                };
                out.success()?;
                out.put_binder(Some(&surface))
            }
            2 | 3 => system.notifications.update(code, p, out, time::uptime()),
            4..=8 => {
                if !p.end() {
                    return out.status(Security);
                }
                if code == 7 {
                    self.home_ready = true;
                    return out.success();
                }
                if matches!(code, 6 | 8) {
                    out.success()?;
                    return out.put_bool(if code == 6 {
                        self.overview == Overview::Parked
                    } else {
                        self.overview == Overview::Pausing
                    });
                }
                let park = code == 4;
                if !(if park {
                    self.can_park(cx)
                } else {
                    self.available(cx) && self.overview == Overview::Parked && !self.resumed
                }) {
                    return out.status(IllegalState);
                }
                if !park {
                    system.clipboard.resume()
                }
                self.transition(cx, park)?;
                out.success()
            }
            #[cfg(feature = "paired")]
            9..=11 => self.send(cx, code, p, out),
            14 => {
                use std::os::unix::fs::OpenOptionsExt;
                let (Ok(index @ 0..=7), true) = (p.int(), p.end()) else {
                    return out.status(IllegalArgument);
                };
                let path = format!("/system/etc/bndroid-pick-{index}.bin");
                let Ok(file) = std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW)
                    .open(path)
                else {
                    return out.status(IllegalArgument);
                };
                out.success()?;
                out.put_fd(&file)?;
                println!("APK_PICKER_FD slot={index} mode=r");
                Ok(())
            }
            _ => Err(UNKNOWN),
        }
    }
}

#[cfg(feature = "paired")]
impl Stack {
    pub(super) fn accepts(&self, pkg: &Package) -> i32 {
        if !self.visits.is_empty() || self.redirected() || !matches!(self.pending, Pending::Idle) {
            return 0;
        }
        let types = pkg.share().map_or(0, |share| share.allowed);
        if self.generation == i32::MAX {
            types & 1
        } else {
            types
        }
    }
    fn inbox(&self, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        if code == 12 {
            if !p.end() {
                return out.status(IllegalArgument);
            }
            out.success()?;
            out.put_int(self.generation)?;
            out.put_int(self.inbox_kind)?;
            return out.put_int(share::size());
        }
        if self.generation == 0 || p.int() != Ok(self.generation) || !p.end() {
            return out.status(Security);
        }
        let Ok(fd) = share::open() else {
            return out.status(IllegalState);
        };
        out.success()?;
        out.put_fd(&fd)
    }
    fn resume_or_receive(&mut self, cx: &Context) -> Result {
        let kind = share::kind()?;
        let pkg = cx.pkg.id.name.as_str();
        if kind != 0 {
            check(self.accepts(cx.pkg) & kind != 0)?;
            self.inbox_kind = kind;
            self.generation = self.generation.checked_add(1).ok_or(BAD_VALUE)?;
            cx.pkg
                .share()
                .ok_or(BAD_VALUE)?
                .file(cx.app, &self.template, kind, self.generation)?;
            println!(
                "APK_PAIR_INBOX target={pkg} kind={kind} generation={}",
                self.generation
            );
            return Ok(());
        }
        let bytes = share::receive()?;
        if bytes.is_empty() {
            return cx
                .pkg
                .data()?
                .tasks()?
                .resume
                .lifecycle(cx.app, &self.template, self.top());
        }
        check(self.accepts(cx.pkg) & 1 != 0)?;
        cx.pkg
            .share()
            .ok_or(BAD_VALUE)?
            .text(cx.app, &self.template, &bytes)?;
        println!("APK_PAIR_DELIVER target={pkg}");
        Ok(())
    }
    fn send(&mut self, cx: &Context, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        if !self.home_ready || !self.can_park(cx) {
            return out.status(Security);
        }
        let targets = share::targets();
        if code == 9 {
            if !p.end() {
                return out.status(IllegalArgument);
            }
            out.success()?;
            return out.put_int(targets);
        }
        let accepted = if code == 11 {
            let (Ok(kind @ 2..=63), Ok(fd)) = (p.int(), p.fd()) else {
                return out.status(IllegalArgument);
            };
            if kind & (kind - 1) != 0 {
                return out.status(IllegalArgument);
            }
            p.end() && targets & kind != 0 && share::send_file(&fd, kind)
        } else if targets & 1 != 0 {
            if !(1..=16384).contains(&p.remaining()) {
                return out.status(IllegalArgument);
            }
            p.flat(p.pos(), p.remaining())
                .is_ok_and(|bytes| share::send(&bytes))
        } else {
            false
        };
        if accepted && self.transition(cx, true).is_err() {
            share::cancel();
            return Err(FAILED);
        }
        out.success()?;
        out.put_bool(accepted)
    }
}
