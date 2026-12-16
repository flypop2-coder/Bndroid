//! Read the parser's bounded catalog into owned values. References between
//! records are checked indices or shared immutable objects, never offsets
//! into the parser's address space.
use super::*;

pub struct Named {
    pub name: String,
    pub info: Frame,
}
fn named(p: &Parcel, limit: i32) -> Result<Vec<Named>> {
    (0..bounded(p, 0, limit)?)
        .map(|_| {
            Ok(Named {
                name: p.name()?,
                info: item(p)?,
            })
        })
        .collect()
}
pub struct Component {
    pub name: String,
    pub state: Cell<i32>,
}
pub struct Widget {
    pub component: usize,
    pub keys: Vec<String>,
    pub selected: Cell<usize>,
}
pub struct LocalService {
    pub installed: usize,
    pub foreground_types: i32,
    pub filter: Filter,
}
pub struct Receiver {
    pub component: usize,
    pub info: Frame,
    pub filter: Filter,
    pub compatibility: Rc<Frame>,
}
pub struct Message {
    pub body: Frame,
    pub at: i32,
}
pub struct VirtualNetwork {
    pub network: Frame,
    pub info: Frame,
    pub capabilities: Frame,
    pub links: Frame,
    pub available: Message,
}
pub struct Network {
    pub track_default: i32,
    pub internet: Option<(i32, Frame, Message)>,
    pub request: Message,
    pub listeners: Vec<(Frame, Message)>,
    pub connection: Option<VirtualNetwork>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Kind {
    Activity,
    Service,
    Receiver,
    Provider,
}
pub enum Query {
    Explicit(Frame),
    Action(Box<Route>),
}
pub struct Route {
    pub query: Filter,
    pub launch: Filter,
    pub delivery: Filter,
}
pub struct Resolution {
    pub kind: Kind,
    pub component: usize,
    pub default: bool,
    pub query: Query,
    pub single: Option<Frame>,
    pub list: Frame,
}
pub struct Signer {
    pub raw: Vec<u8>,
    pub digest: Vec<u8>,
}
pub struct Grants {
    pub sync_settings: bool,
    pub sync_stats: bool,
    pub loopback: bool,
    pub notifications: bool,
    pub change_network: bool,
    pub detect_recording: bool,
    pub media: i32,
    pub contacts: i32,
    pub wake_lock: bool,
    pub foreground: bool,
    pub media_playback: bool,
}
pub struct WebView {
    pub package: Frame,
    pub application: Frame,
    pub descriptor: Frame,
    pub service: Frame,
    pub external: Frame,
    pub compatibility: Frame,
    pub request: Filter,
    pub delivery: Filter,
    pub components: Vec<String>,
}
pub struct Catalog {
    pub webview: Option<WebView>,
    pub storage: Frame,
    pub volume: Frame,
    pub battery: Frame,
    pub broadcast: [Filter; 2],
    pub empty_accounts: Frame,
    pub grants: Grants,
    pub contacts: Option<Frame>,
    pub components: Vec<Component>,
    pub widgets: Vec<Widget>,
    pub services: Vec<Named>,
    pub local: Vec<LocalService>,
    pub compatibility: Option<Frame>,
    pub receivers: Vec<Rc<Receiver>>,
    pub network: Option<Network>,
    pub resolutions: Vec<Resolution>,
    pub packages: Frame,
    pub applications: Frame,
    pub source: Frame,
    pub features: Frame,
    pub feature_versions: Vec<(String, i32)>,
    pub properties: std::collections::BTreeMap<(String, String), Frame>,
    pub signers: Vec<Signer>,
    pub permissions: Vec<Named>,
    pub runtime_permissions: Vec<usize>,
}

fn network_item(p: &Parcel) -> Result<Frame> {
    let frame = item(p)?;
    check(frame.size() <= 4096)?;
    frame.seek(0)?;
    frame.expect(1)?;
    Ok(frame)
}
impl Message {
    fn read(p: &Parcel) -> Result<Self> {
        let at = bounded(p, 4, 4092)?;
        let body = network_item(p)?;
        check(at % 4 == 0 && at <= body.size() - 4)?;
        body.seek(at)?;
        body.expect(1)?;
        Ok(Self { body, at })
    }
    pub fn encode(&self, id: i32) -> Result<Frame> {
        let mut msg = Frame::new()?;
        msg.append(&self.body, 0, self.at)?;
        msg.put_int(id)?;
        msg.append(&self.body, self.at + 4, self.body.size() - self.at - 4)?;
        Ok(msg)
    }
}
impl Network {
    fn read(p: &Parcel, screen: bool, grants: &Grants) -> Result<Self> {
        let track_default = bounded(p, 1, i32::MAX)?;
        let request = Message::read(p)?;
        let internet = grants
            .change_network
            .then(|| -> Result<_> {
                let kind = bounded(p, 1, i32::MAX)?;
                check(kind != track_default)?;
                Ok((kind, network_item(p)?, Message::read(p)?))
            })
            .transpose()?;
        let mut listeners = Vec::new();
        for _ in 0..bounded(p, 1, 8)? {
            listeners.push((network_item(p)?, Message::read(p)?));
        }
        let connection = match p.int()? {
            0 => None,
            100 if screen && grants.loopback && grants.contacts == 0 && grants.media == 0 => {
                p.expect(18)?;
                let network = network_item(p)?;
                network.expect(100)?;
                network.expect(0)?;
                network.finish()?;
                Some(VirtualNetwork {
                    network,
                    info: network_item(p)?,
                    capabilities: network_item(p)?,
                    links: network_item(p)?,
                    available: Message::read(p)?,
                })
            }
            _ => return Err(BAD_VALUE),
        };
        Ok(Self {
            track_default,
            internet,
            request,
            listeners,
            connection,
        })
    }
}
fn index(components: &[Component], name: &str) -> Result<usize> {
    components
        .iter()
        .position(|c| c.name == name)
        .ok_or(BAD_VALUE)
}
fn read_components(p: &Parcel) -> Result<Vec<Component>> {
    let mut components = Vec::new();
    for _ in 0..bounded(p, 1, installer::MAX_COMPONENTS)? {
        let name = p.name()?;
        check(index(&components, &name).is_err())?;
        components.push(Component {
            name,
            state: Cell::new(0),
        });
    }
    Ok(components)
}
fn widgets(p: &Parcel, components: &[Component], screen: bool) -> Result<Vec<Widget>> {
    let mut widgets = Vec::<Widget>::new();
    for _ in 0..bounded(p, 0, if screen { 64 } else { 0 })? {
        let component = index(components, &p.name()?)?;
        check(widgets.iter().all(|w| w.component != component))?;
        let mut keys = Vec::new();
        for k in 0..bounded(p, 1, 32)? {
            let name = p.name()?;
            check((k != 0 || name == "android.appwidget.provider") && !keys.contains(&name))?;
            keys.push(name);
        }
        widgets.push(Widget {
            component,
            keys,
            selected: Cell::new(0),
        })
    }
    Ok(widgets)
}
fn receivers(p: &Parcel, components: &[Component], screen: bool) -> Result<Vec<Rc<Receiver>>> {
    let count = bounded(p, 0, if screen { installer::MAX_RECEIVERS } else { 0 })?;
    let mut receivers = Vec::<Rc<Receiver>>::new();
    if count > 0 {
        let compatibility = Rc::new(item(p)?);
        for _ in 0..count {
            let component = index(components, &p.name()?)?;
            check(receivers.iter().all(|r| r.component != component))?;
            receivers.push(Rc::new(Receiver {
                component,
                info: item(p)?,
                filter: Filter::read(p)?,
                compatibility: compatibility.clone(),
            }))
        }
    }
    Ok(receivers)
}
fn resolutions(p: &Parcel, components: &[Component]) -> Result<Vec<Resolution>> {
    let mut routes = 0;
    let mut entries = Vec::new();
    for _ in 0..bounded(p, 1, installer::MAX_INLINE_COMPONENTS + 5 + 3 * 16 + 16)? {
        let raw = p.int()?;
        let kind = match raw {
            0 | 4 => Kind::Activity,
            1 => Kind::Service,
            2 => Kind::Receiver,
            3 => Kind::Provider,
            _ => return Err(BAD_VALUE),
        };
        let component = index(components, &p.name()?)?;
        let default = bit(p)?;
        let one = || {
            matches!(kind, Kind::Activity | Kind::Service)
                .then(|| item(p))
                .transpose()
        };
        let (query, single, list) = if raw == 4 {
            routes += 1;
            check(default && routes <= 16)?;
            let query = Filter::read(p)?;
            let single = one()?;
            let list = item(p)?;
            (
                Query::Action(Box::new(Route {
                    query,
                    launch: Filter::read(p)?,
                    delivery: Filter::read(p)?,
                })),
                single,
                list,
            )
        } else {
            (Query::Explicit(item(p)?), one()?, item(p)?)
        };
        entries.push(Resolution {
            kind,
            component,
            default,
            query,
            single,
            list,
        })
    }
    Ok(entries)
}
impl Catalog {
    pub fn read(p: &Parcel, screen: bool) -> Result<Self> {
        let (storage, volume, battery) = (item(p)?, item(p)?, item(p)?);
        let broadcast = [Filter::read(p)?, Filter::read(p)?];
        let empty_accounts = item(p)?;
        let mut grants = Grants {
            sync_settings: p.boolean()?,
            sync_stats: p.boolean()?,
            loopback: p.boolean()?,
            notifications: p.boolean()?,
            change_network: p.boolean()?,
            detect_recording: p.boolean()?,
            media: bounded(p, 0, 7)?,
            contacts: bounded(p, 0, 7)?,
            wake_lock: false,
            foreground: false,
            media_playback: false,
        };
        check(screen || (!grants.notifications && grants.media == 0 && grants.contacts == 0))?;
        check(grants.media & 4 == 0 || grants.media & 1 != 0)?;
        check(grants.contacts == 0 || grants.contacts & 1 != 0)?;
        let contacts = (grants.contacts != 0).then(|| item(p)).transpose()?;
        let components = read_components(p)?;
        let widgets = widgets(p, &components, screen)?;
        grants.wake_lock = p.boolean()?;
        grants.foreground = p.boolean()?;
        grants.media_playback = p.boolean()?;
        check(screen || (!grants.foreground && !grants.media_playback))?;
        let services = named(p, installer::MAX_SERVICES)?;
        let n = bounded(p, 0, if screen { services.len() as i32 } else { 0 })?;
        let compatibility = (n != 0).then(|| item(p)).transpose()?;
        let mut local = Vec::new();
        let mut previous = -1;
        for _ in 0..n {
            let i = bounded(p, previous + 1, services.len() as i32 - 1)?;
            local.push(LocalService {
                installed: i as usize,
                foreground_types: p.int()?,
                filter: Filter::read(p)?,
            });
            previous = i;
        }
        let receivers = receivers(p, &components, screen)?;
        let network = bit(p)?
            .then(|| Network::read(p, screen, &grants))
            .transpose()?;
        let resolutions = resolutions(p, &components)?;
        let (packages, applications, source, features) = (item(p)?, item(p)?, item(p)?, item(p)?);
        let mut feature_versions = Vec::new();
        for _ in 0..bounded(p, screen as i32, if screen { 16 } else { 0 })? {
            let name = p.name()?;
            check(name.len() < 128)?;
            feature_versions.push((name, bounded(p, 0, i32::MAX)?))
        }
        let webview = if bit(p)? {
            check(screen)?;
            Some(WebView {
                package: item(p)?,
                application: item(p)?,
                descriptor: item(p)?,
                service: item(p)?,
                external: item(p)?,
                compatibility: item(p)?,
                request: Filter::read(p)?,
                delivery: Filter::read(p)?,
                components: (0..bounded(p, 0, installer::MAX_COMPONENTS)?)
                    .map(|_| p.name())
                    .collect::<Result<Vec<_>>>()?,
            })
        } else {
            None
        };
        check(
            feature_versions
                .iter()
                .any(|(k, _)| k == "android.software.webview")
                == webview.is_some(),
        )?;
        let mut properties = std::collections::BTreeMap::new();
        for _ in 0..bounded(p, 0, installer::MAX_PROPERTIES)? {
            let key = (p.name()?, p.optional()?.ok_or(BAD_VALUE)?);
            check(properties.insert(key, item(p)?).is_none())?;
        }
        let mut signers = Vec::new();
        for _ in 0..bounded(p, 1, 16)? {
            let raw = p.bytes(16384)?.filter(|v| !v.is_empty()).ok_or(BAD_VALUE)?;
            let digest = p.bytes(32)?.filter(|v| v.len() == 32).ok_or(BAD_VALUE)?;
            signers.push(Signer { raw, digest })
        }
        let count = bounded(p, 0, installer::MAX_PERMISSIONS)? as usize;
        let mut permissions = Vec::with_capacity(count);
        let mut runtime_permissions = Vec::new();
        for i in 0..count {
            let name = p.name()?;
            let info = item(p)?;
            if bit(p)? {
                check(name.starts_with("android.permission."))?;
                runtime_permissions.push(i);
            }
            permissions.push(Named { name, info });
        }
        Ok(Self {
            storage,
            volume,
            battery,
            broadcast,
            empty_accounts,
            grants,
            contacts,
            components,
            widgets,
            services,
            local,
            compatibility,
            receivers,
            network,
            resolutions,
            packages,
            applications,
            source,
            features,
            feature_versions,
            webview,
            properties,
            signers,
            permissions,
            runtime_permissions,
        })
    }
    pub fn component(&self, name: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.name == name)
    }
    pub fn disabled(&self, name: &str) -> bool {
        self.component(name).is_some_and(|c| c.state.get() == 2)
    }
    pub(super) fn service<'a>(
        &self,
        package: &str,
        p: &Parcel,
        stopping: bool,
        mut candidates: impl Iterator<Item = (usize, &'a Filter)>,
    ) -> Result<(usize, Frame)> {
        let (name, _) = super::intents::component_hint(p, package)?;
        check(stopping || !self.disabled(&name))?;
        let (target, filter) = candidates
            .find(|(index, _)| self.services[*index].name == name)
            .ok_or(BAD_VALUE)?;
        Ok((target, filter.result_intent(p)?))
    }
}

impl Package {
    pub fn local_service(&self, p: &Parcel, stopping: bool) -> Result<(usize, Frame)> {
        let catalog = &self.data()?.catalog;
        catalog.service(
            &self.id.name,
            p,
            stopping,
            catalog
                .local
                .iter()
                .map(|item| (item.installed, &item.filter)),
        )
    }
}
