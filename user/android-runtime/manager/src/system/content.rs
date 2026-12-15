//! Local ContentObserver subscriptions. Validate the whole batch against
//! installed authorities before delivering any changes.
use crate::package::{Package, authority, bit, bounded, check};
use bndr_binder::{codes::*, *};
use bndr_sm::android_content::{self, Key};
struct Listener {
    target: Handle,
    key: Key,
    descendants: bool,
}
struct Change {
    key: Key,
    at: i32,
    len: i32,
}
impl Change {
    fn read(p: &Parcel) -> Result<Self> {
        let at = p.pos();
        p.expect(1)?;
        check(matches!(p.int()?, 1 | 3))?;
        let len = 12 + ((bounded(p, 1, 1024)? + 4) & !3);
        let key = android_content::decode(&p.flat(at, len)?).ok_or(BAD_VALUE)?;
        p.seek(at + len)?;
        Ok(Self { key, at, len })
    }
    fn allowed(&self, pkg: &Package, write: bool) -> Result<bool> {
        let name = authority(&self.key)?;
        let data = pkg.data()?;
        Ok(!write && name == "settings"
            || name == "com.android.contacts"
                && data.catalog.grants.contacts & if write { 2 } else { 1 } != 0
            || data.providers.iter().any(|pr| pr.available(name)))
    }
}
pub struct Content {
    observer: Class,
    slots: Vec<Listener>,
}
impl Content {
    pub fn new() -> Result<Self> {
        Ok(Self {
            observer: Class::define(c"android.database.IContentObserver")?,
            slots: Vec::new(),
        })
    }
    fn observe(&mut self, pkg: &Package, add: bool, p: &Parcel, out: &mut Parcel) -> Result {
        let change = if add {
            let (Ok(item), Ok(descendants)) = (Change::read(p), bit(p)) else {
                return out.status(IllegalArgument);
            };
            if !item.allowed(pkg, false)? {
                return out.status(Security);
            }
            Some((item.key, descendants))
        } else {
            None
        };
        let Ok(target) = p.object() else {
            return out.status(Security);
        };
        if !target.remote()
            || add && (p.int() != Ok(0) || p.int() != Ok(pkg.id.target))
            || !p.end()
            || target.associate(self.observer).is_err()
        {
            return out.status(Security);
        }
        if let Some((key, descendants)) = change {
            if self.slots.len() >= 32 {
                return out.status(IllegalState);
            }
            self.slots.push(Listener {
                target,
                key,
                descendants,
            });
            println!("APK_CONTENT_REGISTER descendants={}", u8::from(descendants));
        } else {
            let n = self.slots.len();
            self.slots.retain(|s| s.target != target);
            println!("APK_CONTENT_UNREGISTER removed={}", n - self.slots.len());
        }
        out.success()
    }
    fn notify(&mut self, pkg: &Package, p: &Parcel, out: &mut Parcel) -> Result {
        let Ok(n) = bounded(p, 1, 16) else {
            return out.status(IllegalArgument);
        };
        let mut changes = Vec::new();
        for _ in 0..n {
            let Ok(change) = Change::read(p) else {
                return out.status(IllegalArgument);
            };
            if !change.allowed(pkg, true)? {
                return out.status(Security);
            }
            changes.push(change)
        }
        let (Ok(origin), Ok(echo), Ok(flags)) = (p.binder(), bit(p), p.int()) else {
            return out.status(IllegalArgument);
        };
        if origin.as_ref().is_some_and(|o| !o.remote())
            || echo && origin.is_none()
            || flags & !0x801f != 0
            || p.int() != Ok(0)
            || p.int() != Ok(pkg.id.target)
            || p.name().as_deref() != Ok(pkg.id.name.as_str())
            || !p.end()
        {
            return out.status(IllegalArgument);
        }
        let mut error = Success;
        let mut delivered = 0;
        self.slots.retain(|s| {
            let own = origin.as_ref() == Some(&s.target);
            if own && !echo {
                return true;
            }
            let matched = changes
                .iter()
                .filter(|v| s.key.receives(&v.key, s.descendants, flags & 2 != 0))
                .collect::<Vec<_>>();
            if matched.is_empty() {
                return true;
            }
            match s.target.oneway(OBSERVER_CHANGE, |msg| {
                msg.put_bool(own)?;
                msg.put_int(matched.len() as i32)?;
                for v in matched {
                    msg.append(p, v.at, v.len)?
                }
                msg.put_int(flags)?;
                msg.put_int(0)
            }) {
                Ok(()) => delivered += 1,
                Err(DEAD) => return false,
                Err(_) => error = IllegalState,
            }
            true
        });
        println!("APK_CONTENT_NOTIFY uris={n} delivered={delivered}");
        out.status(error)
    }
    pub fn query(&mut self, pkg: &Package, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        let grants = &pkg.data()?.catalog.grants;
        match code {
            CONTENT_MASTER_SYNC
            | CONTENT_MASTER_USER
            | CONTENT_ADAPTERS
            | CONTENT_ADAPTERS_USER
            | CONTENT_CURRENT_SYNCS
            | CONTENT_SYNCS_USER => {
                let user = matches!(
                    code,
                    CONTENT_MASTER_USER | CONTENT_ADAPTERS_USER | CONTENT_SYNCS_USER
                );
                let master = matches!(code, CONTENT_MASTER_SYNC | CONTENT_MASTER_USER);
                let current = matches!(code, CONTENT_CURRENT_SYNCS | CONTENT_SYNCS_USER);
                if user && p.int() != Ok(0)
                    || !p.end()
                    || master && !grants.sync_settings
                    || current && !grants.sync_stats
                {
                    return out.status(Security);
                }
                if master {
                    println!("APK_SYNC_MASTER enabled=0")
                }
                out.success()?;
                out.put_int(0)
            }
            CONTENT_SYNC_ADD | CONTENT_SYNC_REMOVE => {
                if !grants.sync_stats {
                    return out.status(Security);
                }
                if code == CONTENT_SYNC_ADD && p.int().is_err()
                    || !p.object().is_ok_and(|o| o.remote())
                    || !p.end()
                {
                    return out.status(IllegalArgument);
                }
                out.success()
            }
            CONTENT_REGISTER | CONTENT_UNREGISTER => {
                self.observe(pkg, code == CONTENT_REGISTER, p, out)
            }
            CONTENT_CHANGED => self.notify(pkg, p, out),
            _ => {
                eprintln!("APK_CONTENT_UNSUPPORTED code={code}");
                Err(UNKNOWN)
            }
        }
    }
}
