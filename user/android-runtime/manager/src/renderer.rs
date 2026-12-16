//! One out-of-process WebView renderer for a read-only provider. The child
//! has its own UID and SID. It cannot act as the application, change service
//! registrations or request a user task. Android transfers the Chromium
//! control Binder directly to the validated clients after publication.
use super::*;
use crate::package::{WebView, application};
use bndr_sm::webview::*;

struct Client {
    callback: Handle,
    notified: bool,
}
struct Binding {
    service: Handle,
    token: Handle,
    intent: Frame,
    instance: Option<String>,
    clients: Vec<Client>,
    published: Option<Handle>,
    created: bool,
    sent: bool,
}

#[derive(Default)]
pub(super) struct Renderer {
    pid: u32,
    thread: Option<Handle>,
    watch: Option<DeathWatch>,
    bound: bool,
    bind_sent: bool,
    requested: bool,
    binding: Option<Binding>,
}

impl Renderer {
    pub fn observe_death(&mut self) {
        if self.watch.as_ref().is_some_and(|watch| watch.count() != 0) {
            // Never replay the old service or its client handles into a
            // new process. The browser opens a new connection on demand.
            println!("APK_RENDERER_DETACHED pid={}", self.pid);
            *self = Self::default();
        }
    }

    pub fn dispatch(
        &mut self,
        thread: Class,
        route: Route,
        peer: Peer,
        system::Query { pkg, code, p, out }: system::Query<'_>,
    ) -> Result {
        if peer.uid != ISOLATED_UID
            || peer.profile != PROFILE
            || !(peer.pid != 0 && (self.pid == 0 || peer.pid == self.pid)
                || peer.pid == 0 && code == ACTIVITY_SERVICE_DONE && self.pid != 0)
        {
            return out.status(Security);
        }
        let Some(web) = &pkg.data()?.catalog.webview else {
            return out.status(Security);
        };
        match route {
            Route::UserService(system::Service::WebView) if self.bound => {
                system::webview::query(system::Query { pkg, code, p, out })
            }
            Route::Activity => match code {
                ACTIVITY_ATTACH if self.thread.is_none() && peer.pid > 0 => {
                    let handle = p.object()?;
                    check(handle.remote() && p.long()? == SEQUENCE)?;
                    p.finish()?;
                    handle.associate(thread)?;
                    self.watch = Some(DeathWatch::new(&handle)?);
                    self.pid = peer.pid;
                    self.thread = Some(handle);
                    println!(
                        "APK_RENDERER_ATTACHED pid={} uid={} profile={} seq={SEQUENCE}",
                        peer.pid, peer.uid, peer.profile
                    );
                    self.start(pkg, web)?;
                    out.success()
                }
                ACTIVITY_FINISH_ATTACH
                    if self.thread.is_some() && self.bind_sent && !self.bound =>
                {
                    check(p.long()? == SEQUENCE && p.long()? >= 0)?;
                    p.finish()?;
                    self.bound = true;
                    println!("APK_RENDERER_BOUND pid={}", self.pid);
                    self.start(pkg, web)?;
                    out.success()
                }
                ACTIVITY_CHECK_PERMISSION | ACTIVITY_CHECK_DEVICE => {
                    p.name()?;
                    p.int()?;
                    p.int()?;
                    if code == ACTIVITY_CHECK_DEVICE {
                        p.int()?;
                    }
                    p.finish()?;
                    out.success()?;
                    // Never inherit the embedding application's permissions.
                    out.put_int(-1)
                }
                ACTIVITY_CURRENT_USER | ACTIVITY_MONKEY => {
                    p.finish()?;
                    out.success()?;
                    out.put_int(0)
                }
                ACTIVITY_STOP_TOKEN if self.bound => {
                    let b = self.binding.as_ref().ok_or(INVALID_OPERATION)?;
                    p.expect(1)?;
                    let owner = p.name()?;
                    if (owner != pkg.id.name && owner != NAME)
                        || p.name()? != RENDERER
                        || p.object()? != b.service
                    {
                        return out.status(Security);
                    }
                    let start_id = p.int()?;
                    p.finish()?;
                    // This is a bound-only service. stopSelf(-1) clears
                    // start requests but never detaches existing clients.
                    out.success()?;
                    out.put_bool(start_id < 0)
                }
                ACTIVITY_SERVICE_DONE if self.bound => {
                    let b = self.binding.as_mut().ok_or(INVALID_OPERATION)?;
                    check(b.sent && !b.created && p.object()? == b.service)?;
                    for _ in 0..3 {
                        p.expect(0)?;
                    }
                    p.finish()?;
                    b.created = true;
                    println!("APK_RENDERER_CREATED");
                    self.thread
                        .as_ref()
                        .ok_or(DEAD)?
                        .oneway(APPLICATION_BIND_SERVICE, |tx| {
                            tx.put_binder(Some(&b.service))?;
                            tx.put_binder(Some(&b.token))?;
                            tx.copy(&b.intent)?;
                            tx.put_bool(false)?;
                            tx.put_int(2)?;
                            tx.put_long(0)
                        })
                }
                ACTIVITY_PUBLISH_SERVICE if self.bound => {
                    let b = self.binding.as_mut().ok_or(INVALID_OPERATION)?;
                    if !b.created
                        || b.published.is_some()
                        || p.object()? != b.service
                        || p.object()? != b.token
                    {
                        return out.status(Security);
                    }
                    let endpoint = p.object()?;
                    check(endpoint.remote())?;
                    p.finish()?;
                    b.published = Some(endpoint);
                    println!("APK_RENDERER_PUBLISHED");
                    b.notify(&pkg.id.name)?;
                    out.success()
                }
                _ => reject(route, code, out),
            },
            Route::Package
                if matches!(
                    code,
                    PM_PACKAGE_INFO | PM_APPLICATION_INFO | PM_SERVICE_INFO
                ) =>
            {
                if code == PM_SERVICE_INFO {
                    p.expect(1)?;
                }
                let name = p.name()?;
                let service = if code == PM_SERVICE_INFO {
                    Some(p.name()?)
                } else {
                    None
                };
                p.long()?;
                p.expect(0)?;
                p.finish()?;
                out.success()?;
                // LoadedApk checks the declared package and process while
                // initializing the external service's context class loader.
                // Only expose the owning install's public package metadata.
                if name == pkg.id.name && self.bind_sent {
                    match code {
                        PM_PACKAGE_INFO => return out.copy(pkg.data()?.summary()),
                        PM_APPLICATION_INFO => return out.copy(&pkg.data()?.application),
                        _ => (),
                    }
                }
                if name == NAME {
                    match code {
                        PM_PACKAGE_INFO => return out.copy(&web.package),
                        PM_APPLICATION_INFO => return out.copy(&web.application),
                        PM_SERVICE_INFO if service.as_deref() == Some(RENDERER) => {
                            return out.copy(&web.service);
                        }
                        _ => (),
                    }
                }
                out.put_int(0)
            }
            Route::Package if code == PM_INSTALLER => {
                let name = p.name()?;
                p.finish()?;
                if name != NAME && name != pkg.id.name {
                    return out.status(IllegalArgument);
                }
                out.success()?;
                out.put_string(None)
            }
            Route::Package if matches!(code, PM_FEATURES | PM_HAS_FEATURE | PM_IS_INSTANT) => {
                pkg.query(code, p, out, ISOLATED_UID as i32)
            }
            _ => reject(route, code, out),
        }
    }

    fn start(&mut self, pkg: &Package, web: &WebView) -> Result {
        let Some(thread) = &self.thread else {
            return Ok(());
        };
        // A request can be cancelled while init is starting ART. Only
        // publish a service if a corresponding client is still present.
        if !self.bound {
            if !self.bind_sent {
                let bind = pkg.data()?.renderer_bind.as_ref().ok_or(BAD_VALUE)?;
                thread.oneway(APPLICATION_BIND, |tx| {
                    tx.copy(bind)?;
                    tx.put_long(time::elapsed())?;
                    tx.put_long(time::uptime())
                })?;
                self.bind_sent = true;
                println!("APK_RENDERER_BIND_SENT");
            }
            return Ok(());
        }
        let Some(b) = &mut self.binding else {
            return Ok(());
        };
        if b.sent || b.clients.is_empty() {
            return Ok(());
        }
        thread.oneway(APPLICATION_CREATE_SERVICE, |tx| {
            tx.put_binder(Some(&b.service))?;
            tx.copy(&web.external)?;
            tx.copy(&web.compatibility)?;
            tx.put_int(2)
        })?;
        b.sent = true;
        Ok(())
    }
    pub fn matches_bind(&self, pkg: &Package, app: &Handle, p: &Parcel) -> Result<bool> {
        let at = p.pos();
        let result = (|| -> Result<()> {
            application(p, app)?;
            check(p.binder()?.is_none())?;
            let web = pkg.data()?.catalog.webview.as_ref().ok_or(BAD_VALUE)?;
            let start = p.pos();
            let before = web.request.before;
            check(p.flat(start, before)? == web.request.sample.flat(0, before)?)
        })();
        p.seek(at)?;
        Ok(result.is_ok())
    }

    pub fn subscribe(
        &mut self,
        pkg: &Package,
        app: &Handle,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        let web = pkg.data()?.catalog.webview.as_ref().ok_or(BAD_VALUE)?;
        let result = (|| -> Result<()> {
            application(p, app)?;
            check(p.binder()?.is_none())?;
            let intent = web.request.deliver(p, &web.delivery)?;
            p.expect(-1)?;
            let callback = p.object()?;
            let flags = p.long()? as u64;
            let instance = if code == ACTIVITY_BIND_INSTANCE {
                p.optional()?
            } else {
                None
            };
            check(instance.as_ref().is_none_or(|s| {
                !s.is_empty()
                    && s.len() <= 64
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
            }))?;
            check(p.name()? == pkg.id.name)?;
            p.expect(0)?;
            p.finish()?;
            const EXTERNAL: u64 = 0x8000_0000 | (1 << 62);
            check(callback.remote() && flags & EXTERNAL != 0)?;
            callback.associate(Class::define(c"android.app.IServiceConnection")?)?;
            if self.binding.is_none() {
                check(flags & 1 != 0)?;
                let class = Class::define(c"org.bndroid.core.IServiceToken")?;
                let binding = Binding {
                    service: class.token()?,
                    token: class.token()?,
                    instance: instance.clone(),
                    intent,
                    clients: Vec::new(),
                    published: None,
                    created: false,
                    sent: false,
                };
                // Multiple external bindings share a single isolated process.
                // Queue it only after the entire intent and client are valid.
                if self.thread.is_none() && !self.requested {
                    kernel::request_renderer()?;
                    self.requested = true;
                }
                self.binding = Some(binding);
            }
            let b = self.binding.as_mut().ok_or(BAD_VALUE)?;
            check(b.instance == instance)?;
            if !b.clients.iter().any(|c| c.callback == callback) {
                check(b.clients.len() < 8)?;
                b.clients.push(Client {
                    callback,
                    notified: false,
                });
            }
            println!(
                "APK_RENDERER_CLIENT count={} flags={flags:x}",
                b.clients.len()
            );
            b.notify(&pkg.id.name)?;
            self.start(pkg, web)
        })();
        if let Err(e) = result {
            eprintln!(
                "APK_RENDERER_BIND_REJECTED code={code} offset={} size={} status={e}",
                p.pos(),
                p.size()
            );
        }
        out.success()?;
        out.put_int(i32::from(result.is_ok()))
    }
    pub fn owns_connection(&self, p: &Parcel) -> Result<bool> {
        let Some(b) = &self.binding else {
            return Ok(false);
        };
        let at = p.pos();
        let found = p
            .object()
            .is_ok_and(|h| b.clients.iter().any(|c| c.callback == h));
        p.seek(at)?;
        Ok(found)
    }
    pub fn unbind(&mut self, p: &Parcel, out: &mut Parcel) -> Result {
        let callback = p.object()?;
        p.finish()?;
        let b = self.binding.as_mut().ok_or(BAD_VALUE)?;
        b.clients.retain(|c| c.callback != callback);
        if b.clients.is_empty() {
            println!("APK_RENDERER_UNBOUND pid={}", self.pid);
            if !b.sent {
                self.binding = None;
            }
        }
        out.success()?;
        out.put_bool(true)
    }
}
impl Binding {
    fn notify(&mut self, package: &str) -> Result {
        let Some(binder) = &self.published else {
            return Ok(());
        };
        for client in self.clients.iter_mut().filter(|c| !c.notified) {
            client.callback.oneway(CONNECTION_CONNECTED, |tx| {
                tx.put_int(1)?;
                tx.put_name(package)?;
                tx.put_name(RENDERER)?;
                tx.put_binder(Some(binder))?;
                tx.put_binder(None)?;
                tx.put_bool(false)
            })?;
            client.notified = true;
        }
        Ok(())
    }
}
fn reject(route: Route, code: u32, out: &mut Parcel) -> Result {
    eprintln!("APK_RENDERER_DENIED route={route:?} code={code}");
    out.status(Security)
}
