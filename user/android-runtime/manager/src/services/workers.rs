//! Bound-only service processes in the same signed package. Process names
//! are selected from the package stage. The owner submits explicit intents,
//! the child acknowledges lifecycles, and the manager owns all tokens.
use super::*;
use crate::Phase;
use crate::{Manager, Peer, Route, events, kernel, system};
use bndr_abi::android::installer::workers as abi;

struct Worker {
    target: usize,
    pid: u32,
    started: i64,
    thread: Option<Handle>,
    watch: Option<DeathWatch>,
    bound: bool,
    waiting: Vec<Subscription>,
    services: Services,
    receivers: events::Receivers,
}

#[derive(Default)]
pub struct Workers {
    slots: [Option<Worker>; abi::SLOTS],
}

impl Worker {
    fn owns(&self, connection: &Handle) -> bool {
        self.waiting.iter().any(|r| r.connection == *connection)
            || self.services.slots.iter().flatten().any(|s| {
                s.clients
                    .iter()
                    .flatten()
                    .any(|c| c.connection == *connection)
            })
    }

    fn subscribe(&mut self, pkg: &Package, request: Subscription) -> Result {
        if !self.bound {
            if self
                .waiting
                .iter()
                .any(|r| r.target == request.target && r.connection == request.connection)
            {
                return Ok(());
            }
            check(self.waiting.len() < 8 && request.create)?;
            self.waiting.push(request);
            return Ok(());
        }
        let cx = Context {
            pkg,
            app: self.thread.as_ref().ok_or(DEAD)?,
            tokens: vec![],
        };
        self.services.connect(&cx, request)
    }

    fn release(&mut self, pkg: &Package, connection: &Handle) -> Result {
        if !self.bound {
            self.waiting.retain(|r| r.connection != *connection);
            return Ok(());
        }
        let cx = Context {
            pkg,
            app: self.thread.as_ref().ok_or(DEAD)?,
            tokens: vec![],
        };
        self.services.disconnect(&cx, connection)
    }

    fn attach(
        &mut self,
        class: Class,
        slot: usize,
        peer: Peer,
        request: system::Query<'_>,
    ) -> Result {
        let system::Query { pkg, p, out, .. } = request;
        let handle = p.object()?;
        let seq = abi::sequence(slot);
        if self.thread.is_some() || peer.pid == 0 || !handle.remote() || p.long()? != seq {
            return out.status(Security);
        }
        p.finish()?;
        handle.associate(class)?;
        let watch = DeathWatch::new(&handle)?;
        pkg.data()?.workers.attach(&handle, self.target)?;
        self.pid = peer.pid;
        self.started = time::uptime();
        self.thread = Some(handle);
        self.watch = Some(watch);
        println!(
            "APK_WORKER_ATTACHED pid={} uid={} profile={} seq={seq}",
            peer.pid, peer.uid, peer.profile
        );
        out.success()
    }

    fn finish_attach(&mut self, slot: usize, request: system::Query<'_>) -> Result {
        let system::Query { pkg, p, out, .. } = request;
        check(!self.bound && p.long()? == abi::sequence(slot) && p.long()? >= 0)?;
        p.finish()?;
        self.bound = true;
        println!(
            "APK_WORKER_BOUND pid={} queued={}",
            self.pid,
            self.waiting.len()
        );
        for pending in std::mem::take(&mut self.waiting) {
            self.subscribe(pkg, pending)?;
        }
        out.success()
    }
}

impl Workers {
    pub fn observe_death(&mut self) {
        for slot in &mut self.slots {
            if let Some(child) = slot
                && child.watch.as_ref().is_some_and(|w| w.count() != 0)
            {
                println!("APK_WORKER_DETACHED pid={}", child.pid);
                *slot = None;
            }
        }
    }

    fn submit(&mut self, pkg: &Package, request: Subscription) -> Result {
        let catalog = &pkg.data()?.workers;
        let process = catalog.process(request.target)?;
        for worker in self.slots.iter_mut().flatten() {
            if catalog.process(worker.target)? == process {
                return worker.subscribe(pkg, request);
            }
        }
        let index = self
            .slots
            .iter()
            .position(Option::is_none)
            .ok_or(NO_MEMORY)?;
        check(request.create)?;
        let child = Worker {
            target: request.target,
            pid: 0,
            started: 0,
            thread: None,
            watch: None,
            bound: false,
            waiting: vec![request],
            services: Services::new()?,
            receivers: events::Receivers::default(),
        };
        kernel::request_worker(index)?;
        println!("APK_WORKER_REQUEST slot={index} target={}", child.target);
        self.slots[index] = Some(child);
        Ok(())
    }

    pub fn try_bind(
        &mut self,
        cx: &Context,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result<bool> {
        let start = p.pos();
        let data = cx.pkg.data()?;
        let target = (|| {
            package::application(p, cx.app)?;
            check(p.binder()?.is_none_or(|h| cx.tokens.contains(&&h)))?;
            data.workers.service(cx.pkg, p)
        })();
        let Ok((target, intent)) = target else {
            p.seek(start)?;
            return Ok(false);
        };
        let status = Subscription::read(cx.pkg, p, code == ACTIVITY_BIND_INSTANCE, target, intent)
            .and_then(|request| self.submit(cx.pkg, request));
        if let Err(error) = status {
            eprintln!(
                "APK_WORKER_BIND_REJECTED target={target} offset={} status={error}",
                p.pos() - start
            );
        }
        reply(out, status.is_ok())?;
        Ok(true)
    }

    pub fn try_connection(
        &mut self,
        pkg: &Package,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result<bool> {
        let start = p.pos();
        let connection = p.object()?;
        if !self
            .slots
            .iter()
            .flatten()
            .any(|worker| worker.owns(&connection))
        {
            p.seek(start)?;
            return Ok(false);
        }
        if code == ACTIVITY_SERVICE_GROUP {
            p.int()?;
            p.int()?;
            p.finish()?;
            out.success()?;
        } else {
            p.finish()?;
            for worker in self
                .slots
                .iter_mut()
                .flatten()
                .filter(|w| w.owns(&connection))
            {
                worker.release(pkg, &connection)?;
            }
            reply(out, true)?;
        }
        Ok(true)
    }
}

impl Manager {
    /// Both getMyMemoryState and getRunningAppProcesses must agree on
    /// identity. Never include another app's process or the isolated renderer.
    pub(crate) fn process_list(&self, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        p.finish()?;
        let (phase, _, owner) = self.owner.snapshot();
        let owner = owner.ok_or(INVALID_OPERATION)?;
        let pkg = self.pkg.as_ref().ok_or(INVALID_OPERATION)?;
        let catalog = &pkg.data()?.workers;
        let mut rows = Vec::with_capacity(abi::SLOTS + 1);
        let mut add = |pid, name, started, activity, resumed, services: &Services| {
            let mut active = services
                .slots
                .iter()
                .flatten()
                .filter(|s| !s.stopping)
                .peekable();
            let service = active.peek().is_some();
            let foreground = active.any(|s| s.foreground.active());
            rows.push(system::Process {
                pid,
                name,
                started,
                activity,
                // The root receives top-process priority while its Application
                // and Activity are starting, before the first focus callback.
                top: resumed
                    || activity
                        && matches!(
                            phase,
                            Phase::BindingApplication | Phase::Bound | Phase::StartingActivity
                        ),
                focused: resumed,
                service,
                foreground,
            });
        };
        add(
            owner.pid,
            pkg.id.name.as_str(),
            self.uptime,
            pkg.id.screen,
            self.stack.resumed,
            &self.services,
        );
        for child in self.workers.slots.iter().flatten() {
            if child.pid == 0 || child.watch.as_ref().is_none_or(|w| w.count() != 0) {
                continue;
            }
            add(
                child.pid,
                catalog.process(child.target)?,
                child.started,
                false,
                false,
                &child.services,
            );
        }
        if code == ACTIVITY_MEMORY {
            let caller = calling_pid();
            rows.retain(|row| row.pid as i32 == caller);
            if rows.len() != 1 {
                return out.status(Security);
            }
        }
        out.success()?;
        if code == ACTIVITY_PROCESSES {
            out.put_int(rows.len() as i32)?;
        }
        for row in rows {
            row.write(out, &pkg.id.name, owner.uid)?;
        }
        Ok(())
    }

    /// Report only live instances belonging to this Binder session. Each
    /// private process keeps its own service tokens and client lifetimes.
    pub(crate) fn running_services(&self, p: &Parcel, out: &mut Parcel) -> Result {
        let limit = p.int()?.max(0) as usize;
        p.expect(0)?;
        p.finish()?;
        let pkg = self.pkg.as_ref().ok_or(INVALID_OPERATION)?;
        let owner = self.owner.snapshot().2.ok_or(INVALID_OPERATION)?;
        let installed = pkg.data()?;
        let mut rows = Vec::new();
        let mut collect = |pid, process: &str, services: &Services| {
            for s in services.slots.iter().flatten() {
                if !s.stopping && rows.len() < limit {
                    rows.push((
                        pid,
                        process.to_string(),
                        s.target,
                        s.foreground.active(),
                        s.active_since,
                        s.state.started(),
                        s.clients.iter().flatten().count(),
                        s.last_activity,
                    ));
                }
            }
        };
        collect(owner.pid, &pkg.id.name, &self.services);
        for worker in self.workers.slots.iter().flatten().filter(|s| s.bound) {
            collect(
                worker.pid,
                installed.workers.process(worker.target)?,
                &worker.services,
            );
        }
        out.success()?;
        out.put_int(rows.len() as i32)?;
        for (pid, name, target, foreground, since, started, clients, last) in rows {
            out.put_int(1)?;
            out.put_name(&pkg.id.name)?;
            out.put_name(&installed.catalog.services[target].name)?;
            out.put_int(pid as i32)?;
            out.put_int(owner.uid as i32)?;
            out.put_name(&name)?;
            out.put_bool(foreground)?;
            out.put_long(since)?;
            out.put_bool(started)?;
            out.put_int(clients as i32)?;
            out.put_int(0)?;
            out.put_long(last)?;
            out.put_long(0)?;
            out.put_int(i32::from(started) | (i32::from(foreground) << 1))?;
            out.put_string(None)?;
            out.put_int(0)?;
        }
        Ok(())
    }
    pub(crate) fn worker_dispatch(
        &mut self,
        route: Route,
        peer: Peer,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        let pkg = self.pkg.as_ref().ok_or(INVALID_OPERATION)?;
        let first = abi::first(pkg.data()?.catalog.webview.is_some());
        let slot = (peer.profile as usize)
            .checked_sub(first)
            .ok_or(PERMISSION_DENIED)?;
        let Some(child) = self.workers.slots.get_mut(slot).and_then(Option::as_mut) else {
            return out.status(Security);
        };
        let oneway = match route {
            Route::Activity => matches!(
                code,
                ACTIVITY_SERVICE_DONE | ACTIVITY_FROZEN | ACTIVITY_OPTIMIZATION
            ),
            Route::Package => code == PM_NOTIFY_USE,
            Route::UserService(service) => service.oneway(code),
            _ => false,
        };
        if self.dead
            || peer.uid != 10000
            || (peer.pid == 0 && !oneway)
            || (child.pid != 0 && peer.pid != 0 && child.pid != peer.pid)
        {
            return out.status(Security);
        }
        let q = system::Query { pkg, code, p, out };
        if matches!(route, Route::Activity) && code == ACTIVITY_ATTACH {
            return child.attach(self.ports.thread, slot, peer, q);
        }
        let Some(thread) = child.thread.as_ref() else {
            return out.status(Security);
        };
        if matches!(route, Route::Activity) && code == ACTIVITY_GET_SERVICES {
            return self.running_services(p, out);
        }
        match route {
            Route::Activity if code == ACTIVITY_FINISH_ATTACH => child.finish_attach(slot, q),
            Route::Activity => match code {
                ACTIVITY_OPTIMIZATION | ACTIVITY_FROZEN => Self::process_report(thread, code, p),
                ACTIVITY_CURRENT_USER | ACTIVITY_MONKEY => {
                    p.finish()?;
                    out.success()?;
                    out.put_int(0)
                }
                ACTIVITY_PROVIDER => pkg.provider(thread, p, out),
                ACTIVITY_CHECK_PERMISSION | ACTIVITY_CHECK_DEVICE => {
                    pkg.check_permission(code, p, out)
                }
                ACTIVITY_MEMORY | ACTIVITY_PROCESSES => self.process_list(code, p, out),
                ACTIVITY_MEMORY_INFO
                | ACTIVITY_PROCESS_MEMORY
                | ACTIVITY_CONFIGURATION
                | ACTIVITY_BACKGROUND_RESTRICTED
                | ACTIVITY_PROCESS_ERRORS => system::process_state(q),
                ACTIVITY_RECEIVER | ACTIVITY_UNREGISTER => {
                    child.receivers.query(pkg, thread, code, p, out)
                }
                ACTIVITY_SERVICE_DONE
                | ACTIVITY_PUBLISH_SERVICE
                | ACTIVITY_UNBIND_FINISHED
                | ACTIVITY_STOP_TOKEN
                    if child.bound =>
                {
                    let cx = Context {
                        pkg,
                        app: thread,
                        tokens: vec![],
                    };
                    child
                        .services
                        .query(&cx, code, p, out, &mut self.system.notifications)
                }
                _ => reject(peer, route, code, out),
            },
            Route::Package => pkg.query(code, p, out, peer.uid as i32),
            Route::Permission => pkg.permissions(code, p, out),
            Route::Settings => pkg.settings(code, p, out),
            Route::Display => self.display.display(pkg, code, p, out),
            // An app can pass a Surface to its own content process. Import
            // and allocate bounded buffers without granting scanout or input.
            Route::Allocator => crate::allocator::query(code, p, out),
            Route::UserService(service) => self.system.query(service, q),
            _ => reject(peer, route, code, out),
        }
    }
}

fn reject(peer: Peer, route: Route, code: u32, out: &mut Parcel) -> Result {
    eprintln!(
        "APK_WORKER_DENIED profile={} route={route:?} code={code}",
        peer.profile
    );
    out.status(Security)
}
