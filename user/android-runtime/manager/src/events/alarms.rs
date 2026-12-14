//! One-shot alarms for an admitted process. A listener cannot be reused
//! until its outstanding completion has arrived or timed out.
use super::{Clocks, Deadline, Senders};
use crate::package::{bit, bounded};
use bndr_binder::{codes::*, *};
struct Alarm {
    target: Handle,
    deadline: Deadline,
    firing: bool,
}
pub struct Alarms {
    listener: Class,
    slots: Vec<Alarm>,
}
impl Alarms {
    pub fn new() -> Result<Self> {
        Ok(Self {
            listener: Class::define(c"android.app.IAlarmListener")?,
            slots: Vec::new(),
        })
    }
    fn cancel(&mut self, p: &Parcel, out: &mut Parcel, completion: bool) -> Result {
        let Ok(target) = p.object() else {
            return out.status(IllegalArgument);
        };
        if !target.remote() || !p.end() {
            return out.status(IllegalArgument);
        }
        if let Some(i) = self
            .slots
            .iter()
            .position(|s| s.firing == completion && s.target == target)
        {
            self.slots.remove(i);
            println!(
                "APK_ALARM_{} live={}",
                if completion { "COMPLETE" } else { "CANCEL" },
                self.slots.len()
            )
        } else if completion {
            return out.status(IllegalState);
        }
        out.success()
    }
    fn schedule(&mut self, senders: &mut Senders, p: &Parcel, out: &mut Parcel) -> Result {
        let (Ok(kind), Ok(trigger @ 0..), Ok(window @ -1..), Ok(0), Ok(0), Ok(pending)) = (
            bounded(p, 0, 3),
            p.long(),
            p.long(),
            p.long(),
            p.int(),
            bit(p),
        ) else {
            return out.status(Unsupported);
        };
        if pending {
            if window == 0 {
                return out.status(Security);
            }
            return senders.alarm(p, out, kind, trigger);
        }
        let Ok(target) = p.object() else {
            return out.status(Unsupported);
        };
        if !target.remote()
            || p.optional().is_err()
            || p.int() != Ok(0)
            || p.int() != Ok(0)
            || !p.end()
            || target.associate(self.listener).is_err()
        {
            return out.status(Unsupported);
        }
        let slot = self
            .slots
            .iter()
            .position(|a| !a.firing && a.target == target);
        let elapsed = kind >= 2;
        let entry = Alarm {
            target,
            firing: false,
            deadline: Deadline {
                time: trigger,
                elapsed,
            },
        };
        if let Some(i) = slot {
            self.slots[i] = entry
        } else if self.slots.len() < 32 {
            self.slots.push(entry)
        } else {
            return out.status(IllegalState);
        }
        println!(
            "APK_ALARM_SET elapsed={} live={}",
            u8::from(elapsed),
            self.slots.len()
        );
        out.success()
    }
    pub fn query(
        &mut self,
        senders: &mut Senders,
        pkg: &str,
        completion: bool,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        if completion {
            return if code == ALARM_COMPLETE {
                self.cancel(p, out, true)
            } else {
                Err(UNKNOWN)
            };
        }
        match code {
            ALARM_REMOVE => {
                return match bit(p) {
                    Ok(true) => senders.alarm(p, out, -1, 0),
                    Ok(false) => self.cancel(p, out, false),
                    Err(_) => out.status(IllegalArgument),
                };
            }
            ALARM_SET | ALARM_REMOVE_ALL | ALARM_CAN_EXACT | ALARM_HAS_EXACT => {
                if p.name().as_deref() != Ok(pkg) {
                    return out.status(Security);
                }
                if code == ALARM_SET {
                    return self.schedule(senders, p, out);
                }
                if code == ALARM_HAS_EXACT && p.int() != Ok(0) {
                    return out.status(Security);
                }
            }
            ALARM_NEXT => {
                if p.int() != Ok(0) {
                    return out.status(Security);
                }
            }
            ALARM_WAKE | ALARM_CONFIG => (),
            ALARM_SET_TIME | ALARM_SET_ZONE => return out.status(Security),
            _ => {
                eprintln!("APK_ALARM_UNSUPPORTED code={code}");
                return Err(UNKNOWN);
            }
        }
        if !p.end() {
            return out.status(IllegalArgument);
        }
        out.success()?;
        match code {
            ALARM_REMOVE_ALL => {
                senders.unschedule_all();
                self.slots.retain(|a| a.firing);
                Ok(())
            }
            ALARM_WAKE => out.put_long(i64::MAX),
            _ => out.put_int(0),
        }
    }
    pub(super) fn due(&mut self, completion: &Handle, clocks: Clocks) -> Option<i64> {
        let mut wait = None;
        let mut i = 0;
        while i < self.slots.len() {
            let entry = &self.slots[i];
            let mut delay = entry.deadline.delay(clocks);
            if delay <= 0 {
                if entry.firing {
                    eprintln!("APK_ALARM_COMPLETION_TIMEOUT");
                    self.slots.remove(i);
                    continue;
                }
                if self
                    .slots
                    .iter()
                    .any(|a| a.firing && a.target == entry.target)
                {
                    delay = 100
                } else {
                    if let Err(e) = entry
                        .target
                        .oneway(ALARM_FIRE, |p| p.put_binder(Some(completion)))
                    {
                        eprintln!("APK_ALARM_FAILED status={e}");
                        self.slots.remove(i);
                        continue;
                    }
                    println!(
                        "APK_ALARM_FIRE elapsed={}",
                        u8::from(entry.deadline.elapsed)
                    );
                    self.slots[i].firing = true;
                    self.slots[i].deadline = Deadline {
                        time: clocks.elapsed + 60000,
                        elapsed: true,
                    };
                    delay = 60000;
                }
            }
            wait = Some(delay.min(wait.unwrap_or(i64::MAX)));
            i += 1;
        }
        wait
    }
}
