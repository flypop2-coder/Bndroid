//! Original ActivityThread attach, Looper acknowledgement and application
//! launch. The supervisor owns identity and sequence, never the incoming IPC.
use super::*;
fn denied(error: Error) -> Exception {
    if error == Error::PermissionDenied {
        Security
    } else {
        IllegalState
    }
}
impl Manager {
    pub(super) fn attach(&mut self, peer: Peer, p: &Parcel, out: &mut Parcel) -> Result {
        if self.pkg.as_ref().is_some_and(|pkg| !pkg.bind_ready()) {
            return out.status(
                if peer.uid as u64 != self.snapshot()[2]
                    || peer.profile as u64 != self.snapshot()[3]
                {
                    Security
                } else {
                    IllegalState
                },
            );
        }
        let (Ok(app), Ok(seq @ 1..), true) = (p.object(), p.long(), p.end()) else {
            return out.status(IllegalArgument);
        };
        if let Err(e) = self
            .owner
            .attach(peer, seq as u64, app.id(), self.ports.callback.id())
        {
            return out.status(denied(e));
        }
        if self.pkg.is_some() {
            self.elapsed = time::elapsed();
            self.uptime = time::uptime();
            if self.elapsed < 0 || self.uptime < 0 {
                return Err(FAILED);
            }
        }
        app.associate(self.ports.thread).map_err(|_| FAILED)?;
        self.watch = Some(DeathWatch::new(&app).map_err(|_| FAILED)?);
        ping(&app, &self.ports.callback).map_err(|_| FAILED)?;
        self.app = Some(app);
        println!(
            "ACTIVITY_THREAD_ATTACHED pid={} uid={} profile={} seq={seq}",
            peer.pid, peer.uid, peer.profile
        );
        out.success()
    }
    pub(super) fn finish_bind(&mut self, peer: Peer, p: &Parcel, out: &mut Parcel) -> Result {
        let state = self.snapshot();
        if peer.pid == 0 || peer.uid as u64 != state[2] || peer.profile as u64 != state[3] {
            return out.status(Security);
        }
        let (Ok(sequence @ 1..), Ok(on_create_ns), true) = (p.long(), p.long(), p.end()) else {
            return out.status(IllegalArgument);
        };
        let pkg = self.pkg.as_mut().ok_or(INVALID_OPERATION)?;
        let data = pkg.data()?;
        if !data.providers.is_empty() && !data.published.get() {
            return out.status(IllegalState);
        }
        if let Err(e) = self.owner.finish_bind(peer, sequence as u64, on_create_ns) {
            return out.status(denied(e));
        }
        println!(
            "APK_BOUND pid={} uid={} seq={sequence} package={} on_create_ns={on_create_ns}",
            peer.pid, peer.uid, pkg.id.name
        );
        if pkg.id.activity {
            let app = self.app.as_ref().ok_or(FAILED)?;
            self.owner
                .launch(
                    self.sequence,
                    app.id(),
                    self.stack.template.id(),
                    self.ports.started.id(),
                )
                .map_err(|_| FAILED)?;
            pkg.data_mut()?.launch(app).map_err(|_| FAILED)?;
            ping(app, &self.ports.started).map_err(|_| FAILED)?;
            println!(
                "APK_ACTIVITY_SENT pid={} uid={} seq={sequence} launcher={}",
                peer.pid, peer.uid, pkg.id.launcher
            )
        } else {
            properties::set(READY, c"true").map_err(|_| FAILED)?
        }
        out.success()
    }
    pub(super) fn callback(&mut self, peer: Peer, id: u64, code: u32, p: &Parcel) -> Result {
        if code != CALLBACK_RESULT {
            return Err(UNKNOWN);
        }
        p.expect(0)?;
        p.finish()?;
        let app = self.app.as_ref().ok_or(PERMISSION_DENIED)?;
        let seq = self.sequence;
        let state = self.snapshot();
        if id == self.ports.started.id() && self.stack.early_exit() {
            if peer.uid as u64 != state[2] || peer.profile as u64 != state[3] || peer.pid != 0 {
                return Err(PERMISSION_DENIED);
            }
            let cx = tasks::Context {
                app,
                pkg: self.pkg.as_mut().ok_or(FAILED)?,
                owner: &mut self.owner,
                seq,
                peer,
                redirect: &self.ports.redirect,
            };
            return self.stack.destroy_entry(&cx).map_err(|_| FAILED);
        }
        let started = if self.stack.redirected() {
            &self.ports.redirect
        } else {
            &self.ports.started
        };
        if id == started.id() {
            let pkg = self.pkg.as_mut().ok_or(PERMISSION_DENIED)?;
            if !self.display.seen || pkg.id.screen && !self.stack.resumed {
                return Err(PERMISSION_DENIED);
            }
            self.owner
                .started(peer, seq, self.stack.root().id(), id)
                .map_err(|_| PERMISSION_DENIED)?;
            println!(
                "APK_ACTIVITY_STARTED pid={} uid={} seq={seq} launcher={} display=0 callback_pid={}",
                state[1], peer.uid, pkg.id.launcher, peer.pid
            );
            let mut cx = tasks::Context {
                app,
                pkg,
                owner: &mut self.owner,
                seq,
                peer,
                redirect: &self.ports.redirect,
            };
            self.stack.after_start(&mut cx).map_err(|_| FAILED)?;
            return properties::set(READY, c"true").map_err(|_| FAILED);
        }
        self.owner
            .acknowledge(peer, seq, id)
            .map_err(|_| PERMISSION_DENIED)?;
        println!(
            "ACTIVITY_THREAD_LOOPER_OK pid={} uid={} profile={} seq={seq} callback_pid={} original_handler=1",
            state[1], peer.uid, peer.profile, peer.pid
        );
        if let Some(pkg) = &mut self.pkg {
            self.owner.begin_bind(seq, app.id()).map_err(|_| FAILED)?;
            kernel::enable_loopback(state[1] as u32, pkg.data()?.catalog.grants.loopback)
                .map_err(|_| FAILED)?;
            pkg.data_mut()?
                .bind(app, self.elapsed, self.uptime)
                .map_err(|_| FAILED)?;
            println!(
                "APK_BIND_SENT pid={} uid={} seq={seq} package={}",
                state[1], peer.uid, pkg.id.name
            )
        } else {
            properties::set(READY, c"true").map_err(|_| FAILED)?
        }
        Ok(())
    }
}
