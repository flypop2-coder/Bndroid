//! Process boundary. Check the SID, UID, synchronous PID and phase once
//! before passing a request to any service. One-way callbacks may have PID 0.
use super::*;
use services::Services;
const CONTROL_CONTEXT: &std::ffi::CStr = c"u:object_r:bndroid_application_service:s0";
impl Manager {
    fn allowed(&self, peer: Peer, oneway: bool) -> bool {
        let (phase, _, binding) = self.owner.snapshot();
        matches!(
            phase,
            Phase::BindingApplication
                | Phase::Bound
                | Phase::StartingActivity
                | Phase::Started
                | Phase::Pausing
                | Phase::Stopping
                | Phase::Destroying
        ) && binding.is_some_and(|b| {
            peer.uid == b.uid
                && peer.profile == b.profile
                && (peer.pid == b.pid || oneway && peer.pid == 0)
        })
    }
    fn control(&mut self, peer: Peer, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        if !self
            .api
            .allowed(CONTROL_CONTEXT, c"service_manager", c"find")
        {
            return out.status(Security);
        }
        use bndr_abi::android::installer::*;
        let state = self.snapshot();
        if let Some(pkg) = self.pkg.as_mut()
            && (matches!(code, PUBLISH | PUBLISH_PART)
                || code == ENDPOINTS && pkg.id.activity
                || code == GRANT && pkg.id.screen)
        {
            if peer.pid == 0 || peer.uid != 1003 || peer.profile != 4 {
                return out.status(Security);
            }
            if matches!(code, ENDPOINTS | GRANT) {
                if !p.end() || state[0] != 1 || pkg.installed.is_some() {
                    return out.status(IllegalState);
                }
                out.success()?;
                if code == GRANT {
                    return out.put_binder(Some(&self.ports.grant));
                }
                out.put_binder(Some(&self.stack.template))?;
                out.put_binder(Some(&self.ports.client))?;
                out.put_binder(Some(&self.ports.settings))?;
                return out.put_binder(Some(&self.ports.container));
            }
            return pkg.publish(
                peer.pid,
                state[2] as u32,
                state[0] == 1,
                code == PUBLISH_PART,
                p,
                out,
            );
        }
        if code != STATUS {
            return Err(UNKNOWN);
        }
        if p.int() != Ok(1) || !p.end() {
            return out.status(IllegalArgument);
        }
        out.success()?;
        for n in state {
            out.put_long(n as i64)?
        }
        Ok(())
    }
    fn metadata(
        &self,
        peer: Peer,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
        permission: bool,
    ) -> Result {
        let pkg = self.pkg.as_ref().ok_or(INVALID_OPERATION)?;
        let final_reader = self.owner.finishing_process(peer, self.sequence);
        if permission {
            let parser = peer.uid == 1003 && peer.profile == 4 && code == PERMISSION_SPLITS;
            let read = matches!(
                code,
                PERMISSION_CHECK_UID
                    | PERMISSION_CHECK
                    | PERMISSION_FLAGS
                    | PERMISSION_RATIONALE
                    | PERMISSION_REVOKED
            );
            if peer.pid == 0 || !(parser || self.allowed(peer, false) || read && final_reader) {
                return out.status(Security);
            }
            return pkg.permissions(code, p, out);
        }
        if !self.allowed(peer, code == PM_NOTIFY_USE) {
            if !final_reader
                || !matches!(
                    code,
                    PM_PACKAGE_INFO
                        | PM_APPLICATION_INFO
                        | PM_PACKAGE_UID
                        | PM_PACKAGE_GIDS
                        | PM_ACTIVITY_INFO
                        | PM_SERVICE_INFO
                        | PM_RECEIVER_INFO
                        | PM_PROVIDER_INFO
                        | PM_CHECK_PERMISSION
                        | PM_CHECK_UID_PERMISSION
                )
            {
                return out.status(Security);
            }
            println!("APK_FINAL_METADATA code={code}")
        }
        pkg.query(code, p, out, peer.uid as i32)
    }
    pub(super) fn dispatch(
        &mut self,
        route: Route,
        id: u64,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        let Ok((pid, uid, profile)) = self.api.caller() else {
            return out.status(Security);
        };
        let peer = Peer { pid, uid, profile };
        // With no WebView provider, the first private service uses
        // profile 5. Verify the worker SID, process ID and app UID first.
        if profile >= 5 && uid == 10000 {
            return self.worker_dispatch(route, peer, code, p, out);
        }
        if profile == bndr_sm::webview::PROFILE {
            let Some(pkg) = self.pkg.as_ref() else {
                return out.status(Security);
            };
            return self.renderer.dispatch(
                self.ports.thread,
                route,
                peer,
                system::Query { pkg, code, p, out },
            );
        }
        match route {
            Route::Callback => return self.callback(peer, id, code, p),
            Route::Control => return self.control(peer, code, p, out),
            Route::Package | Route::Permission => {
                return self.metadata(peer, code, p, out, matches!(route, Route::Permission));
            }
            Route::Activity if code == ACTIVITY_ATTACH => return self.attach(peer, p, out),
            Route::Activity if code == ACTIVITY_FINISH_ATTACH && self.pkg.is_some() => {
                return self.finish_bind(peer, p, out);
            }
            _ => (),
        }
        let oneway = match route {
            Route::Client => tasks::oneway(code),
            Route::UserService(service) => service.oneway(code),
            Route::Activity => matches!(
                code,
                ACTIVITY_FROZEN | ACTIVITY_OPTIMIZATION | ACTIVITY_SERVICE_DONE
            ),
            _ => false,
        };
        if !self.allowed(peer, oneway) {
            // Destruction can enqueue asynchronous cleanup on the process
            // main thread. The endpoint still validates the whole request.
            if self.owner.finishing_process(peer, self.sequence) {
                // ProcessLifecycleOwner can dispatch its delayed ON_STOP
                // after the last Activity was destroyed. Only allow the same
                // process to drop its own registered receiver handles.
                if matches!(route, Route::Activity) && code == ACTIVITY_UNREGISTER {
                    return self.activity(peer, code, p, out);
                }
                // Framework cleanup also unbinds previously refused calls.
                // Only touch a known connection. A stale handle reports false.
                if matches!(route, Route::Activity)
                    && code == ACTIVITY_UNBIND_SERVICE
                    && let Some(pkg) = self.pkg.as_ref()
                {
                    if self.renderer.owns_connection(p)? {
                        return self.renderer.unbind(p, out);
                    }
                    if self.workers.try_connection(pkg, code, p, out)? {
                        return Ok(());
                    }
                    let handle = p.object()?;
                    p.finish()?;
                    check(handle.remote())?;
                    out.success()?;
                    return out.put_bool(false);
                }
                if let Route::UserService(service) = route
                    && let Some(operation) = service.after_destroy(code)
                {
                    let pkg = self.pkg.as_ref().ok_or(INVALID_OPERATION)?;
                    println!("APK_FINAL_{operation} code={code}");
                    return self
                        .system
                        .query(service, system::Query { pkg, code, p, out });
                }
            }
            return if oneway {
                Err(PERMISSION_DENIED)
            } else {
                out.status(Security)
            };
        }
        if matches!(route, Route::Activity) {
            return self.activity(peer, code, p, out);
        }
        let pkg = self.pkg.as_mut().ok_or(INVALID_OPERATION)?;
        match route {
            Route::UserService(system::Service::Statistics) if code == STATS_OPEN_USAGE => {
                self.usage.open(&pkg.id.name, p, out)
            }
            Route::Usage => self.usage.query(id, code, p, out),
            Route::AudioTrack => self.system.track(id, code, p, out),
            Route::AudioEffect => self.system.effect(id, code, p, out),
            Route::UserService(service) => self
                .system
                .query(service, system::Query { pkg, code, p, out }),
            Route::Alarm | Route::Complete => self.events.alarms.query(
                &mut self.events.senders,
                &pkg.id.name,
                matches!(route, Route::Complete),
                code,
                p,
                out,
            ),
            Route::Sessions | Route::Session | Route::Controller | Route::MediaQueue => self
                .sessions
                .query(route, id, system::Query { pkg, code, p, out }),
            Route::Display => self.display.display(pkg, code, p, out),
            Route::Composer => display::compose_empty(code, p),
            Route::ComposerAidl => self.vsync.query(self.api, peer, code, p, out),
            Route::Allocator => allocator::query(code, p, out),
            Route::Input => self.display.input(pkg, code, p, out),
            Route::Ime => self.display.ime(code, p, out),
            Route::Settings => pkg.settings(code, p, out),
            Route::Window => self.display.window(
                pkg,
                self.app.as_ref().ok_or(INVALID_OPERATION)?,
                &self.stack.tokens(),
                code,
                p,
                out,
            ),
            _ => {
                let app = self.app.as_ref().ok_or(INVALID_OPERATION)?;
                let mut cx = tasks::Context {
                    app,
                    pkg,
                    owner: &mut self.owner,
                    seq: self.sequence,
                    peer,
                    redirect: &self.ports.redirect,
                };
                match route {
                    Route::Grant => self
                        .stack
                        .grant(self.api, &cx, &mut self.system, code, p, out),
                    Route::Client => self.stack.client(&mut cx, &mut self.services, code, p, out),
                    Route::Tasks if code == TASK_START => self.stack.start(&mut cx, p, out),
                    Route::Tasks => self.stack.query(&cx, &self.ports.app_task, code, p, out),
                    Route::AppTask => self.stack.app_task(&cx, &mut self.system, code, p, out),
                    _ => Err(UNKNOWN),
                }
            }
        }
    }
    pub(crate) fn process_report(app: &Handle, code: u32, p: &Parcel) -> Result {
        match code {
            ACTIVITY_OPTIMIZATION => {
                package::application(p, app)?;
                let filter = p.name()?;
                let reason = p.name()?;
                p.finish()?;
                check(
                    filter
                        .bytes()
                        .chain(reason.bytes())
                        .all(|b| b.is_ascii_alphanumeric() || b"_-+.".contains(&b)),
                )?;
                println!("APK_OPTIMIZATION filter={filter} reason={reason}");
                Ok(())
            }
            ACTIVITY_FROZEN => {
                let values = (p.int()?, p.int()?, p.int()?, p.int()?);
                p.finish()?;
                println!(
                    "APK_BINDER_REPORT values={},{},{},{}",
                    values.0, values.1, values.2, values.3
                );
                Ok(())
            }
            _ => Err(UNKNOWN),
        }
    }

    fn activity(&mut self, peer: Peer, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        let snapshot = self.snapshot();
        let pkg = self.pkg.as_mut().ok_or(UNKNOWN)?;
        let app = self.app.as_ref().ok_or(INVALID_OPERATION)?;
        match code {
            ACTIVITY_GET_SERVICES => self.running_services(p, out),
            ACTIVITY_MEMORY
            | ACTIVITY_MEMORY_INFO
            | ACTIVITY_PROCESS_MEMORY
            | ACTIVITY_CONFIGURATION
            | ACTIVITY_BACKGROUND_RESTRICTED
            | ACTIVITY_PROCESS_ERRORS
            | ACTIVITY_PROCESSES
            | ACTIVITY_HISTORY
            | ACTIVITY_START_HISTORY => system::process_state(
                system::Query { pkg, code, p, out },
                self.stack.resumed,
                self.uptime,
            ),
            ACTIVITY_RECEIVER | ACTIVITY_UNREGISTER | ACTIVITY_BROADCAST => {
                self.events.receivers.query(pkg, app, code, p, out)
            }
            ACTIVITY_SENDER | ACTIVITY_CANCEL_SENDER | ACTIVITY_SENDER_INFO | ACTIVITY_SEND => {
                let mut cx = tasks::Context {
                    pkg,
                    app,
                    owner: &mut self.owner,
                    peer,
                    seq: self.sequence,
                    redirect: &self.ports.redirect,
                };
                self.events.senders.query(
                    &self.events.receivers,
                    &mut self.stack,
                    &mut cx,
                    code,
                    p,
                    out,
                )
            }
            ACTIVITY_PUBLISH_PROVIDERS => pkg.publish_providers(app, snapshot, p, out),
            ACTIVITY_PROVIDER => pkg.provider(app, p, out),
            ACTIVITY_CURRENT_USER | ACTIVITY_MONKEY => {
                p.finish()?;
                out.success()?;
                out.put_int(0)
            }
            ACTIVITY_SERVICE_GROUP if self.renderer.owns_connection(p)? => {
                p.object()?;
                p.int()?;
                p.int()?;
                p.finish()?;
                // The isolated process is the only member of its group.
                out.success()
            }
            ACTIVITY_DEPENDENCY => {
                let package = p.name()?;
                p.finish()?;
                // No package can be upgraded in this read-only session.
                if package != pkg.id.name
                    && (package != bndr_abi::android::installer::webview::NAME
                        || pkg.data()?.catalog.webview.is_none())
                {
                    return out.status(Security);
                }
                out.success()
            }
            ACTIVITY_REPORT_WTF => {
                package::application(p, app)?;
                // The framework already logged the exception. Don't retain its
                // message, application data or stack trace in the manager.
                p.optional()?;
                package::bit(p)?;
                p.expect(1)?;
                for _ in 0..6 {
                    p.read_string(65536)?;
                }
                p.int()?;
                p.read_string(131072)?;
                p.optional()?;
                let pid = p.int()?;
                p.finish()?;
                if pid <= 0 || pid as u32 != peer.pid {
                    return out.status(Security);
                }
                eprintln!("APK_APPLICATION_WTF pid={pid}");
                out.success()?;
                out.put_bool(false)
            }
            ACTIVITY_OPTIMIZATION | ACTIVITY_FROZEN => Self::process_report(app, code, p),
            ACTIVITY_CHECK_PERMISSION | ACTIVITY_CHECK_DEVICE => pkg.check_permission(code, p, out),
            ACTIVITY_BIND_INSTANCE | ACTIVITY_BIND_SERVICE
                if pkg.data()?.catalog.webview.is_some()
                    && self.renderer.matches_bind(pkg, app, p)? =>
            {
                self.renderer.subscribe(pkg, app, code, p, out)
            }
            ACTIVITY_UNBIND_SERVICE if self.renderer.owns_connection(p)? => {
                self.renderer.unbind(p, out)
            }
            ACTIVITY_BIND_SERVICE | ACTIVITY_BIND_INSTANCE
                if !pkg.data()?.workers.empty()
                    && self.workers.try_bind(
                        &services::Context {
                            pkg,
                            app,
                            tokens: self.stack.tokens(),
                        },
                        code,
                        p,
                        out,
                    )? =>
            {
                Ok(())
            }
            ACTIVITY_UNBIND_SERVICE | ACTIVITY_SERVICE_GROUP
                if self.workers.try_connection(pkg, code, p, out)? =>
            {
                Ok(())
            }
            _ if pkg.id.screen && Services::handles(code) => {
                let cx = services::Context {
                    pkg,
                    app,
                    tokens: self.stack.tokens(),
                };
                self.services
                    .query(&cx, code, p, out, &mut self.system.notifications)?;
                if self.services.failed {
                    return Err(FAILED);
                }
                if code == ACTIVITY_SERVICE_DONE && self.stack.draining && self.services.empty() {
                    self.stack.draining = false;
                    let mut cx = tasks::Context {
                        pkg,
                        app,
                        owner: &mut self.owner,
                        peer,
                        seq: self.sequence,
                        redirect: &self.ports.redirect,
                    };
                    self.stack
                        .finish_step(&mut cx, FinishEvent::Request)
                        .map_err(|_| FAILED)?;
                }
                Ok(())
            }
            _ => {
                eprintln!("APK_ACTIVITY_MANAGER_UNSUPPORTED code={code}");
                Err(UNKNOWN)
            }
        }
    }
}
