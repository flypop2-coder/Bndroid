//! The privileged process owns one launch permit and a single Binder poll
//! loop. Individual Android interfaces have no access to the service registry.
#![deny(unsafe_code)]
mod allocator;
mod composer;
mod dispatch;
mod display;
mod endpoints;
mod events;
#[allow(unsafe_code)]
mod kernel;
mod lifecycle;
mod package;
mod renderer;
mod services;
mod sessions;
mod system;
mod tasks;
mod usage;
use bndr_binder::{codes::*, *};
use bndr_sm::application_lifecycle::{Application, Error, FinishEvent, LaunchPermit, Peer, Phase};
use endpoints::{Endpoints, Route};
use package::{Package, check};
use system::System;

struct Manager {
    api: Platform,
    ports: Endpoints,
    owner: Application,
    sequence: u64,
    pkg: Option<Package>,
    app: Option<Handle>,
    watch: Option<DeathWatch>,
    elapsed: i64,
    uptime: i64,
    display: display::Display,
    vsync: composer::Vsync,
    stack: tasks::Stack,
    system: System,
    events: events::Events,
    services: services::Services,
    workers: services::Workers,
    renderer: renderer::Renderer,
    sessions: sessions::Sessions,
    usage: usage::Usage,
    failed: bool,
    dead: bool,
}
fn ping(thread: &Handle, callback: &Handle) -> Result {
    thread.oneway(APPLICATION_PING, |p| {
        p.put_int(1)?;
        p.put_binder(Some(callback))
    })
}
impl Manager {
    fn snapshot(&self) -> [u64; 5] {
        let (phase, permit, peer) = self.owner.snapshot();
        [
            phase as u64,
            peer.map_or(0, |p| p.pid as u64),
            permit.map_or(0, |p| p.uid as u64),
            permit.map_or(0, |p| p.profile as u64),
            self.sequence,
        ]
    }
    fn next_timeout(&mut self) -> i32 {
        if self.dead {
            return -1;
        }
        match (&self.pkg, &self.app) {
            (Some(pkg), Some(app)) => {
                let timeout = self.events.timeout(pkg, app, &self.ports.completion);
                let timeout = self.system.mix(timeout);
                self.vsync.poll(timeout)
            }
            _ => -1,
        }
    }
    fn observe_death(&mut self) -> Result {
        if self.dead || self.watch.as_ref().is_none_or(|w| w.count() == 0) {
            return Ok(());
        }
        let [phase, pid, uid, profile, seq] = self.snapshot();
        self.owner
            .died(seq, self.app.as_ref().ok_or(FAILED)?.id())
            .map_err(|_| FAILED)?;
        self.dead = true;
        let expected = match self.pkg.as_ref() {
            Some(pkg) if pkg.id.screen => Phase::Finished,
            Some(pkg) if pkg.id.activity => Phase::Started,
            Some(_) => Phase::Bound,
            None => Phase::Responsive,
        };
        properties::set(READY, c"")?;
        if !self.services.empty() || phase != expected as u64 {
            eprintln!("APPLICATION_DIED_EARLY phase={phase}");
            return Err(FAILED);
        }
        println!("ACTIVITY_THREAD_DEAD pid={pid} uid={uid} profile={profile} seq={seq}");
        Ok(())
    }
}

fn run() -> Result {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if !matches!(args.len(), 3 | 4 | 9 | 10) {
        return Err(71);
    }
    let exit = args.len() >= 4;
    let permit = LaunchPermit {
        uid: args[0].parse().map_err(|_| 71)?,
        profile: args[1].parse().map_err(|_| 71)?,
        sequence: args[2].parse().map_err(|_| 71)?,
    };
    if permit.uid == u32::MAX
        || permit.profile > 7
        || !(1..=i64::MAX as u64).contains(&permit.sequence)
        || exit && args[3] != "--exit-on-death"
    {
        return Err(71);
    }
    let pkg = (args.len() >= 9)
        .then(|| package::Identity::new(&args[4..]).map(Package::new))
        .transpose()
        .map_err(|_| 71)?;
    let api = Platform::open().map_err(|_| 72)?;
    api.single_thread().map_err(|_| 72)?;
    let mut owner = Application::new();
    owner.authorize_launch(permit).map_err(|_| 72)?;
    let state = endpoints::State::default();
    let ports = Endpoints::register(&state, api, pkg.as_ref()).map_err(|e| {
        eprintln!("APK_SERVICE_SETUP_FAILED status={e} uid={}", uid());
        74
    })?;
    let fd = ports.fd;
    *state.borrow_mut() = Some(Manager {
        api,
        ports,
        owner,
        sequence: permit.sequence,
        pkg,
        app: None,
        watch: None,
        elapsed: 0,
        uptime: 0,
        display: display::Display::default(),
        vsync: composer::Vsync::new()?,
        stack: tasks::Stack::new()?,
        system: System::new(&state, api)?,
        services: services::Services::new()?,
        workers: services::Workers::default(),
        renderer: renderer::Renderer::default(),
        sessions: sessions::Sessions::new(&state, api)?,
        usage: usage::Usage::new(&state, api)?,
        events: events::Events::new()?,
        failed: false,
        dead: false,
    });
    println!(
        "APPLICATION_MANAGER_READY pid={} uid={} target_uid={} profile={} seq={}",
        pid(),
        uid(),
        permit.uid,
        permit.profile,
        permit.sequence
    );
    loop {
        let timeout = {
            let mut guard = state.borrow_mut();
            let manager = guard.as_mut().ok_or(76)?;
            manager.observe_death().map_err(|_| 76)?;
            manager.renderer.observe_death();
            manager.workers.observe_death();
            if manager.failed || manager.services.failed {
                return Err(76);
            }
            if exit && manager.dead {
                break;
            }
            manager.next_timeout()
        };
        api.dispatch(fd, timeout).map_err(|_| 75)?;
    }
    Ok(())
}
fn main() {
    if let Err(code) = run() {
        eprintln!("APPLICATION_MANAGER_FAILED step={code}");
        std::process::exit(code)
    }
}
