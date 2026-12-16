//! Session event sources share one poll timeout. Deadlines retain the
//! original Android time domain until converted to a relative delay.
mod alarms;
mod receivers;
mod senders;
use crate::package::Package;
use alarms::Alarms;
use bndr_binder::*;
pub(crate) use receivers::Receivers;
use senders::Senders;
#[derive(Clone, Copy)]
struct Clocks {
    wall: i64,
    elapsed: i64,
}
#[derive(Clone, Copy)]
struct Deadline {
    time: i64,
    elapsed: bool,
}
impl Deadline {
    fn delay(self, now: Clocks) -> i64 {
        self.time - if self.elapsed { now.elapsed } else { now.wall }
    }
}
pub struct Events {
    pub receivers: Receivers,
    pub senders: Senders,
    pub alarms: Alarms,
}
impl Events {
    pub fn new() -> Result<Self> {
        Ok(Self {
            receivers: Receivers::default(),
            senders: Senders::new()?,
            alarms: Alarms::new()?,
        })
    }
    pub fn timeout(&mut self, pkg: &Package, app: &Handle, completion: &Handle) -> i32 {
        let clocks = Clocks {
            wall: time::wall(),
            elapsed: time::elapsed(),
        };
        if clocks.wall < 0 || !(0..=i64::MAX - 60000).contains(&clocks.elapsed) {
            return -1;
        }
        [
            self.receivers.tick(pkg, app, clocks.wall),
            self.alarms.due(completion, clocks),
            self.senders.due(&self.receivers, pkg, app, clocks),
        ]
        .into_iter()
        .flatten()
        .min()
        .map_or(-1, |n| n.clamp(0, i32::MAX as i64) as i32)
    }
}
