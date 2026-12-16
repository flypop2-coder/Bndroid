//! Catalog handoff is atomic. The launch permit is immutable and no live
//! object is published while the parser is still sending parts.
mod activities;
mod catalog;
mod info;
mod intents;
mod permissions;
mod providers;
mod queries;
mod templates;
mod workers;
pub(crate) use activities::{Target, Targets};
use bndr_binder::{codes::*, *};
pub(crate) use catalog::*;
pub(crate) use intents::{BroadcastRoute, Call, authority};
use std::{cell::Cell, rc::Rc};
pub(crate) use templates::*;
pub use workers::WorkerCatalog;

use bndr_abi::android::installer::{self, PART, VERSION};

pub struct Identity {
    pub name: String,
    pub launcher: String,
    pub digest: String,
    pub target: i32,
    pub version: i64,
    pub activity: bool,
    pub screen: bool,
    pub splits: Frame,
}

pub struct Package {
    pub id: Identity,
    pending: Option<Pending>,
    pub installed: Option<Installed>,
}
struct Pending {
    pid: u32,
    total: i32,
    parts: u8,
    data: Frame,
}

pub struct Installed {
    pub application: Frame,
    info: info::PackageInfo,
    pub activity: Frame,
    pub catalog: Catalog,
    pub tick: Frame,
    pub providers: Vec<Provider>,
    pub published: Cell<bool>,
    bind: Option<Frame>,
    pub renderer_bind: Option<Frame>,
    pub workers: WorkerCatalog,
    pub preview: Option<Preview>,
    pub display: Option<Display>,
    pub tasks: Option<Tasks>,
}
pub struct Provider {
    active: Cell<bool>,
    pub component: String,
    pub authorities: String,
    pub info: Frame,
}
impl Provider {
    pub fn available(&self, authority: &str) -> bool {
        self.active.get() && self.has(authority)
    }
    pub fn has(&self, authority: &str) -> bool {
        !authority.is_empty() && self.authorities.split(';').any(|a| a == authority)
    }
}
pub struct Display {
    pub config: Frame,
    pub info: Frame,
    pub insets: Frame,
    pub size: Frame,
    pub stable: Frame,
    pub settings: Frame,
    pub scale: Frame,
    pub launch: Option<Frame>,
}
pub struct Preview {
    pub instrumentation: Frame,
    pub arguments: Frame,
    pub keyboard: Frame,
    pub touch: Frame,
    pub keys: Vec<i32>,
    pub pause: Option<Frame>,
    pub stop: Option<Frame>,
    pub destroy: Option<Frame>,
}

pub fn check(ok: bool) -> Result {
    if ok { Ok(()) } else { Err(BAD_VALUE) }
}
pub fn bounded(p: &Parcel, min: i32, max: i32) -> Result<i32> {
    let n = p.int()?;
    check((min..=max).contains(&n))?;
    Ok(n)
}
pub fn bit(p: &Parcel) -> Result<bool> {
    Ok(bounded(p, 0, 1)? != 0)
}
pub fn item(p: &Parcel) -> Result<Frame> {
    let len = bounded(p, 4, 262144)?;
    check(len & 3 == 0)?;
    p.take_slice(len)
}
pub fn matching(input: &Parcel, expected: &Parcel) -> Result {
    let n = expected.size();
    let at = input.pos();
    check(n > 4 && input.flat(at, n)? == expected.flat(0, n)?)?;
    input.seek(at + n)
}
pub fn application(input: &Parcel, thread: &Handle) -> Result {
    if input.object()? != *thread {
        Err(PERMISSION_DENIED)
    } else {
        Ok(())
    }
}
pub fn replay(frame: &Parcel, thread: &Handle) -> Result {
    thread.oneway(APPLICATION_TRANSACTION, |p| p.copy(frame))
}
pub fn schedule(frame: &mut Option<Frame>, thread: &Handle) -> Result {
    replay(frame.as_deref().ok_or(BAD_VALUE)?, thread)?;
    *frame = None;
    Ok(())
}
impl Identity {
    pub fn new(args: &[String]) -> Result<Self> {
        if !matches!(args.len(), 5 | 6)
            || args.len() == 6 && !matches!(args[5].as_str(), "--activity" | "--screen")
        {
            return Err(BAD_VALUE);
        }
        let target = args[3].parse::<i32>().map_err(|_| BAD_VALUE)?;
        let version = args[4].parse::<i64>().map_err(|_| BAD_VALUE)?;
        check(
            target > 0
                && version >= 0
                && args[2].len() == 64
                && args[2].bytes().all(|c| c.is_ascii_hexdigit()),
        )?;
        let bytes = std::fs::read("/system/etc/bndroid-splits.bin").map_err(|_| BAD_VALUE)?;
        check((4..65536).contains(&bytes.len()) && bytes.len() % 4 == 0)?;
        Ok(Self {
            name: args[0].clone(),
            launcher: args[1].clone(),
            digest: args[2].clone(),
            target,
            version,
            activity: args.len() == 6,
            screen: args.get(5).is_some_and(|a| a == "--screen"),
            splits: Frame::from_flat(&bytes)?,
        })
    }
}

impl Package {
    pub fn new(id: Identity) -> Self {
        Self {
            id,
            pending: None,
            installed: None,
        }
    }
    pub fn data(&self) -> Result<&Installed> {
        self.installed.as_ref().ok_or(INVALID_OPERATION)
    }
    pub fn data_mut(&mut self) -> Result<&mut Installed> {
        self.installed.as_mut().ok_or(INVALID_OPERATION)
    }
    pub fn bind_ready(&self) -> bool {
        self.installed
            .as_ref()
            .is_some_and(|data| data.bind.is_some())
    }
    fn part(&mut self, pid: u32, p: &Parcel) -> Result<Option<Frame>> {
        p.expect(VERSION)?;
        let total = bounded(p, 4, installer::MAX_INSTALL)?;
        let offset = bounded(p, 0, total - 1)?;
        let len = p.remaining();
        check(
            (1..=PART).contains(&len) && len <= total - offset && (total | offset | len) & 3 == 0,
        )?;
        let mut pending = match self.pending.take() {
            Some(x) => x,
            None => {
                check(offset == 0)?;
                Pending {
                    pid,
                    total,
                    parts: 0,
                    data: Frame::new()?,
                }
            }
        };
        check(
            pending.pid == pid
                && pending.total == total
                && pending.parts < installer::MAX_PARTS
                && pending.data.size() == offset,
        )?;
        pending.data.append(p, p.pos(), len)?;
        check(pending.data.size() == offset + len)?;
        pending.parts += 1;
        if pending.data.size() < total {
            self.pending = Some(pending);
            return Ok(None);
        }
        pending.data.seek(0)?;
        println!(
            "APK_PACKAGE_ASSEMBLED pid={pid} parts={} bytes={total}",
            pending.parts
        );
        Ok(Some(pending.data))
    }
    pub fn publish(
        &mut self,
        pid: u32,
        uid: u32,
        initial: bool,
        multipart: bool,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        if !initial || self.installed.is_some() || (!multipart && self.pending.is_some()) {
            self.pending = None;
            return out.status(IllegalState);
        }
        let complete;
        let source = if multipart {
            complete = match self.part(pid, p) {
                Ok(Some(frame)) => frame,
                Ok(None) => return out.success(),
                Err(_) => {
                    self.pending = None;
                    return out.status(IllegalArgument);
                }
            };
            &*complete
        } else {
            p
        };
        let id = &self.id;
        let installed = match Installed::read(id, uid, source) {
            Ok(data) => data,
            Err(_) => {
                eprintln!(
                    "APK_CATALOG_REJECTED at={} size={}",
                    source.pos(),
                    source.size()
                );
                return out.status(IllegalArgument);
            }
        };
        println!(
            "APK_REGISTERED pid={pid} package={} launcher={} target={} version={} uid={uid} sha256={} providers={}",
            id.name,
            id.launcher,
            id.target,
            id.version,
            id.digest,
            installed.providers.len()
        );
        self.installed = Some(installed);
        out.success()
    }
}
impl Installed {
    fn read(id: &Identity, uid: u32, p: &Parcel) -> Result<Self> {
        p.expect(VERSION)?;
        check(p.name()? == id.name && p.name()? == id.launcher && p.name()? == id.digest)?;
        p.expect(uid as i32)?;
        p.expect(id.target)?;
        check(p.long()? == id.version)?;
        let application = item(p)?;
        let info = info::PackageInfo::read(p)?;
        let activity = item(p)?;
        let catalog = Catalog::read(p, id.screen)?;
        let tick = item(p)?;
        let mut providers = Vec::new();
        for _ in 0..bounded(p, 0, installer::MAX_PROVIDERS)? {
            providers.push(Provider {
                active: Cell::new(false),
                component: p.name()?,
                authorities: p.name()?,
                info: item(p)?,
            });
        }
        let bind = Some(item(p)?);
        let renderer_bind = catalog.webview.as_ref().map(|_| item(p)).transpose()?;
        let workers = WorkerCatalog::read(p, id, &catalog)?;
        let mut preview = if id.screen {
            let (instrumentation, arguments, keyboard, touch) =
                (item(p)?, item(p)?, item(p)?, item(p)?);
            let mut keys = Vec::new();
            for _ in 0..bounded(p, 1, 128)? {
                keys.push(bounded(p, keys.last().copied().unwrap_or(0) + 1, 511)?)
            }
            Some(Preview {
                instrumentation,
                arguments,
                keyboard,
                touch,
                keys,
                pause: None,
                stop: None,
                destroy: None,
            })
        } else {
            None
        };
        let display = if id.activity {
            Some(Display {
                config: item(p)?,
                info: item(p)?,
                insets: item(p)?,
                size: item(p)?,
                stable: item(p)?,
                settings: item(p)?,
                scale: item(p)?,
                launch: Some(item(p)?),
            })
        } else {
            None
        };
        let tasks = if let Some(screen) = &mut preview {
            screen.pause = Some(item(p)?);
            screen.stop = Some(item(p)?);
            screen.destroy = Some(item(p)?);
            Some(Tasks::read(p, &catalog, id)?)
        } else {
            None
        };
        p.finish()?;
        Ok(Self {
            application,
            info,
            activity,
            catalog,
            tick,
            providers,
            published: Cell::new(false),
            bind,
            renderer_bind,
            workers,
            preview,
            display,
            tasks,
        })
    }
    pub fn display(&self) -> Result<&Display> {
        self.display.as_ref().ok_or(INVALID_OPERATION)
    }
    pub fn preview(&self) -> Result<&Preview> {
        self.preview.as_ref().ok_or(INVALID_OPERATION)
    }
    pub fn tasks(&self) -> Result<&Tasks> {
        self.tasks.as_ref().ok_or(INVALID_OPERATION)
    }
    pub fn bind(&mut self, thread: &Handle, elapsed: i64, uptime: i64) -> Result {
        let bind = self.bind.as_ref().ok_or(BAD_VALUE)?;
        thread.oneway(APPLICATION_BIND, |p| {
            p.copy(bind)?;
            p.put_long(elapsed)?;
            p.put_long(uptime)
        })?;
        self.bind = None;
        Ok(())
    }
    pub fn launch(&mut self, thread: &Handle) -> Result {
        schedule(&mut self.display.as_mut().ok_or(BAD_VALUE)?.launch, thread)
    }
}
