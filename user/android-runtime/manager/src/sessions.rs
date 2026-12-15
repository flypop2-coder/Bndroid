//! Per-application media sessions. Each creation receives fresh owner and
//! controller Binder identities. Destroyed or foreign tokens cannot be reused.
mod controller;
mod owner;
mod queue;
mod wire;

use crate::{
    endpoints::{Factory, Route, State},
    package::{bit, bounded, check},
    system::Query,
};
use bndr_binder::{codes::*, *};

const MAX_SESSIONS: usize = 4;
const MAX_OBSERVERS: usize = 12;

struct Session {
    owner: Handle,
    controller: Handle,
    callback: Handle,
    observers: Vec<Handle>,
    tag: String,
    info: Frame,
    flags: i32,
    active: bool,
    rating: i32,
    launch: Option<Frame>,
    button: Option<Frame>,
    attributes: Option<Frame>,
    metadata: Option<Frame>,
    state: Option<Frame>,
    title: Option<Frame>,
    queue: Option<Frame>,
    pending: Option<queue::Transfer>,
    extras: Option<Frame>,
}
impl Session {
    fn notify(&mut self, code: u32, data: Option<&Parcel>) {
        self.observers.retain(|client| {
            let sent = client.oneway(code, |p| match data {
                Some(data) => p.copy(data),
                None => Ok(()),
            });
            sent.is_ok() || client.alive()
        });
    }
}

pub struct Sessions {
    owner: Factory,
    controller: Factory,
    queue: Factory,
    callback: Class,
    observer: Class,
    entries: Vec<Session>,
}

impl Sessions {
    pub fn new(state: &State, api: Platform) -> Result<Self> {
        Ok(Self {
            owner: Factory::new(
                state,
                api,
                c"android.media.session.ISession",
                Route::Session,
            )?,
            controller: Factory::new(
                state,
                api,
                c"android.media.session.ISessionController",
                Route::Controller,
            )?,
            queue: Factory::with_class(state, api, Class::parcelable_list()?, Route::MediaQueue),
            callback: Class::define(c"android.media.session.ISessionCallback")?,
            observer: Class::define(c"android.media.session.ISessionControllerCallback")?,
            entries: Vec::new(),
        })
    }

    pub fn query(&mut self, route: Route, id: u64, q: Query<'_>) -> Result {
        let code = q.code;
        let result = match route {
            Route::Sessions => self.manager(q),
            Route::Session => self.owner(id, q),
            Route::MediaQueue => self.accept_queue(id, q),
            Route::Controller => {
                let Some(entry) = self.entries.iter_mut().find(|e| e.controller.id() == id) else {
                    return q.out.status(IllegalState);
                };
                entry.control(self.observer, q)
            }
            _ => return Err(UNKNOWN),
        };
        if result == Err(UNKNOWN) {
            eprintln!("APK_MEDIA_SESSION_UNSUPPORTED route={route:?} code={code}");
        }
        result
    }

    fn manager(&mut self, Query { pkg, p, out, code }: Query<'_>) -> Result {
        match code {
            SESSIONS_GLOBAL => {
                p.finish()?;
                out.success()?;
                return out.put_bool(false);
            }
            SESSIONS_KEY_PACKAGE | SESSIONS_CREATE => (),
            _ => return Err(UNKNOWN),
        }
        if p.name()? != pkg.id.name {
            return out.status(Security);
        }
        if code == SESSIONS_KEY_PACKAGE {
            p.finish()?;
            out.success()?;
            return out.put_string(
                self.entries
                    .iter()
                    .any(|e| e.active)
                    .then_some(&pkg.id.name),
            );
        }
        self.entries.retain(|e| e.callback.alive());
        if self.entries.len() >= MAX_SESSIONS {
            return out.status(IllegalState);
        }
        let callback = p.object()?;
        let tag = p.name()?;
        let info = wire::bundle(p)?;
        if p.int()? != 0 || !callback.remote() || callback.associate(self.callback).is_err() {
            return out.status(Security);
        }
        p.finish()?;
        let owner = self.owner.open()?;
        let controller = self.controller.open()?;
        out.success()?;
        out.put_binder(Some(&owner))?;
        self.entries.push(Session {
            owner,
            controller,
            callback,
            observers: Vec::new(),
            tag,
            info,
            flags: 0,
            active: false,
            rating: 0,
            launch: None,
            button: None,
            attributes: None,
            metadata: None,
            state: None,
            title: None,
            queue: None,
            pending: None,
            extras: None,
        });
        println!("APK_MEDIA_SESSION_CREATE live={}", self.entries.len());
        Ok(())
    }
}
