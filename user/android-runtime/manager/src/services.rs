//! Local Android Service transport. The lifecycle and client count are
//! owned by bndr-sm. This module owns the corresponding Binder references.
use crate::package::{self, Package, check};
use crate::system::notifications::Notifications;
use bndr_binder::{codes::*, *};
mod foreground;
mod workers;
use bndr_sm::android_service::{Action, Service};
pub use workers::Workers;

struct Subscription {
    target: usize,
    intent: Frame,
    connection: Handle,
    create: bool,
}
impl Subscription {
    fn read(
        pkg: &Package,
        p: &Parcel,
        instance: bool,
        target: usize,
        intent: Frame,
    ) -> Result<Self> {
        p.expect(-1)?;
        let connection = p.object()?;
        let flags = p.long()?;
        // Public lifetime and scheduling hints only. Do not pass through
        // external service, permission inheritance or activity grants.
        const BIND_HINTS: i64 = 0x4000_01ff;
        check(connection.remote() && flags & !BIND_HINTS == 0)?;
        if instance {
            p.expect(-1)?
        }
        check(p.name()? == pkg.id.name)?;
        p.expect(0)?;
        p.finish()?;
        connection.associate(Class::define(c"android.app.IServiceConnection")?)?;
        Ok(Self {
            target,
            intent,
            connection,
            create: flags & 1 != 0,
        })
    }
}

struct Client {
    connection: Handle,
    notified: bool,
}
struct Binding {
    token: Handle,
    intent: Frame,
    published: Option<Handle>,
}
struct Instance {
    active_since: i64,
    last_activity: i64,
    target: usize,
    token: Handle,
    binding: Option<Binding>,
    clients: [Option<Client>; 8],
    state: Service,
    stopping: bool,
    foreground: foreground::State,
}
pub struct Services {
    class: Class,
    slots: [Option<Instance>; 8],
    ending: bool,
    pub failed: bool,
}
pub struct Context<'a> {
    pub pkg: &'a Package,
    pub app: &'a Handle,
    pub tokens: Vec<&'a Handle>,
}
impl Context<'_> {
    fn component(&self, out: &mut Parcel, target: usize) -> Result {
        out.put_name(&self.pkg.id.name)?;
        out.put_name(&self.pkg.data()?.catalog.services[target].name)
    }
    fn send(&self, s: &Instance, code: u32, f: impl FnOnce(&mut Parcel) -> Result) -> Result {
        self.app.oneway(code, |p| {
            p.put_binder(Some(&s.token))?;
            f(p)
        })
    }
}
fn reply(out: &mut Parcel, value: bool) -> Result {
    out.success()?;
    out.put_int(value.into())
}

impl Services {
    pub fn new() -> Result<Self> {
        Ok(Self {
            class: Class::define(c"org.bndroid.core.IServiceToken")?,
            slots: std::array::from_fn(|_| None),
            ending: false,
            failed: false,
        })
    }
    pub fn empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }
    pub fn handles(code: u32) -> bool {
        matches!(
            code,
            ACTIVITY_START_SERVICE
                | ACTIVITY_SERVICE_FOREGROUND
                | ACTIVITY_FOREGROUND_TYPE
                | ACTIVITY_STOP_SERVICE
                | ACTIVITY_STOP_TOKEN
                | ACTIVITY_SERVICE_DONE
                | ACTIVITY_BIND_SERVICE
                | ACTIVITY_BIND_INSTANCE
                | ACTIVITY_UNBIND_SERVICE
                | ACTIVITY_PUBLISH_SERVICE
                | ACTIVITY_UNBIND_FINISHED
                | ACTIVITY_PEEK_SERVICE
        )
    }
    fn find(&self, target: usize) -> Option<usize> {
        self.slots.iter().position(|s| {
            s.as_ref()
                .is_some_and(|s| s.target == target && !s.stopping)
        })
    }
    fn token(&self, p: &Parcel) -> Result<usize> {
        let token = p.object()?;
        self.slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.token == token))
            .ok_or(BAD_VALUE)
    }
    fn slot(&mut self, i: usize) -> Result<&mut Instance> {
        let service = self
            .slots
            .get_mut(i)
            .and_then(Option::as_mut)
            .ok_or(BAD_VALUE)?;
        service.last_activity = time::uptime();
        Ok(service)
    }
    fn lookup(&mut self, cx: &Context, target: usize, create: bool) -> Result<usize> {
        if let Some(i) = self.find(target) {
            return Ok(i);
        }
        check(create && !self.ending)?;
        let i = self
            .slots
            .iter()
            .position(Option::is_none)
            .ok_or(BAD_VALUE)?;
        let s = Instance {
            active_since: time::elapsed(),
            last_activity: time::uptime(),
            target,
            token: self.class.token()?,
            binding: None,
            clients: std::array::from_fn(|_| None),
            state: Service::default(),
            stopping: false,
            foreground: foreground::State::default(),
        };
        let catalog = &cx.pkg.data()?.catalog;
        let entry = &catalog.services[target];
        cx.send(&s, APPLICATION_CREATE_SERVICE, |msg| {
            msg.copy(&entry.info)?;
            let compatibility = if cx.pkg.data()?.workers.process(target).is_ok() {
                cx.pkg.data()?.workers.compatibility()?
            } else {
                catalog.compatibility.as_deref().ok_or(BAD_VALUE)?
            };
            msg.copy(compatibility)?;
            msg.put_int(2)
        })
        .inspect_err(|_| self.failed = true)?;
        self.slots[i] = Some(s);
        println!("APK_SERVICE_CREATE slot={i} name={}", entry.name);
        Ok(i)
    }
    fn apply(&mut self, cx: &Context, i: usize, action: Action, id: i32) -> Result {
        let s = self.slot(i)?;
        match action {
            Action::Rejected => return Err(BAD_VALUE),
            Action::Accepted => return Ok(()),
            Action::Destroyed => {
                self.slots[i] = None;
                return Ok(());
            }
            Action::Destroy => {
                s.stopping = true;
                println!("APK_SERVICE_STOP slot={i} id={id}");
                cx.send(s, APPLICATION_STOP_SERVICE, |_| Ok(()))
            }
            Action::Bind | Action::Rebind | Action::Unbind => {
                let bind = action != Action::Unbind;
                let rebind = action == Action::Rebind;
                let binding = s.binding.as_ref().ok_or(BAD_VALUE)?;
                if bind {
                    println!("APK_BINDING_BIND slot={i} rebind={}", u8::from(rebind))
                } else {
                    println!("APK_BINDING_UNBIND slot={i}")
                }
                cx.send(
                    s,
                    if bind {
                        APPLICATION_BIND_SERVICE
                    } else {
                        APPLICATION_UNBIND_SERVICE
                    },
                    |msg| {
                        msg.put_binder(Some(&binding.token))?;
                        msg.copy(&binding.intent)?;
                        if bind {
                            msg.put_bool(rebind)?;
                            msg.put_int(2)?;
                            msg.put_long(0)?
                        }
                        Ok(())
                    },
                )
            }
            Action::Connect => {
                let binding = s.binding.as_ref().ok_or(BAD_VALUE)?;
                s.clients
                    .iter_mut()
                    .enumerate()
                    .try_for_each(|(n, client)| {
                        let Some(client) = client.as_mut().filter(|c| !c.notified) else {
                            return Ok(());
                        };
                        client.connection.oneway(CONNECTION_CONNECTED, |msg| {
                            msg.put_int(1)?;
                            cx.component(msg, s.target)?;
                            msg.put_binder(binding.published.as_ref())?;
                            msg.put_binder(None)?;
                            msg.put_bool(false)
                        })?;
                        client.notified = true;
                        println!(
                            "APK_BINDING_CONNECTED slot={i} client={n} null={}",
                            u8::from(binding.published.is_none())
                        );
                        Ok(())
                    })
            }
        }
        .inspect_err(|_| self.failed = true)
    }
    fn acknowledge(&mut self, cx: &Context, p: &Parcel, alerts: &mut Notifications) -> Result {
        let i = self.token(p)?;
        let (kind, id, result) = (p.int()?, p.int()?, p.int()?);
        p.finish()?;
        let action = self.slot(i)?.state.done(kind, id, result);
        if action == Action::Destroyed {
            self.slot(i)?.foreground.clear(alerts);
        }
        if action == Action::Rejected {
            eprintln!("APK_SERVICE_REJECTED slot={i} kind={kind} id={id} result={result}");
            return Err(BAD_VALUE);
        }
        println!("APK_SERVICE_DONE slot={i} kind={kind} id={id} result={result}");
        self.apply(cx, i, action, -1)
    }
    fn subscribe(&mut self, cx: &Context, p: &Parcel, instance: bool) -> Result {
        check(!self.ending)?;
        let (target, intent) = cx.pkg.local_service(p, false)?;
        let request = Subscription::read(cx.pkg, p, instance, target, intent)?;
        self.connect(cx, request)
    }

    fn connect(&mut self, cx: &Context, request: Subscription) -> Result {
        let Subscription {
            target,
            intent,
            connection,
            create,
        } = request;
        let i = self.lookup(cx, target, create)?;
        let class = self.class;
        let s = self.slot(i)?;
        if s.clients
            .iter()
            .flatten()
            .any(|c| c.connection == connection)
        {
            return Ok(());
        }
        let entry = s
            .clients
            .iter_mut()
            .find(|c| c.is_none())
            .ok_or(BAD_VALUE)?;
        let action = s.state.bind(create);
        check(action != Action::Rejected)?;
        if action == Action::Bind {
            let Ok(token) = class.token() else {
                self.failed = true;
                return Err(FAILED);
            };
            s.binding = Some(Binding {
                token,
                intent,
                published: None,
            });
        }
        *entry = Some(Client {
            connection,
            notified: false,
        });
        self.apply(cx, i, action, -1)
    }
    fn unbind(&mut self, cx: &Context, p: &Parcel) -> Result {
        let connection = p.object()?;
        p.finish()?;
        self.disconnect(cx, &connection)
    }

    fn disconnect(&mut self, cx: &Context, connection: &Handle) -> Result {
        let mut any = false;
        for i in 0..self.slots.len() {
            let Some(s) = self.slots[i].as_mut() else {
                continue;
            };
            let Some(entry) = s
                .clients
                .iter_mut()
                .find(|c| c.as_ref().is_some_and(|c| &c.connection == connection))
            else {
                continue;
            };
            *entry = None;
            let action = s.state.unbind();
            any |= self.apply(cx, i, action, -1).is_ok()
        }
        check(any)
    }
    fn publication(&mut self, cx: &Context, p: &Parcel, out: &mut Parcel, publish: bool) -> Result {
        let Ok(i) = self.token(p) else {
            return out.status(Security);
        };
        let s = self.slot(i)?;
        let Some(binding) = &mut s.binding else {
            return out.status(Security);
        };
        if p.object().as_ref() != Ok(&binding.token) {
            return out.status(Security);
        }
        let endpoint = if publish {
            let Ok(b) = p.binder() else {
                return out.status(Security);
            };
            if b.as_ref().is_some_and(|h| !h.remote()) {
                return out.status(Security);
            }
            b
        } else {
            None
        };
        if !p.end() {
            return out.status(Security);
        }
        let action = if publish {
            s.state.publish()
        } else {
            s.state.unbound(true)
        };
        if action == Action::Rejected {
            return out.status(Security);
        }
        if publish {
            binding.published = endpoint
        }
        println!(
            "APK_BINDING_{} slot={i}",
            if publish { "PUBLISHED" } else { "FINISHED" }
        );
        out.status(if self.apply(cx, i, action, -1).is_ok() {
            Success
        } else {
            IllegalState
        })
    }
    fn peek(&self, cx: &Context, p: &Parcel) -> Option<&Handle> {
        let (target, _) = cx.pkg.local_service(p, false).ok()?;
        if p.int() != Ok(-1) || p.name().ok()? != cx.pkg.id.name || !p.end() {
            return None;
        }
        self.slots[self.find(target)?]
            .as_ref()?
            .binding
            .as_ref()?
            .published
            .as_ref()
    }
    fn component_token(&mut self, cx: &Context, p: &Parcel) -> Result<usize> {
        p.expect(1)?;
        check(p.name()? == cx.pkg.id.name)?;
        let name = p.name()?;
        let i = self.token(p)?;
        let s = self.slot(i)?;
        check(cx.pkg.data()?.catalog.services[s.target].name == name)?;
        Ok(i)
    }
    fn stop(&mut self, cx: &Context, p: &Parcel) -> Result {
        let i = self.component_token(cx, p)?;
        let s = self.slot(i)?;
        let id = p.int()?;
        p.finish()?;
        let action = s.state.stop(id);
        self.apply(cx, i, action, id)
    }
    fn request(&mut self, cx: &Context, p: &Parcel, start: bool) -> Result<usize> {
        check(!self.ending)?;
        let (target, intent) = cx.pkg.local_service(p, !start)?;
        p.expect(-1)?;
        let foreground = start && p.boolean()?;
        if start {
            if foreground {
                foreground::media_service(cx, target)?;
            }
            check(p.name()? == cx.pkg.id.name)?;
            p.optional()?;
        }
        p.expect(0)?;
        p.finish()?;
        let i = self.lookup(cx, target, start)?;
        let s = self.slot(i)?;
        if !start {
            let action = s.state.stop(-1);
            self.apply(cx, i, action, -1)?;
        } else {
            let id = s.state.start().ok_or(BAD_VALUE)?;
            cx.send(s, APPLICATION_SERVICE_ARGS, |msg| {
                msg.put_int(1)?;
                msg.put_int(1)?;
                msg.put_name("android.app.ServiceStartArgs")?;
                for word in [1, 0, id, 0] {
                    msg.put_int(word)?
                }
                msg.copy(&intent)
            })
            .inspect_err(|_| self.failed = true)?;
            println!("APK_SERVICE_START slot={i} id={id}");
        }
        Ok(target)
    }
    pub fn query(
        &mut self,
        cx: &Context,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
        alerts: &mut Notifications,
    ) -> Result {
        match code {
            ACTIVITY_SERVICE_FOREGROUND | ACTIVITY_FOREGROUND_TYPE => {
                self.foreground(cx, code, p, out, alerts)
            }
            ACTIVITY_SERVICE_DONE => self.acknowledge(cx, p, alerts),
            ACTIVITY_BIND_SERVICE | ACTIVITY_BIND_INSTANCE => {
                if package::application(p, cx.app).is_err()
                    || !p
                        .binder()
                        .is_ok_and(|h| h.is_none_or(|h| cx.tokens.contains(&&h)))
                {
                    return out.status(Security);
                }
                reply(
                    out,
                    self.subscribe(cx, p, code == ACTIVITY_BIND_INSTANCE)
                        .is_ok(),
                )
            }
            ACTIVITY_UNBIND_SERVICE => reply(out, self.unbind(cx, p).is_ok()),
            ACTIVITY_PUBLISH_SERVICE | ACTIVITY_UNBIND_FINISHED => {
                self.publication(cx, p, out, code == ACTIVITY_PUBLISH_SERVICE)
            }
            ACTIVITY_PEEK_SERVICE => {
                out.success()?;
                out.put_binder(self.peek(cx, p))
            }
            ACTIVITY_STOP_TOKEN => reply(out, self.stop(cx, p).is_ok()),
            ACTIVITY_START_SERVICE | ACTIVITY_STOP_SERVICE => {
                let start = code == ACTIVITY_START_SERVICE;
                if package::application(p, cx.app).is_err() {
                    return out.status(Security);
                }
                let result = self.request(cx, p, start);
                reply(out, result.is_ok())?;
                if start && let Ok(target) = result {
                    cx.component(out, target)?
                }
                Ok(())
            }
            _ => Err(UNKNOWN),
        }
    }
    pub fn resume_after_drain(&mut self) -> Result {
        if self.ending {
            check(self.empty())?;
            self.ending = false;
        }
        Ok(())
    }
    pub fn finish(&mut self, cx: &Context) -> Result {
        self.ending = true;
        for i in 0..self.slots.len() {
            let Some(s) = self.slots[i].as_mut() else {
                continue;
            };
            s.clients.fill_with(|| None);
            let action = s.state.finish();
            self.apply(cx, i, action, -1)?;
        }
        Ok(())
    }
}
