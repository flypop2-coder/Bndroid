//! Cover, launch, finish, replacement and new-Intent transitions. Every
//! step first advances the authenticated lifecycle and then sends the
//! corresponding request to the real ActivityThread queue.
use super::*;
use TaskEvent::*;
fn log(cx: &Context, visit: u32, event: TaskEvent) {
    println!(
        "APK_TASK_STEP seq={} visit={visit} step={}",
        cx.seq, event as u8
    )
}
impl Stack {
    pub(super) fn reuse(&mut self, cx: &mut Context, call: Call, out: &mut Parcel) -> Result {
        if cx.event(self.top(), self.top(), NewIntent).is_err() {
            return out.status(IllegalState);
        }
        self.pending = Pending::Intent(call);
        self.resumed = false;
        println!(
            "APK_NEW_INTENT seq={} depth={} step=10",
            cx.seq,
            self.visits.len()
        );
        cx.pkg
            .data()?
            .tasks()?
            .cover
            .lifecycle(cx.app, &self.template, self.top())
            .map_err(|_| FAILED)?;
        out.success()?;
        out.put_int(3)
    }
    pub(super) fn deliver(
        &mut self,
        cx: &mut Context,
        event: TaskEvent,
        out: &mut Parcel,
    ) -> Result {
        let Pending::Intent(call) = &self.pending else {
            return Err(INVALID_OPERATION);
        };
        cx.event(self.top(), self.top(), event)?;
        println!(
            "APK_NEW_INTENT seq={} depth={} step={}",
            cx.seq,
            self.visits.len(),
            event as u8
        );
        if event == IntentResumed {
            self.pending = Pending::Idle;
            self.resumed = true;
            return Ok(());
        }
        cx.pkg
            .data()?
            .tasks()?
            .children()?
            .new_intent(cx.app, &self.template, self.top(), call)
            .map_err(|_| FAILED)?;
        out.success()
    }
    pub(super) fn begin_clear(
        &mut self,
        cx: &mut Context,
        call: Call,
        depth: usize,
        out: &mut Parcel,
    ) -> Result {
        let event = if call.launch.reuse() {
            ClearTop
        } else {
            RecreateTop
        };
        if depth > self.visits.len() || cx.event(self.top(), self.token(depth), event).is_err() {
            return out.status(IllegalState);
        }
        let reset = call.launch == Launch::Reset;
        if reset {
            println!(
                "APK_RESET_TASK seq={} depth={} target={}",
                cx.seq,
                self.visits.len(),
                call.target.name
            );
        }
        println!(
            "APK_CLEAR_TOP seq={} depth={} target={depth} reuse={}",
            cx.seq,
            self.visits.len(),
            u8::from(call.launch.reuse())
        );
        self.pending = Pending::Clear { call, depth };
        self.resumed = false;
        cx.pkg
            .data()?
            .tasks()?
            .children()?
            .pause
            .lifecycle(cx.app, &self.template, self.top())
            .map_err(|_| FAILED)?;
        out.success()?;
        out.put_int(if reset {
            0 // START_SUCCESS
        } else {
            2 // START_TASK_TO_FRONT
        })
    }
    pub(super) fn clear(&mut self, cx: &mut Context, event: TaskEvent, out: &mut Parcel) -> Result {
        let Pending::Clear { call, depth } = &self.pending else {
            return Err(INVALID_OPERATION);
        };
        if event == ClearDestroyed && !call.launch.reuse() && self.visits.len() == *depth {
            return self.recreate(cx);
        }
        cx.event(self.top(), self.token(*depth), event)?;
        println!(
            "APK_CLEAR_STEP seq={} depth={} step={}",
            cx.seq,
            self.visits.len(),
            event as u8
        );
        let steps = cx.pkg.data()?.tasks()?.children()?;
        match event {
            ClearPaused => {
                steps
                    .stop
                    .lifecycle(cx.app, &self.template, self.top())
                    .map_err(|_| FAILED)?;
                out.success()
            }
            ClearStopped => steps
                .destroy
                .lifecycle(cx.app, &self.template, self.top())
                .map_err(|_| FAILED),
            ClearDestroyed => {
                self.visits.pop().ok_or(FAILED)?;
                if self.visits.len() == *depth && call.launch.reuse() {
                    steps
                        .new_intent(cx.app, &self.template, self.top(), call)
                        .map_err(|_| FAILED)
                } else {
                    steps
                        .destroy
                        .lifecycle(cx.app, &self.template, self.top())
                        .map_err(|_| FAILED)
                }
            }
            ClearResumed => {
                self.pending = Pending::Idle;
                self.resumed = true;
                Ok(())
            }
            _ => Err(FAILED),
        }
    }
    fn recreate(&mut self, cx: &mut Context) -> Result {
        let fresh = self.class.token()?;
        cx.event(self.top(), &fresh, ClearRecreated)?;
        let Pending::Clear { call, depth } = std::mem::take(&mut self.pending) else {
            return Err(FAILED);
        };
        call.target
            .launch(cx.app, &self.template, &fresh, &call.intent)
            .map_err(|_| FAILED)?;
        if let Some(slot) = self.visits.last_mut() {
            slot.token = fresh;
            slot.display = Preferences::default();
            slot.call = call;
        } else {
            if call.launch == Launch::Reset {
                self.description = None;
                self.sizes = None;
            }
            self.root = Some((fresh, call.target.name.clone()));
            self.root_display = Preferences::default();
        }
        self.pending = Pending::Recreated;
        println!("APK_CLEAR_RECREATED seq={} depth={depth}", cx.seq);
        Ok(())
    }
    pub(super) fn advance(
        &mut self,
        cx: &mut Context,
        event: TaskEvent,
        out: &mut Parcel,
    ) -> Result {
        let sync = matches!(event, ParentPaused | Close | ChildPaused);
        if self.visit_event(cx, event).is_err() {
            return if sync {
                out.status(IllegalState)
            } else {
                Err(INVALID_OPERATION)
            };
        }
        let tasks = cx.pkg.data()?.tasks()?;
        let steps = tasks.children()?;
        let visit = self.visits.last().ok_or(FAILED)?;
        log(cx, visit.number, event);
        let seq = cx.seq;
        let template = &self.template;
        let sent = match event {
            ParentPaused => tasks.stop.lifecycle(cx.app, template, self.top()),
            ParentStopped => {
                let v = self.visits.last_mut().ok_or(FAILED)?;
                v.on_top = true;
                v.call
                    .target
                    .launch(cx.app, template, &v.token, &v.call.intent)
            }
            ChildResumed => {
                self.resumed = true;
                self.queued_permission(cx)
            }
            Close => {
                self.begin_finish();
                steps.pause.lifecycle(cx.app, &self.template, self.top())
            }
            ChildPaused => steps.stop.lifecycle(cx.app, template, self.top()),
            ChildStopped => steps.destroy.lifecycle(cx.app, template, self.top()),
            ChildDestroyed => {
                let parent = self.token(self.visits.len() - 1).clone();
                let v = self.visits.last_mut().ok_or(FAILED)?;
                v.on_top = false;
                if v.call.request >= 0 {
                    println!("APK_TASK_RESULT seq={seq} visit={}", v.number);
                    steps.deliver(
                        cx.app,
                        template,
                        &parent,
                        v.call.result.as_deref().ok_or(FAILED)?,
                    )
                } else {
                    tasks.resume.lifecycle(cx.app, template, &parent)
                }
            }
            ParentResumed => {
                self.visits.pop();
                self.resumed = true;
                if matches!(self.pending, Pending::Entry { .. }) {
                    self.after_start(cx)
                } else {
                    self.queued_permission(cx)
                }
            }
            _ => return Err(BAD_VALUE),
        };
        if let Err(status) = sent {
            eprintln!(
                "APK_TASK_SCHEDULE_FAILED step={} status={status}",
                event as u8
            );
            return Err(FAILED);
        }
        if sync {
            out.success()?
        }
        if event == Close {
            out.put_bool(true)?
        }
        Ok(())
    }
    pub(super) fn replace_entry(
        &mut self,
        cx: &mut Context,
        services: &services::Services,
        out: &mut Parcel,
    ) -> Result {
        if !matches!(&self.pending,Pending::Entry{call,..} if call.request<0) || !services.empty() {
            return out.status(IllegalState);
        }
        let token = self.class.token()?;
        if cx
            .owner
            .redirect(
                cx.peer,
                cx.seq,
                self.template.id(),
                token.id(),
                cx.redirect.id(),
            )
            .is_err()
        {
            return out.status(IllegalState);
        }
        let Pending::Entry { call, .. } = std::mem::take(&mut self.pending) else {
            return Err(FAILED);
        };
        self.pending = Pending::Redirect {
            call,
            token,
            destroying: false,
        };
        println!("APK_ENTRY_FINISH seq={}", cx.seq);
        out.success()?;
        out.put_bool(true)
    }
    pub(super) fn launch_replacement(&mut self, cx: &Context) -> Result {
        if !matches!(
            self.pending,
            Pending::Redirect {
                destroying: true,
                ..
            }
        ) {
            return Err(INVALID_OPERATION);
        }
        let Pending::Redirect { call, token, .. } = std::mem::take(&mut self.pending) else {
            return Err(FAILED);
        };
        println!("APK_ENTRY_DESTROYED seq={}", cx.seq);
        call.target
            .launch(cx.app, &self.template, &token, &call.intent)
            .map_err(|_| FAILED)?;
        crate::ping(cx.app, cx.redirect).map_err(|_| FAILED)?;
        self.root = Some((token, call.target.name.clone()));
        self.root_display = Preferences::default();
        println!(
            "APK_ENTRY_REPLACED seq={} component={}",
            cx.seq, call.target.name
        );
        Ok(())
    }
    pub(super) fn retire(
        &mut self,
        cx: &mut Context,
        p: &Parcel,
        present: i32,
        out: &mut Parcel,
    ) -> Result {
        let (Ok(mode), true, 0) = (p.int(), p.end(), present) else {
            return out.status(IllegalArgument);
        };
        let accept = mode == 0
            && matches!(self.pending, Pending::Idle)
            && self.overview == Overview::Active
            && self.visits.iter().rev().take(2).all(|v| v.call.request < 0)
            && self.visit_event(cx, ReplaceParent).is_ok();
        if accept {
            self.pending = Pending::Retiring;
            println!(
                "APK_TASK_REPLACE seq={} visit={} depth={}",
                cx.seq,
                self.visits.last().ok_or(FAILED)?.number,
                self.visits.len()
            )
        }
        out.success()?;
        out.put_bool(accept)
    }
    pub(super) fn replacement_step(
        &mut self,
        cx: &mut Context,
        event: TaskEvent,
        out: &mut Parcel,
    ) -> Result {
        self.visit_event(cx, event)?;
        log(cx, self.visits.last().ok_or(FAILED)?.number, event);
        if event == ReplacingDestroyed {
            let mut child = self.visits.pop().ok_or(FAILED)?;
            self.pending = Pending::Promoting(None);
            child
                .call
                .target
                .launch(cx.app, &self.template, &child.token, &child.call.intent)
                .map_err(|_| FAILED)?;
            if let Some(old) = self.visits.last_mut() {
                child.on_top = true;
                *old = child;
            } else {
                self.root = Some((child.token, child.call.target.name.clone()));
                self.root_display = Preferences::default();
            }
        } else {
            let tasks = cx.pkg.data()?.tasks()?;
            let step = if event == ReplacingPaused {
                &tasks.stop
            } else {
                &tasks.children()?.destroy
            };
            step.lifecycle(cx.app, &self.template, self.top())
                .map_err(|_| FAILED)?;
        }
        if event == ReplacingPaused {
            out.success()?
        }
        Ok(())
    }
    pub fn finish_step(&mut self, cx: &mut Context, event: FinishEvent) -> Result {
        use FinishEvent::*;
        if self.redirected() {
            let child = cx.pkg.data()?.tasks()?.children()?;
            let step = match event {
                Request => &child.pause,
                Paused => &child.stop,
                Stopped => &child.destroy,
                Destroyed => return Err(BAD_VALUE),
            };
            return step.lifecycle(cx.app, &self.template, self.root());
        }
        let preview = cx.pkg.data_mut()?.preview.as_mut().ok_or(FAILED)?;
        let frame = match event {
            Request => &mut preview.pause,
            Paused => &mut preview.stop,
            Stopped => &mut preview.destroy,
            Destroyed => return Err(BAD_VALUE),
        };
        package::schedule(frame, cx.app)
    }
    fn begin_finish(&mut self) {
        if matches!(self.pending, Pending::PermissionReturning(None)) {
            self.pending = Pending::PermissionFinishing;
        }
        self.resumed = false;
    }
    pub(super) fn finish(
        &mut self,
        cx: &mut Context,
        services: &mut services::Services,
        event: FinishEvent,
        out: &mut Parcel,
    ) -> Result {
        use FinishEvent::*;
        let sync = matches!(event, Request | Paused);
        if !cx.pkg.id.screen
            || self.draining
            || event == Request
                && !self.resumed
                && !matches!(self.pending, Pending::PermissionReturning(None))
            || cx
                .owner
                .finish_activity(cx.peer, cx.seq, self.root().id(), event)
                .is_err()
        {
            eprintln!("APK_FINISH_DENIED event={}", event as u8 + 1);
            return if sync {
                out.status(IllegalState)
            } else {
                Err(INVALID_OPERATION)
            };
        }
        let label = match event {
            Request => "FINISH",
            Paused => "PAUSED",
            Stopped => "STOPPED",
            Destroyed => "DESTROYED",
        };
        println!(
            "APK_ACTIVITY_{label} uid={} seq={} caller_pid={}",
            cx.peer.uid, cx.seq, cx.peer.pid
        );
        if event == Request {
            self.begin_finish();
            services
                .finish(&self.service_context(cx))
                .map_err(|_| FAILED)?;
            self.draining = !services.empty();
        }
        if event == Destroyed {
            properties::set(READY, c"finished").map_err(|_| FAILED)?
        } else if !self.draining {
            self.finish_step(cx, event).map_err(|_| FAILED)?
        }
        if sync {
            out.success()?
        }
        if event == Request {
            out.put_bool(true)?
        }
        Ok(())
    }
}
