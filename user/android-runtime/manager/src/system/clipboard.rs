//! One session-local clip. Only foreground managers can read a paired
//! snapshot. Background changes coalesce until the next resume.
#[cfg(feature = "paired")]
use crate::kernel::clip;
use bndr_binder::{codes::*, *};
use bndr_sm::android_clip::{self, Layout};
struct Clip {
    body: Frame,
    layout: Layout,
}
fn identity(p: &Parcel, package: &str) -> bool {
    p.name().as_deref() == Ok(package)
        && p.optional().is_ok()
        && p.int() == Ok(0)
        && p.int() == Ok(0)
        && p.end()
}
pub struct Clipboard {
    listener: Class,
    listeners: Vec<Handle>,
    value: Option<Clip>,
    #[cfg(feature = "paired")]
    version: i32,
    #[cfg(feature = "paired")]
    cached: bool,
}
impl Clipboard {
    pub fn new() -> Result<Self> {
        Ok(Self {
            listener: Class::define(c"android.content.IOnPrimaryClipChangedListener")?,
            listeners: Vec::new(),
            value: None,
            #[cfg(feature = "paired")]
            version: 0,
            #[cfg(feature = "paired")]
            cached: false,
        })
    }
    fn listen(&mut self, pkg: &str, p: &Parcel, out: &mut Parcel, add: bool) -> Result {
        let Ok(b) = p.object() else {
            return out.status(Security);
        };
        if !b.remote() || !identity(p, pkg) || b.associate(self.listener).is_err() {
            return out.status(Security);
        }
        if let Some(index) = self.listeners.iter().position(|h| *h == b) {
            if !add {
                self.listeners.remove(index);
            }
        } else if add {
            if self.listeners.len() == 8 {
                return out.status(IllegalState);
            }
            self.listeners.push(b);
            #[cfg(feature = "paired")]
            if self.version == 0 {
                self.version = clip::version().unwrap_or(1).max(1);
                self.cached = false
            }
        }
        out.success()
    }
    fn notify(&mut self) {
        self.listeners
            .retain(|target| target.oneway(CLIP_CHANGED, |_| Ok(())) != Err(DEAD))
    }
    fn replace(&mut self, value: Option<Clip>) -> Result {
        #[cfg(feature = "paired")]
        {
            let bytes = if let Some(c) = &value {
                c.body.flat(0, c.layout.clip)?
            } else {
                Vec::new()
            };
            let version = clip::write(&bytes)?;
            if version <= 0 {
                return Err(FAILED);
            }
            self.version = version;
            self.cached = true;
        }
        let changed = value.is_some() || self.value.is_some();
        self.value = value;
        if changed {
            self.notify()
        }
        Ok(())
    }
    #[cfg(feature = "paired")]
    fn refresh(&mut self) -> Result {
        let version = clip::version()?;
        if version <= 0 {
            return Err(FAILED);
        }
        if self.cached && self.version == version {
            return Ok(());
        }
        let bytes = clip::read(version)?;
        let value = if bytes.is_empty() {
            None
        } else {
            let layout = android_clip::decode(&bytes)
                .filter(|c| c.clip as usize == bytes.len())
                .ok_or(BAD_VALUE)?;
            Some(Clip {
                body: Frame::from_flat(&bytes)?,
                layout,
            })
        };
        let changed = self.version != 0 && self.version != version;
        self.value = value;
        self.version = version;
        self.cached = true;
        if changed {
            self.notify()
        }
        Ok(())
    }
    pub fn resume(&mut self) {
        #[cfg(feature = "paired")]
        if self.version != 0
            && let Err(e) = self.refresh()
            && e != -libc::EACCES
        {
            eprintln!("APK_CLIP_REFRESH_FAILED")
        }
    }
    fn set(&mut self, pkg: &str, p: &Parcel, out: &mut Parcel) -> Result {
        let at = p.pos();
        let size = p.remaining();
        if !(1..=65536).contains(&size) {
            return out.status(IllegalArgument);
        }
        let Some(layout) = p.flat(at, size).ok().and_then(|v| android_clip::decode(&v)) else {
            return out.status(IllegalArgument);
        };
        p.seek(at + layout.clip)?;
        if !identity(p, pkg) {
            return out.status(Security);
        }
        let stamp = layout.description - 20;
        let timestamp = time::wall();
        if timestamp < 0 {
            return Err(FAILED);
        }
        let mut body = Frame::new()?;
        body.append(p, at, stamp)?;
        body.put_long(timestamp)?;
        body.put_int(0)?;
        body.put_int(2)?;
        body.append(p, at + stamp + 16, layout.clip - stamp - 16)?;
        if self.replace(Some(Clip { body, layout })).is_err() {
            return out.status(Security);
        }
        out.success()
    }
    pub fn query(&mut self, pkg: &str, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        match code {
            CLIP_ADD | CLIP_REMOVE => return self.listen(pkg, p, out, code == CLIP_ADD),
            CLIP_SET => return self.set(pkg, p, out),
            CLIP_CLEAR | CLIP_HAS | CLIP_TEXT | CLIP_GET | CLIP_DESCRIPTION if identity(p, pkg) => {
            }
            _ => return out.status(Security),
        }
        if code == CLIP_CLEAR {
            if self.replace(None).is_err() {
                return out.status(Security);
            }
            return out.success();
        }
        out.success()?;
        #[cfg(feature = "paired")]
        if self.refresh().is_err() {
            return out.put_int(0);
        }
        let Some(value) = &self.value else {
            return out.put_int(0);
        };
        match code {
            CLIP_HAS => out.put_int(1),
            CLIP_TEXT => out.put_int(value.layout.has_text.into()),
            CLIP_DESCRIPTION => out.append(&value.body, 0, value.layout.description),
            _ => out.copy(&value.body),
        }
    }
}
