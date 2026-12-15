//! Passive Android connectivity information. A registration can never
//! enable a route. Network and statistics reads use separate interfaces.
use super::*;
use crate::{
    kernel,
    package::{Network, matching},
};

pub fn statistics(Query { code, p, out, .. }: Query<'_>) -> Result {
    match code {
        STATS_CONFIG | STATS_TOTAL | STATS_MOBILE => (),
        STATS_UID => {
            if p.int()? != calling_uid() as i32 {
                return out.status(Security);
            }
        }
        STATS_IFACE => {
            p.name()?;
        }
        _ => return Err(UNKNOWN),
    }
    p.finish()?;
    if matches!(code, STATS_MOBILE | STATS_IFACE) {
        return answer(out, 0);
    }
    answer(out, 1)?;
    if code == STATS_CONFIG {
        out.put_int(16)?;
        out.put_bool(false)?;
        out.put_int(0)?;
        return out.put_int(0);
    }
    let bytes = kernel::traffic()?;
    out.put_int(36)?;
    for n in bytes {
        out.put_long(n)?;
        out.put_long(if n == 0 { 0 } else { -1 })?
    }
    Ok(())
}
struct Tracker {
    _callback: Handle,
    _owner: Handle,
    request: Vec<u8>,
    id: i32,
}
pub struct Connectivity {
    messenger: Class,
    trackers: Vec<Tracker>,
    last_id: i32,
}
impl Connectivity {
    pub fn new() -> Result<Self> {
        Ok(Self {
            messenger: Class::define(c"android.os.IMessenger")?,
            trackers: Vec::new(),
            last_id: 0,
        })
    }
    fn read(&self, network: &Network, pkg: &Package, p: &Parcel) -> Result<(Handle, Handle, bool)> {
        let uid = p.int()?;
        check(uid == -1 || uid == calling_uid() as i32)?;
        let at = p.pos();
        let internet = p.boolean()?;
        if internet {
            let (kind, caps, _) = network.internet.as_ref().ok_or(PERMISSION_DENIED)?;
            p.seek(at)?;
            matching(p, caps)?;
            p.expect(*kind)?;
        } else {
            p.expect(network.track_default)?;
        }
        p.expect(1)?;
        let callback = p.object()?;
        p.expect(0)?;
        let owned = p.object()?;
        check(callback.remote() && owned.remote())?;
        p.expect(-1)?;
        bit(p)?;
        check(owner(p, pkg))?;
        p.optional()?;
        p.int()?;
        p.finish()?;
        if !internet && network.connection.is_some() {
            callback.associate(self.messenger)?
        }
        Ok((callback, owned, internet))
    }
    fn track(&mut self, network: &Network, pkg: &Package, p: &Parcel, out: &mut Parcel) -> Result {
        let (callback, owned, internet) = match self.read(network, pkg, p) {
            Ok(registration) => registration,
            Err(PERMISSION_DENIED) => return out.status(Security),
            Err(_) => return out.status(IllegalArgument),
        };
        if self.trackers.len() >= 16 || self.last_id == i32::MAX {
            return out.status(IllegalState);
        }
        self.last_id += 1;
        let id = self.last_id;
        // A private route never satisfies NET_CAPABILITY_INTERNET. Retain
        // the callback for unregister without advertising a public network.
        let (message, link) = if internet {
            (&network.internet.as_ref().ok_or(BAD_VALUE)?.2, None)
        } else {
            (&network.request, network.connection.as_ref())
        };
        let message = message.encode(id)?;
        let request = message.flat(0, message.size())?;
        out.success()?;
        out.copy(&message)?;
        if let Some(link) = link {
            let available = link.available.encode(id)?;
            callback.oneway(MESSENGER_SEND, |msg| msg.copy(&available))?;
        }
        self.trackers.push(Tracker {
            _callback: callback,
            _owner: owned,
            request,
            id,
        });
        println!("APK_NETWORK_TRACK id={id} uid={}", calling_uid());
        if internet {
            println!("APK_NETWORK_REQUEST id={id} internet=1 available=0")
        }
        if link.is_some() {
            println!(
                "APK_NETWORK_AVAILABLE id={id} network=100 uid={}",
                calling_uid()
            )
        }
        Ok(())
    }
    fn release(&mut self, p: &Parcel, out: &mut Parcel) -> Result {
        check((4..=4096).contains(&p.remaining()))?;
        let Ok(bytes) = p.flat(p.pos(), p.remaining()) else {
            return out.status(IllegalArgument);
        };
        let Some(i) = self.trackers.iter().position(|t| t.request == bytes) else {
            return out.status(IllegalArgument);
        };
        let tracker = self.trackers.remove(i);
        println!(
            "APK_NETWORK_RELEASE id={} uid={}",
            tracker.id,
            calling_uid()
        );
        out.success()
    }
    pub fn query(&mut self, Query { code, p, out, pkg }: Query<'_>) -> Result {
        if code == NET_FEATURES {
            p.finish()?;
            out.success()?;
            return out.put_long(0);
        }
        let network = pkg.data()?.catalog.network.as_ref();
        if network.is_none() && !matches!(code, NET_PROXY | NET_GLOBAL_PROXY) {
            return out.status(Security);
        }
        let link = network.and_then(|n| n.connection.as_ref());
        let mut result = 0;
        let item = match code {
            NET_REQUEST => return self.track(network.ok_or(BAD_VALUE)?, pkg, p, out),
            NET_RELEASE => return self.release(p, out),
            NET_ACTIVE | NET_ALL => link.map(|n| &n.network),
            NET_INFO | NET_ALL_INFO => link.map(|n| &n.info),
            NET_ACTIVE_LINK => link.map(|n| &n.links),
            NET_GLOBAL_PROXY => None,
            NET_RESTRICTION | NET_METERED => {
                result = 1;
                None
            }
            NET_TYPE | NET_TYPE_INFO | NET_TYPE_LINK | NET_SUPPORTED => {
                let kind = p.int()?;
                if kind == 18
                    && let Some(n) = link
                {
                    match code {
                        NET_TYPE => Some(&n.network),
                        NET_TYPE_INFO => Some(&n.info),
                        NET_SUPPORTED => {
                            result = 1;
                            None
                        }
                        _ => Some(&n.links),
                    }
                } else {
                    None
                }
            }
            NET_UID_INFO | NET_CAPABILITIES | NET_LINK | NET_PROXY => {
                let id = if bit(p)? {
                    let id = p.int()?;
                    p.expect(0)?;
                    Some(id)
                } else {
                    None
                };
                if code == NET_CAPABILITIES {
                    check(owner(p, pkg))?;
                    p.optional()?;
                }
                if code == NET_UID_INFO && (p.int() != Ok(calling_uid() as i32) || p.int() != Ok(0))
                {
                    return out.status(Security);
                }
                if id == Some(100)
                    && let Some(n) = link
                {
                    match code {
                        NET_UID_INFO => Some(&n.info),
                        NET_CAPABILITIES => Some(&n.capabilities),
                        NET_LINK => Some(&n.links),
                        _ => None,
                    }
                } else {
                    None
                }
            }
            _ => return Err(UNKNOWN),
        };
        p.finish()?;
        let Some(item) = item else {
            return answer(out, result);
        };
        out.success()?;
        if matches!(code, NET_ALL | NET_ALL_INFO) {
            out.put_int(1)?
        }
        out.copy(item)
    }
}
