//! Binder service registration is the composition root. Endpoint closures
//! hold weak references. A reentrant callback cannot alias manager state.
use super::*;
use std::{
    cell::RefCell,
    ffi::CStr,
    rc::{Rc, Weak},
};
pub type State = Rc<RefCell<Option<Manager>>>;
#[derive(Clone, Copy, Debug)]
pub enum Route {
    Activity,
    Control,
    Callback,
    Package,
    Permission,
    UserService(system::Service),
    Alarm,
    Complete,
    Tasks,
    AppTask,
    Sessions,
    Session,
    Controller,
    MediaQueue,
    Usage,
    AudioTrack,
    AudioEffect,
    Client,
    Display,
    Composer,
    ComposerAidl,
    Allocator,
    Window,
    Settings,
    Input,
    Ime,
    Grant,
}

struct Builder {
    owner: Weak<RefCell<Option<Manager>>>,
    api: Platform,
    registered: Vec<Handle>,
}
pub(super) struct Factory {
    owner: Weak<RefCell<Option<Manager>>>,
    api: Platform,
    class: Class,
    route: Route,
}
impl Factory {
    pub(super) fn new(
        state: &State,
        api: Platform,
        descriptor: &'static CStr,
        route: Route,
    ) -> Result<Self> {
        Ok(Self::with_class(
            state,
            api,
            Class::define(descriptor)?,
            route,
        ))
    }
    pub(super) fn with_class(state: &State, api: Platform, class: Class, route: Route) -> Self {
        Self {
            owner: Rc::downgrade(state),
            api,
            class,
            route,
        }
    }
    pub(super) fn open(&self) -> Result<Handle> {
        self.holding(())
    }
    // Tie a session's storage to the remote handle without retaining a
    // strong reference from the manager back to the endpoint.
    pub(super) fn holding(&self, resource: impl 'static + Sized) -> Result<Handle> {
        let weak = self.owner.clone();
        let route = self.route;
        let handle = self.class.endpoint(move |id, code, input, out| {
            let _guard = &resource;
            let owner = weak.upgrade().ok_or(DEAD)?;
            let mut state = owner.try_borrow_mut().map_err(|_| INVALID_OPERATION)?;
            let manager = state.as_mut().ok_or(INVALID_OPERATION)?;
            let result = manager.dispatch(route, id, code, input, out);
            if result == Err(FAILED) {
                manager.failed = true
            }
            result
        })?;
        self.api.require_sid(&handle);
        Ok(handle)
    }
}
impl Builder {
    fn local(&self, descriptor: &'static CStr, route: Route) -> Result<Handle> {
        Factory {
            owner: self.owner.clone(),
            api: self.api,
            class: Class::define(descriptor)?,
            route,
        }
        .open()
    }
    fn add(&mut self, name: &'static CStr, descriptor: &'static CStr, route: Route) -> Result {
        let handle = self.local(descriptor, route)?;
        if matches!(route, Route::Allocator) {
            self.api.declare_hal(&handle)?;
        }
        let add = if matches!(
            route,
            Route::Activity
                | Route::Package
                | Route::Permission
                | Route::UserService(system::Service::WebView)
        ) && std::path::Path::new(bndr_sm::webview::PROVIDER).is_file()
        {
            Platform::register_isolated
        } else {
            Platform::register
        };
        add(self.api, &handle, name).inspect_err(|e| {
            eprintln!(
                "APK_SERVICE_REGISTRATION_FAILED name={} status={e}",
                name.to_string_lossy()
            );
        })?;
        self.registered.push(handle);
        Ok(())
    }
}
pub struct Endpoints {
    pub thread: Class,
    pub callback: Handle,
    pub started: Handle,
    pub redirect: Handle,
    pub completion: Handle,
    pub client: Handle,
    pub app_task: Handle,
    pub container: Handle,
    pub settings: Handle,
    pub grant: Handle,
    pub fd: i32,
    _published: Vec<Handle>,
}
impl Endpoints {
    pub fn register(
        state: &State,
        api: Platform,
        package: Option<&package::Package>,
    ) -> Result<Self> {
        use Route::*;
        let mut b = Builder {
            owner: Rc::downgrade(state),
            api,
            registered: Vec::new(),
        };
        let thread = Class::define(THREAD_DESCRIPTOR)?;
        let callback = b.local(c"android.os.IRemoteCallback", Callback)?;
        let started = b.local(c"android.os.IRemoteCallback", Callback)?;
        let redirect = b.local(c"android.os.IRemoteCallback", Callback)?;
        let completion = b.local(c"android.app.IAlarmCompleteListener", Complete)?;
        let client = b.local(c"android.app.IActivityClientController", Client)?;
        let settings = b.local(c"android.content.IContentProvider", Settings)?;
        let grant = b.local(c"org.bndroid.preview.IGrant", Grant)?;
        let fd = api.start_poll()?;
        b.add(c"activity", ACTIVITY_DESCRIPTOR, Activity)?;
        b.add(CONTROL_SERVICE, CONTROL_DESCRIPTOR, Control)?;
        if let Some(pkg) = package {
            b.add(c"package", c"android.content.pm.IPackageManager", Package)?;
            b.add(
                c"permissionmgr",
                c"android.permission.IPermissionManager",
                Permission,
            )?;
            b.add(c"alarm", c"android.app.IAlarmManager", Alarm)?;
            b.add(
                c"media_session",
                c"android.media.session.ISessionManager",
                Sessions,
            )?;
            for &(name, descriptor, kind) in system::DIRECTORY {
                b.add(name, descriptor, UserService(kind))?
            }
            if pkg.id.screen {
                b.add(c"input", c"android.hardware.input.IInputManager", Input)?;
                b.add(c"SurfaceFlinger", c"android.ui.ISurfaceComposer", Composer)?;
                b.add(
                    c"SurfaceFlingerAIDL",
                    c"android.gui.ISurfaceComposer",
                    ComposerAidl,
                )?;
                b.add(
                    c"android.hardware.graphics.allocator.IAllocator/default",
                    c"android.hardware.graphics.allocator.IAllocator",
                    Allocator,
                )?;
                b.add(c"activity_task", c"android.app.IActivityTaskManager", Tasks)?;
                b.add(
                    c"input_method",
                    c"com.android.internal.view.IInputMethodManager",
                    Ime,
                )?;
            }
            if pkg.id.activity {
                b.add(
                    c"display",
                    c"android.hardware.display.IDisplayManager",
                    Display,
                )?;
                b.add(c"window", c"android.view.IWindowManager", Window)?;
            }
        }
        Ok(Self {
            thread,
            callback,
            started,
            redirect,
            completion,
            client,
            app_task: b.local(c"android.app.IAppTask", AppTask)?,
            container: Class::define(c"android.window.IWindowContainerToken")?.token()?,
            settings,
            grant,
            fd,
            _published: b.registered,
        })
    }
}
