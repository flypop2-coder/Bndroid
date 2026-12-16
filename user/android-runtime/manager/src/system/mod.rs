//! Session services. Each handler receives only its own persistent state,
//! the validated package and the current request, never the manager.
mod audio;
mod audio_host;
pub(crate) use audio::attributes;
mod camera;
mod channels;
mod clipboard;
mod content;
mod location;
mod media_router;
mod network;
pub(crate) mod notifications;
mod power;
mod process;
mod registry;
mod widget_previews;
mod sensors;
mod storage;
mod users;
pub(crate) mod webview;
use crate::package::{Package, bit, bounded, check};
use bndr_binder::{codes::*, *};
pub(crate) use process::Process;
pub use process::state as process_state;
use std::ffi::CStr;

pub struct Query<'a> {
    pub code: u32,
    pub p: &'a Parcel,
    pub out: &'a mut Parcel,
    pub pkg: &'a Package,
}
fn owner(p: &Parcel, pkg: &Package) -> bool {
    p.name().as_deref() == Ok(pkg.id.name.as_str())
}
fn answer(out: &mut Parcel, n: i32) -> Result {
    out.success()?;
    out.put_int(n)
}
fn empty(out: &mut Parcel) -> Result {
    answer(out, 1)?;
    out.put_int(0)
}
#[derive(Clone, Copy, Debug)]
pub enum Service {
    User,
    Content,
    Notification,
    Clipboard,
    Jobs,
    Shortcuts,
    Accounts,
    Profiles,
    Restrictions,
    UiMode,
    Roles,
    Text,
    Uri,
    Widgets,
    Volumes,
    StorageStats,
    Audio,
    AudioPolicy,
    AudioFlinger,
    MediaRouter,
    Sensors,
    Camera,
    WebView,
    Trust,
    Location,
    Battery,
    Properties,
    Thermal,
    Power,
    Ops,
    Legacy,
    Statistics,
    Network,
}
use Service::*;
pub const DIRECTORY: &[(&CStr, &CStr, Service)] = &[
    (c"user", c"android.os.IUserManager", User),
    (c"content", c"android.content.IContentService", Content),
    (
        c"notification",
        c"android.app.INotificationManager",
        Notification,
    ),
    (c"clipboard", c"android.content.IClipboard", Clipboard),
    (c"jobscheduler", c"android.app.job.IJobScheduler", Jobs),
    (
        c"shortcut",
        c"android.content.pm.IShortcutService",
        Shortcuts,
    ),
    (c"account", c"android.accounts.IAccountManager", Accounts),
    (
        c"crossprofileapps",
        c"android.content.pm.ICrossProfileApps",
        Profiles,
    ),
    (
        c"restrictions",
        c"android.content.IRestrictionsManager",
        Restrictions,
    ),
    (c"uimode", c"android.app.IUiModeManager", UiMode),
    (c"role", c"android.app.role.IRoleManager", Roles),
    (
        c"textservices",
        c"com.android.internal.textservice.ITextServicesManager",
        Text,
    ),
    (c"uri_grants", c"android.app.IUriGrantsManager", Uri),
    (
        c"appwidget",
        c"com.android.internal.appwidget.IAppWidgetService",
        Widgets,
    ),
    (c"mount", c"android.os.storage.IStorageManager", Volumes),
    (
        c"webviewupdate",
        c"android.webkit.IWebViewUpdateService",
        WebView,
    ),
    (c"sensorservice", c"android.gui.SensorServer", Sensors),
    (c"media.camera", c"android.hardware.ICameraService", Camera),
    (c"location", c"android.location.ILocationManager", Location),
    (c"audio", c"android.media.IAudioService", Audio),
    (
        c"media.audio_policy",
        c"android.media.IAudioPolicyService",
        AudioPolicy,
    ),
    (
        c"media.audio_flinger",
        c"android.media.IAudioFlingerService",
        AudioFlinger,
    ),
    (c"trust", c"android.app.trust.ITrustManager", Trust),
    (
        c"media_router",
        c"android.media.IMediaRouterService",
        MediaRouter,
    ),
    (
        c"storagestats",
        c"android.app.usage.IStorageStatsManager",
        StorageStats,
    ),
    (
        c"batterystats",
        c"com.android.internal.app.IBatteryStats",
        Battery,
    ),
    (
        c"batteryproperties",
        c"android.os.IBatteryPropertiesRegistrar",
        Properties,
    ),
    (c"thermalservice", c"android.os.IThermalService", Thermal),
    (c"power", c"android.os.IPowerManager", Power),
    (c"appops", c"com.android.internal.app.IAppOpsService", Ops),
    (
        c"legacy_permission",
        c"android.permission.ILegacyPermissionManager",
        Legacy,
    ),
    (c"netstats", c"android.net.INetworkStatsService", Statistics),
    (
        c"connectivity",
        c"android.net.IConnectivityManager",
        Network,
    ),
];

pub struct System {
    response: Class,
    power: power::Power,
    players: audio::Players,
    native_audio: audio_host::Audio,
    cameras: camera::Cameras,
    routes: media_router::Routes,
    network: network::Connectivity,
    content: content::Content,
    widget_previews: widget_previews::Previews,
    pub notifications: notifications::Notifications,
    pub clipboard: clipboard::Clipboard,
}
impl System {
    pub fn new(state: &crate::endpoints::State, api: Platform) -> Result<Self> {
        Ok(Self {
            response: Class::define(c"android.accounts.IAccountManagerResponse")?,
            power: power::Power::new()?,
            players: audio::Players::new()?,
            native_audio: audio_host::Audio::new(state, api)?,
            cameras: camera::Cameras::default(),
            routes: media_router::Routes::new()?,
            network: network::Connectivity::new()?,
            content: content::Content::new()?,
            widget_previews: Default::default(),
            notifications: notifications::Notifications::new()?,
            clipboard: clipboard::Clipboard::new()?,
        })
    }
    pub fn mix(&mut self, timeout: i32) -> i32 {
        self.native_audio.output.mix(timeout)
    }
    pub fn effect(&mut self, id: u64, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        self.native_audio.output.effect(id, code, p, out)
    }
    pub fn track(&mut self, id: u64, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        self.native_audio.output.track(id, code, p, out)
    }
    pub fn query(&mut self, service: Service, q: Query<'_>) -> Result {
        let code = q.code;
        let result = match service {
            User => users::user(q),
            Accounts => users::accounts(q, self.response),
            Profiles => users::profiles(q),
            Restrictions => users::restrictions(q),
            UiMode => users::ui(q),
            Roles => users::roles(q),
            Text => users::spell(q),
            Content => self.content.query(q.pkg, code, q.p, q.out),
            Notification => self.notifications.query(
                &q.pkg.id.name,
                q.pkg.id.screen,
                q.pkg.data()?.catalog.grants.notifications,
                code,
                q.p,
                q.out,
            ),
            Clipboard => self.clipboard.query(&q.pkg.id.name, code, q.p, q.out),
            Uri => storage::uri(q),
            Volumes => storage::volumes(q),
            StorageStats => storage::stats(q),
            Camera => self.cameras.query(q),
            Audio => self.players.query(q),
            AudioPolicy => self.native_audio.policy(q, self.players.active()),
            AudioFlinger => self.native_audio.flinger(q),
            Trust => {
                if !matches!(code, TRUST_LOCKED | TRUST_SECURE) {
                    return Err(UNKNOWN);
                }
                if q.p.int()? != 0 || q.p.int()? != 0 {
                    return q.out.status(Security);
                }
                q.p.finish()?;
                // There is one unlocked virtual user, with no credential
                // store. This service cannot unlock or change any user.
                answer(q.out, 0)
            }
            MediaRouter => self.routes.query(q, self.players.active()),
            Sensors => sensors::query(q),
            WebView => webview::query(q),
            Location => location::query(q),
            Widgets
                if matches!(
                    q.code,
                    WIDGET_PREVIEW_SET | WIDGET_PREVIEW_GET | WIDGET_PREVIEW_REMOVE
                ) =>
            {
                self.widget_previews.request(q)
            }
            Widgets => registry::widgets(q),
            Jobs => registry::jobs(q),
            Shortcuts => registry::shortcuts(q),
            Ops => process::app_ops(q),
            Legacy => process::legacy(q),
            Battery | Properties => power::battery(q, matches!(service, Properties)),
            Thermal => self.power.thermal(q),
            Power => self.power.query(q),
            Statistics => network::statistics(q),
            Network => self.network.query(q),
        };
        if result == Err(UNKNOWN) {
            eprintln!("APK_{}_UNSUPPORTED code={code}", service.label())
        }
        result
    }
}
impl Service {
    /// Only cleanup of this process's own handles and completion of
    /// channel initialization can outlive the last Activity.
    pub fn oneway(self, code: u32) -> bool {
        matches!(self, Audio) && audio::oneway(code)
    }
    pub fn after_destroy(self, code: u32) -> Option<&'static str> {
        match (self, code) {
            (Self::Audio, AUDIO_RELEASE) => Some("AUDIO_RELEASE"),
            (Self::Camera, CAMERA_REMOVE) => Some("CAMERA_REMOVE"),
            (Self::Network, NET_RELEASE) => Some("NETWORK_RELEASE"),
            (Self::MediaRouter, ROUTER_UNREGISTER) => Some("ROUTER_UNREGISTER"),
            (Self::Content, CONTENT_UNREGISTER | CONTENT_SYNC_REMOVE) => Some("UNREGISTER"),
            (
                Self::Notification,
                NOTIFY_CREATE | NOTIFY_CHANNEL | NOTIFY_CHANNELS | NOTIFY_GROUPS
                | NOTIFY_GROUPS_EMPTY | NOTIFY_GROUPS_CREATE | NOTIFY_GROUP,
            ) => Some("CHANNEL"),
            _ => None,
        }
    }
    fn label(self) -> &'static str {
        match self {
            User => "USER",
            Accounts => "ACCOUNT",
            Profiles => "PROFILES",
            Restrictions => "RESTRICTIONS",
            UiMode => "UI_MODE",
            Roles => "ROLE",
            Text => "SPELL",
            Uri => "URI_GRANTS",
            Widgets => "WIDGET",
            Ops => "APP_OPS",
            Jobs => "JOB",
            Shortcuts => "SHORTCUT",
            Volumes => "STORAGE",
            StorageStats => "STORAGE_STATS",
            Audio => "AUDIO",
            AudioPolicy => "AUDIO_POLICY",
            WebView => "WEBVIEW",
            AudioFlinger => "AUDIO_FLINGER",
            MediaRouter => "MEDIA_ROUTER",
            Trust => "TRUST",
            Sensors => "SENSORS",
            Camera => "CAMERA",
            Location => "LOCATION",
            Battery | Properties => "BATTERY",
            Thermal => "THERMAL",
            Power => "POWER",
            Legacy => "LEGACY_PERMISSION",
            Statistics => "NETSTATS",
            Network => "CONNECTIVITY",
            Content => "CONTENT",
            Notification => "NOTIFICATION",
            Clipboard => "CLIPBOARD",
        }
    }
}
