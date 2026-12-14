//! Virtual power and thermal state. The only supported lock is partial.
use super::*;
pub struct Power {
    wake: Vec<Handle>,
    thermal: Vec<Handle>,
    listener: Class,
}
impl Power {
    pub fn new() -> Result<Self> {
        Ok(Self {
            wake: Vec::new(),
            thermal: Vec::new(),
            listener: Class::define(c"android.os.IThermalStatusListener")?,
        })
    }
    fn wake(&mut self, pkg: &Package, p: &Parcel, out: &mut Parcel, acquire: bool) -> Result {
        if !pkg.data()?.catalog.grants.wake_lock {
            return out.status(Security);
        }
        let (Ok(token), Ok(flags)) = (p.object(), p.int()) else {
            return out.status(IllegalArgument);
        };
        if !token.remote() {
            return out.status(IllegalArgument);
        }
        if acquire {
            if flags != 1
                || p.name().is_err()
                || !owner(p, pkg)
                || p.int() != Ok(0)
                || p.optional().is_err()
                || !matches!(p.int(), Ok(0 | -1))
                || !matches!(p.binder(), Ok(None))
                || !p.end()
            {
                return out.status(Security);
            }
        } else if flags & !0x10001 != 0 || !p.end() {
            return out.status(IllegalArgument);
        }
        if let Some(i) = self.wake.iter().position(|h| *h == token) {
            if !acquire {
                self.wake.remove(i);
                println!(
                    "APK_POWER_RELEASE timeout={}",
                    u8::from(flags & 0x10000 != 0)
                )
            }
        } else if acquire {
            if self.wake.len() >= 16 {
                return out.status(IllegalState);
            }
            self.wake.push(token);
            println!("APK_POWER_ACQUIRE level=1")
        }
        out.success()
    }
    pub fn query(&mut self, Query { code, p, out, pkg }: Query<'_>) -> Result {
        let value = match code {
            POWER_ACQUIRE | POWER_RELEASE => return self.wake(pkg, p, out, code == POWER_ACQUIRE),
            POWER_DISPLAY | POWER_INTERACTIVE => {
                let display = if code == POWER_DISPLAY { p.int()? } else { 0 };
                pkg.id.screen && display == 0
            }
            POWER_LEVEL | POWER_LEVEL_DISPLAY => {
                let level = p.int()?;
                let display = if code == POWER_LEVEL_DISPLAY {
                    p.int()?
                } else {
                    0
                };
                matches!(display, 0 | -1) && level == 1
            }
            POWER_IDLE | POWER_LIGHT_IDLE | POWER_SAVER | POWER_TRIGGER | POWER_AMBIENT
            | POWER_BATTERY_SAVER => false,
            _ => return Err(UNKNOWN),
        };
        if !p.end() {
            return out.status(IllegalArgument);
        }
        answer(out, value.into())
    }
    pub fn thermal(&mut self, Query { code, p, out, .. }: Query<'_>) -> Result {
        match code {
            THERMAL_STATUS | THERMAL_THRESHOLDS => {
                return if p.end() {
                    answer(out, 0)
                } else {
                    out.status(IllegalArgument)
                };
            }
            THERMAL_HEADROOM => {
                if bounded(p, 0, 60).is_err() || !p.end() {
                    return out.status(IllegalArgument);
                }
                out.success()?;
                return out.put_float(f32::NAN);
            }
            THERMAL_REGISTER | THERMAL_UNREGISTER => (),
            _ => return Err(UNKNOWN),
        }
        let Ok(target) = p.object() else {
            return out.status(IllegalArgument);
        };
        if !target.remote() || !p.end() || target.associate(self.listener).is_err() {
            return out.status(IllegalArgument);
        }
        let add = code == THERMAL_REGISTER;
        if let Some(i) = self.thermal.iter().position(|h| *h == target) {
            if !add {
                self.thermal.remove(i);
            }
            return answer(out, (!add).into());
        }
        if add
            && self.thermal.len() < 8
            && target.oneway(THERMAL_CHANGED, |msg| msg.put_int(0)).is_ok()
        {
            self.thermal.push(target);
            return answer(out, 1);
        }
        answer(out, 0)
    }
}
pub fn battery(Query { code, p, out, .. }: Query<'_>, property: bool) -> Result {
    if property {
        if code != BATTERY_PROPERTY {
            return Err(UNKNOWN);
        }
        p.int()?;
        p.finish()?;
        answer(out, -1)?;
        return out.put_int(0);
    }
    if !matches!(
        code,
        BATTERY_CHARGING | BATTERY_REMAINING | BATTERY_CHARGE_TIME
    ) {
        return Err(UNKNOWN);
    }
    p.finish()?;
    out.success()?;
    if code == BATTERY_CHARGING {
        println!("APK_BATTERY_STATE present=0 charging=0");
        out.put_bool(false)
    } else {
        out.put_long(-1)
    }
}
