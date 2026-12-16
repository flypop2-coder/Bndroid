//! IActivityClientController callbacks. The dispatcher authenticates the
//! process. Here each acknowledgement must carry the current visible token.
use super::*;
use TaskEvent::*;
pub fn oneway(code: u32) -> bool {
    matches!(
        code,
        CLIENT_SIZES
            | CLIENT_RESUMED
            | CLIENT_IDLE
            | CLIENT_BACK
            | CLIENT_STOPPED
            | CLIENT_DESTROYED
            | CLIENT_DRAWN
            | CLIENT_SHOW_LOCKED
            | CLIENT_RECENTS_SCREENSHOT
    )
}
fn acknowledge(out: &mut Parcel) -> Result {
    if calling_pid() == 0 {
        Ok(())
    } else {
        out.success()
    }
}
impl Stack {
    fn back(&self, cx: &Context, p: &Parcel) -> Result {
        if !cx.pkg.id.screen || !self.resumed || !cx.started() {
            return Err(INVALID_OPERATION);
        }
        let callback = p.object()?;
        p.finish()?;
        check(callback.remote())?;
        callback.associate(self.finish_class)?;
        if let Some(visit) = self.visits.last() {
            println!("APK_TASK_BACK seq={} visit={}", cx.seq, visit.number)
        } else {
            println!("APK_ACTIVITY_BACK seq={}", cx.seq)
        }
        callback.oneway(REQUEST_FINISH, |_| Ok(()))
    }
    // Android can finish the parent inside onActivityResult, before
    // ResumeActivityItem sends its final acknowledgement. Preserve the
    // authenticated synchronous caller until that exact token returns.
    fn finish_on_return(
        &mut self,
        cx: &mut Context,
        p: &Parcel,
        result: i32,
        present: i32,
        out: &mut Parcel,
    ) -> Result {
        if !matches!(self.pending, Pending::Idle)
            || self.overview != Overview::Active
            || cx.peer.pid == 0
            || self.draining
            || self
                .visits
                .last()
                .is_none_or(|v| v.on_top || v.call.result_slot() < 0)
        {
            return out.status(IllegalState);
        }
        if let Some(i) = self.visits.len().checked_sub(2) {
            let call = &mut self.visits[i].call;
            let Ok(reply) = call.finish(cx.pkg.data()?.tasks()?.children()?, p, result, present)
            else {
                return out.status(Unsupported);
            };
            if reply.is_some() {
                call.result = reply;
            }
        } else {
            // The host does not receive an arbitrary result Intent. Validate
            // the flat scalar shape and explicitly discard it at the root.
            if present == 1 {
                p.seek(p.pos() - 4)?;
                if cx
                    .pkg
                    .data()?
                    .tasks()?
                    .children()?
                    .reply
                    .result_intent(p)
                    .is_err()
                {
                    return out.status(Unsupported);
                }
            } else if present != 0 {
                return out.status(IllegalArgument);
            }
            if p.int() != Ok(0) || !p.end() {
                return out.status(IllegalArgument);
            }
        }
        self.pending = Pending::FinishOnReturn(cx.peer);
        out.success()?;
        out.put_bool(true)
    }

    fn finish_request(
        &mut self,
        cx: &mut Context,
        services: &mut services::Services,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        let result = p.int()?;
        let present = p.int()?;
        if cx.owner.returning_to_parent() && !self.resumed {
            return self.finish_on_return(cx, p, result, present, out);
        }
        if let Pending::Forwarding { peer, .. } = &self.pending {
            if *peer != cx.peer || self.resumed || cx.peer.pid == 0 {
                return out.status(IllegalState);
            }
            let (event, reply) = if let Some(v) = self.visits.last() {
                check(v.on_top && cx.owner.launching_child())?;
                let reply =
                    v.call
                        .finish(cx.pkg.data()?.tasks()?.children()?, p, result, present)?;
                (ForwardChild, reply)
            } else {
                if present != 0 || p.int() != Ok(0) || !p.end() || !services.empty() {
                    return out.status(IllegalState);
                }
                (ForwardRoot, None)
            };
            let next = self.class.token()?;
            cx.event(self.top(), &next, event)?;
            if let Some(reply) = reply {
                self.visits.last_mut().ok_or(FAILED)?.call.result = Some(reply);
            }
            let Pending::Forwarding { call, .. } = std::mem::take(&mut self.pending) else {
                return Err(FAILED);
            };
            self.cover(call, next);
            self.pending = Pending::Skipping { destroying: false };
            out.success()?;
            return out.put_bool(true);
        }
        if let Some(visit) = self.visits.last_mut() {
            if !visit.on_top && !self.resumed {
                return self.retire(cx, p, result, present, out);
            }
            if !visit.on_top
                || (!self.resumed && !matches!(self.pending, Pending::PermissionReturning(None)))
            {
                return out.status(IllegalState);
            }
            let Ok(reply) =
                visit
                    .call
                    .finish(cx.pkg.data()?.tasks()?.children()?, p, result, present)
            else {
                return out.status(Unsupported);
            };
            if reply.is_some() {
                visit.call.result = reply;
            }
            return self.advance(cx, Close, out);
        }
        if present != 0 {
            return out.status(Unsupported);
        }
        let mode = p.int()?;
        if !p.end() || !(0..=2).contains(&mode) {
            return out.status(IllegalArgument);
        }
        if !self.resumed && matches!(self.pending, Pending::Entry { .. }) && mode == 0 {
            return self.replace_entry(cx, services, out);
        }
        self.finish(cx, services, FinishEvent::Request, out)
    }
    fn paused(
        &mut self,
        cx: &mut Context,
        services: &mut services::Services,
        out: &mut Parcel,
    ) -> Result {
        match self.pending {
            Pending::PermissionPausing(ref request) => {
                return self.resume_permission(cx, request.clone(), out);
            }
            Pending::Retiring => return self.replacement_step(cx, ReplacingPaused, out),
            Pending::Clear { .. } => return self.clear(cx, ClearPaused, out),
            Pending::Reorder { .. } => return self.reorder_paused(cx, out),
            Pending::Intent(_) => return self.deliver(cx, IntentPaused, out),
            _ => (),
        }
        if self.overview == Overview::Pausing {
            self.overview = Overview::Stopping;
            println!("APK_OVERVIEW_PAUSED depth={}", self.visits.len());
            cx.pkg
                .data()?
                .tasks()?
                .stop
                .lifecycle(cx.app, &self.template, self.top())
                .map_err(|_| FAILED)?;
            return out.success();
        }
        if let Some(v) = self.visits.last() {
            return self.advance(cx, if v.on_top { ChildPaused } else { ParentPaused }, out);
        }
        self.finish(cx, services, FinishEvent::Paused, out)
    }
    fn stopped(
        &mut self,
        cx: &mut Context,
        services: &mut services::Services,
        out: &mut Parcel,
    ) -> Result {
        match self.pending {
            Pending::Retiring => return self.replacement_step(cx, ReplacingStopped, out),
            Pending::Clear { .. } => return self.clear(cx, ClearStopped, out),
            Pending::Reorder { .. } => return self.reorder_stopped(cx),
            _ => (),
        }
        if self.overview == Overview::Stopping {
            self.overview = Overview::Parked;
            #[cfg(feature = "paired")]
            crate::kernel::share::register(self.accepts(cx.pkg)).map_err(|_| FAILED)?;
            println!("APK_OVERVIEW_STOPPED depth={}", self.visits.len());
            return Ok(());
        }
        if let Some(v) = self.visits.last() {
            return self.advance(
                cx,
                if v.on_top {
                    ChildStopped
                } else {
                    ParentStopped
                },
                out,
            );
        }
        self.finish(cx, services, FinishEvent::Stopped, out)
    }
    fn destroyed(
        &mut self,
        cx: &mut Context,
        services: &mut services::Services,
        out: &mut Parcel,
    ) -> Result {
        match self.pending {
            Pending::Retiring | Pending::Skipping { destroying: true } => {
                services.resume_after_drain()?;
                self.replacement_step(cx, ReplacingDestroyed, out)
            }
            Pending::Clear { .. } => self.clear(cx, ClearDestroyed, out),
            Pending::Redirect { .. } => self.launch_replacement(cx),
            _ if !self.visits.is_empty() => self.advance(cx, ChildDestroyed, out),
            _ => self.finish(cx, services, FinishEvent::Destroyed, out),
        }
    }
    fn resumed(
        &mut self,
        cx: &mut Context,
        services: &mut services::Services,
        out: &mut Parcel,
    ) -> Result {
        check(cx.pkg.id.screen && cx.pkg.data()?.preview()?.pause.is_some() && !self.resumed)?;
        if self.recreating {
            check(cx.started() && self.overview == Overview::Active && cx.peer.pid == 0)?;
            self.recreating = false;
            self.top_display_mut().enter_complete = false;
            self.resumed = true;
            println!("APK_RECREATE_RESUMED seq={} depth={}", cx.seq, self.index());
            self.after_start(cx)?;
            return acknowledge(out);
        }
        match self.pending {
            Pending::FinishOnReturn(peer) => {
                check(cx.owner.returning_to_parent())?;
                self.pending = Pending::Idle;
                self.advance(cx, ParentResumed, out)?;
                // The resume callback is one-way. Consume the original
                // caller's validated request, without replying twice.
                let mut sink = Frame::new()?;
                let saved = std::mem::replace(&mut cx.peer, peer);
                let accepted = if self.visits.is_empty() {
                    self.finish(cx, services, FinishEvent::Request, &mut sink)
                } else {
                    self.advance(cx, Close, &mut sink)
                };
                cx.peer = saved;
                accepted?;
                check(!self.resumed)?;
                println!("APK_TASK_FINISH_ON_RETURN depth={}", self.visits.len());
                return acknowledge(out);
            }
            Pending::PermissionFinishing => {
                // ResumeActivityItem still acknowledges its transaction when
                // onRequestPermissionsResult called finish(). It did not put
                // this activity back on screen.
                self.pending = Pending::Idle;
                println!("APK_PERMISSION_FINISH depth={}", self.visits.len());
            }
            Pending::PermissionReturning(ref mut next) => {
                check(cx.started())?;
                let next = next.take();
                self.pending = Pending::Idle;
                self.resumed = true;
                println!("APK_PERMISSION_RESUMED depth={}", self.visits.len());
                if let Some(request) = next {
                    self.pause_permission(cx, request)?;
                }
            }
            Pending::Moved => self.reorder_resumed(cx)?,
            Pending::Recreated => {
                cx.event(self.top(), self.top(), ClearResumed)?;
                self.pending = Pending::Idle;
                self.resumed = true;
                println!(
                    "APK_CLEAR_RESUMED seq={} depth={}",
                    cx.seq,
                    self.visits.len()
                );
            }
            Pending::Skipping { destroying: false } => {
                self.visit_event(cx, SkippedResume)?;
                self.pending = Pending::Skipping { destroying: true };
                cx.pkg.data()?.tasks()?.children()?.destroy.lifecycle(
                    cx.app,
                    &self.template,
                    self.top(),
                )?;
                println!("APK_TASK_SKIPPED_RESUME seq={}", cx.seq);
            }
            Pending::Forwarding { .. } => {
                if cx.owner.launching_child() {
                    self.visit_event(cx, ChildResumed)?;
                } else {
                    cx.event(self.top(), self.top(), ReplacementResumed)?;
                }
                let Pending::Forwarding { call, peer } = std::mem::take(&mut self.pending) else {
                    return Err(FAILED);
                };
                self.resumed = true;
                if call.launch == Launch::Reset {
                    self.schedule_clear(cx, call, 0, peer)?;
                } else {
                    self.push(cx, call, peer)?;
                }
            }
            Pending::Promoting(ref mut request) => {
                let request = request.take();
                cx.event(self.top(), self.top(), ReplacementResumed)?;
                self.pending = Pending::Idle;
                self.resumed = true;
                if let Some(request) = request {
                    self.pause_permission(cx, request)?;
                }
                println!(
                    "APK_TASK_REPLACED seq={} depth={}",
                    cx.seq,
                    self.visits.len()
                );
            }
            Pending::Intent(_) => return self.deliver(cx, IntentResumed, out),
            Pending::Clear { .. } => return self.clear(cx, ClearResumed, out),
            Pending::Redirect { .. } => println!("APK_ENTRY_SKIPPED_RESUME seq={}", cx.seq),
            _ if self.overview == Overview::Resuming => {
                self.overview = Overview::Active;
                self.resumed = true;
                println!("APK_OVERVIEW_RESUMED depth={}", self.visits.len())
            }
            _ => {
                if let Some(v) = self.visits.last() {
                    return self.advance(
                        cx,
                        if v.on_top {
                            ChildResumed
                        } else {
                            ParentResumed
                        },
                        out,
                    );
                }
                self.resumed = true;
                println!(
                    "APK_ACTIVITY_RESUMED launcher={} seq={}",
                    cx.pkg.id.launcher, cx.seq
                )
            }
        }
        acknowledge(out)
    }
    pub fn client(
        &mut self,
        cx: &mut Context,
        services: &mut services::Services,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        let token = p.object();
        // Android sends this as a one-way request. It can arrive just
        // after the matching window stopped. Only update that token.
        if code == CLIENT_RECENTS_SCREENSHOT {
            let token = token?;
            let enabled = bit(p)?;
            p.finish()?;
            let prefs = if token == *self.root() {
                &mut self.root_display
            } else if let Some(visit) = self.visits.iter_mut().find(|v| v.token == token) {
                &mut visit.display
            } else {
                return Ok(());
            };
            prefs.hide_preview = !enabled;
            println!("APK_RECENTS_SCREENSHOT enabled={}", u8::from(enabled));
            return Ok(());
        }
        if token.as_ref() != Ok(self.top()) {
            // ActivityThread reports idle for all activities drained in
            // this looper iteration. A just-covered parent's late report
            // is informational only. Never apply it to the new top.
            if code == CLIENT_IDLE
                && cx.peer.pid == 0
                && p.remaining() >= 8
                && (0..self.index()).any(|i| token.as_ref() == Ok(self.token(i)))
            {
                return Ok(());
            }
            eprintln!("APK_CLIENT_DENIED code={code} reason=token");
            return out.status(Security);
        }
        let mut root = false;
        match code {
            CLIENT_BACK => return self.back(cx, p),
            CLIENT_MOVE_BACK => {
                let (Ok(non_root), true) = (bit(p), p.end()) else {
                    return out.status(IllegalArgument);
                };
                let accepted =
                    self.home_ready && self.can_park(cx) && (self.visits.is_empty() || non_root);
                if accepted {
                    println!(
                        "APK_MOVE_TO_BACK depth={} non_root={}",
                        self.visits.len(),
                        u8::from(non_root)
                    );
                    self.transition(cx, true)?;
                }
                out.success()?;
                return out.put_bool(accepted);
            }
            CLIENT_FINISH => return self.finish_request(cx, services, p, out),
            CLIENT_PAUSED => {
                p.finish()?;
                return self.paused(cx, services, out);
            }
            CLIENT_STOPPED => {
                // The stopped Activity remains in its own process. Never
                // deserialize or replay an app's state in the manager.
                let n = p.remaining();
                check((16..=65536).contains(&n) && n % 4 == 0)?;
                return self.stopped(cx, services, out);
            }
            CLIENT_DESTROYED => {
                p.finish()?;
                return self.destroyed(cx, services, out);
            }
            CLIENT_RESUMED => {
                p.boolean()?;
                p.finish()?;
                return self.resumed(cx, services, out);
            }
            CLIENT_PENDING_TRANSITION => {
                if p.name()? != cx.pkg.id.name {
                    return out.status(Security);
                }
                // These are app-local resource references for a pending
                // transition. This display composites the task itself.
                let (_enter, _exit, _background) = (p.int()?, p.int()?, p.int()?);
                p.finish()?;
                return out.success();
            }
            CLIENT_ORIENTATION | CLIENT_SET_ORIENTATION => {
                let i = self.index();
                let prefs = if i == 0 {
                    &mut self.root_display
                } else {
                    &mut self.visits[i - 1].display
                };
                // The physical software display is portrait-only. Keep the
                // requested orientation per Activity, distinct from rotation.
                if code == CLIENT_SET_ORIENTATION {
                    let orientation = p.int()?;
                    if !(-2..=14).contains(&orientation) || !p.end() {
                        return out.status(IllegalArgument);
                    }
                    prefs.orientation = Some(orientation);
                    return out.success();
                }
                p.finish()?;
                out.success()?;
                return out.put_int(prefs.orientation.unwrap_or(-1));
            }
            CLIENT_SHOW_LOCKED | CLIENT_TURN_ON => {
                let value = bit(p)?;
                p.finish()?;
                check(cx.pkg.id.screen)?;
                let i = self.index();
                let prefs = if i == 0 {
                    &mut self.root_display
                } else {
                    &mut self.visits[i - 1].display
                };
                if code == CLIENT_SHOW_LOCKED {
                    prefs.show_locked = value
                } else {
                    prefs.turn_on = value
                }
                println!(
                    "APK_DISPLAY_PREFERENCES depth={i} show_locked={} turn_on={}",
                    u8::from(prefs.show_locked),
                    u8::from(prefs.turn_on)
                );
                return if code == CLIENT_SHOW_LOCKED {
                    Ok(())
                } else {
                    out.success()
                };
            }
            CLIENT_DRAWN => {
                let restored = p.boolean()?;
                p.finish()?;
                check(cx.pkg.id.screen)?;
                println!(
                    "APK_ACTIVITY_DRAWN seq={} restored={}",
                    cx.seq,
                    u8::from(restored)
                );
                return acknowledge(out);
            }
            CLIENT_IDLE => {
                check(self.resumed && p.remaining() >= 8)?;
                println!("APK_ACTIVITY_IDLE seq={}", cx.seq);
                return acknowledge(out);
            }
            CLIENT_SIZES | CLIENT_DESCRIPTION => {
                check((4..=65536).contains(&p.remaining()))?;
                let frame = p.slice(p.pos(), p.remaining())?;
                if code == CLIENT_SIZES {
                    self.sizes = Some(frame)
                } else {
                    self.description = Some(frame)
                }
                println!(
                    "APK_ACTIVITY_RECORD type={}",
                    if code == CLIENT_SIZES {
                        "sizes"
                    } else {
                        "description"
                    }
                );
                return acknowledge(out);
            }
            CLIENT_TASK => root = p.boolean()?,
            CLIENT_DISPLAY
            | CLIENT_TOP
            | CLIENT_UID
            | CLIENT_SOURCE
            | CLIENT_CALLER_PACKAGE
            | CLIENT_CALLER_ACTIVITY => (),
            _ => {
                eprintln!("APK_CLIENT_UNSUPPORTED code={code}");
                return Err(UNKNOWN);
            }
        }
        p.finish()?;
        out.success()?;
        let depth = self.index();
        let parent = depth > 0 && self.visits[depth - 1].call.request >= 0;
        let pkg = cx.pkg.id.name.as_str();
        match code {
            CLIENT_CALLER_PACKAGE => out.put_string(parent.then_some(pkg)),
            CLIENT_CALLER_ACTIVITY => {
                out.put_int(parent.into())?;
                if parent {
                    out.put_name(pkg)?;
                    out.put_name(self.name(cx.pkg, depth - 1))?
                }
                Ok(())
            }
            CLIENT_SOURCE => out.put_string((depth > 0).then_some(pkg)),
            CLIENT_TOP => out.put_bool(true),
            CLIENT_TASK => out.put_int(if root && depth > 0 { -1 } else { 1 }),
            CLIENT_UID => out.put_int(if depth > 0 {
                calling_uid() as i32
            } else {
                1001
            }),
            _ => out.put_int(0),
        }
    }
}
