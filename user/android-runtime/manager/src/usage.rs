//! Per-client NetworkStats sessions. The only routed network, when
//! configured, is the test transport bntcp0. Never report it as Wi-Fi
//! or mobile data, and never query a different application's traffic.
use crate::{
    endpoints::{Factory, Route, State},
    kernel,
    package::{bit, bounded, check},
};
use bndr_binder::{codes::*, *};

pub struct Usage {
    factory: Factory,
    active: Vec<Handle>,
    started: i64,
}

#[derive(Default)]
struct Sample {
    start: i64,
    until: i64,
    bytes: [i64; 2],
}
impl Sample {
    fn exists(&self) -> bool {
        self.bytes != [0, 0]
    }
    fn summary(&self, out: &mut Parcel, uid: i32) -> Result {
        out.success()?;
        out.put_int(1)?;
        out.put_long(self.until.saturating_sub(self.start).max(0))?;
        let count = i32::from(self.exists());
        out.put_int(count)?;
        out.put_int(count)?;
        // Interface, uid, set, tag, metered, roaming, default network.
        out.put_int(count)?;
        if self.exists() {
            out.put_string(None)?;
        }
        for item in [uid, -1, 0, -1, -1, -1] {
            out.put_int(count)?;
            if self.exists() {
                out.put_int(item)?;
            }
        }
        for item in [self.bytes[0], 0, self.bytes[1], 0, 0] {
            out.put_int(count)?;
            if self.exists() {
                out.put_long(item)?;
            }
        }
        Ok(())
    }
    fn history(&self, out: &mut Parcel) -> Result {
        out.success()?;
        out.put_int(1)?;
        out.put_long(self.until.saturating_sub(self.start).max(1))?;
        for value in [self.start, 0, self.bytes[0], 0, self.bytes[1], 0, 0] {
            out.put_int(i32::from(self.exists()))?;
            if self.exists() {
                out.put_long(value)?;
            }
        }
        out.put_long(self.bytes[0].saturating_add(self.bytes[1]))
    }
}

fn test_transport(p: &Parcel) -> Result<bool> {
    p.expect(1)?;
    let rule = p.int()?;
    let subscribers = bounded(p, -1, 64)?;
    for _ in 0..subscribers {
        p.read_string(256)?;
    }
    let names = bounded(p, -1, 64)?;
    let mut iface = names <= 0;
    for _ in 0..names {
        iface |= p.read_string(512)?.as_deref() == Some("bntcp0");
    }
    let metered = bounded(p, -1, 1)?;
    let roaming = bounded(p, -1, 1)?;
    let default = bounded(p, -1, 1)?;
    let radio = p.int()?;
    let managed = p.int()?;
    Ok(rule == 11
        && subscribers <= 0
        && iface
        && metered != 0
        && roaming != 1
        && default != 0
        && radio == -1
        && matches!(managed, -1 | 0))
}

impl Usage {
    pub fn new(state: &State, api: Platform) -> Result<Self> {
        Ok(Self {
            factory: Factory::new(
                state,
                api,
                c"android.net.INetworkStatsSession",
                Route::Usage,
            )?,
            active: Vec::new(),
            started: time::wall(),
        })
    }
    pub fn open(&mut self, package: &str, p: &Parcel, out: &mut Parcel) -> Result {
        let flags = p.int()?;
        if flags & !7 != 0 || p.name()? != package {
            return out.status(Security);
        }
        p.finish()?;
        if self.active.len() >= 16 {
            return out.status(IllegalState);
        }
        let token = self.factory.open()?;
        out.success()?;
        out.put_binder(Some(&token))?;
        self.active.push(token);
        println!("APK_NETSTATS_OPEN live={}", self.active.len());
        Ok(())
    }
    pub fn query(&mut self, id: u64, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        let Some(at) = self.active.iter().position(|h| h.id() == id) else {
            return out.status(IllegalState);
        };
        let uid = calling_uid() as i32;
        match code {
            USAGE_CLOSE => {
                p.finish()?;
                self.active.swap_remove(at);
                return out.success();
            }
            USAGE_UIDS => {
                p.finish()?;
                let present = kernel::traffic()? != [0, 0];
                out.success()?;
                out.put_int(i32::from(present))?;
                if present {
                    out.put_int(uid)?;
                }
                return Ok(());
            }
            USAGE_DEVICE
            | USAGE_NETWORK
            | USAGE_ALL
            | USAGE_TAGGED
            | USAGE_HISTORY
            | USAGE_HIST_INTERVAL
            | USAGE_HIST_UID
            | USAGE_HIST_UID_INTERVAL => (),
            _ => return Err(UNKNOWN),
        }
        let mut matches = test_transport(p)?;
        let by_uid = matches!(code, USAGE_HIST_UID | USAGE_HIST_UID_INTERVAL);
        let history = by_uid || matches!(code, USAGE_HISTORY | USAGE_HIST_INTERVAL);
        if by_uid {
            if p.int()? != uid {
                return out.status(Security);
            }
            let set = p.int()?;
            let tag = p.int()?;
            matches &= set == -1 && tag == 0;
        }
        if history {
            p.int()?;
        }
        let (from, until) = if matches!(code, USAGE_HISTORY | USAGE_HIST_UID) {
            (i64::MIN, i64::MAX)
        } else {
            (p.long()?, p.long()?)
        };
        if code == USAGE_ALL {
            bit(p)?;
        }
        p.finish()?;
        check(from <= until)?;
        // The counters are cumulative for this boot. Do not attribute
        // them to a shorter interval or invent a past traffic history.
        let now = time::wall();
        let bytes = if matches && code != USAGE_TAGGED && from <= self.started && until >= now {
            kernel::traffic()?
        } else {
            [0, 0]
        };
        let sample = Sample {
            start: self.started,
            until: now,
            bytes,
        };
        if history {
            sample.history(out)
        } else {
            sample.summary(out, if code == USAGE_ALL { uid } else { -1 })
        }
    }
}
