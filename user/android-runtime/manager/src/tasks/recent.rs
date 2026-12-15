//! A process can enumerate only its own live task. The task binder is
//! private to that stack and uses the normal foreground transition.
use super::*;
use crate::system::System;

impl Stack {
    fn in_history(&self, cx: &Context) -> bool {
        !self.draining
            && !self.exiting
            && matches!(
                cx.owner.snapshot().0,
                Phase::StartingActivity | Phase::Started
            )
    }
    pub fn query(
        &self,
        cx: &Context,
        task: &Handle,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        let tasks = cx.pkg.data()?.tasks()?;
        match code {
            TASK_CONFIGURATION => {
                p.finish()?;
                out.success()?;
                out.copy(&tasks.configuration)
            }
            TASK_LIST => {
                if p.name()? != cx.pkg.id.name || !p.end() {
                    return out.status(Security);
                }
                let include = self.in_history(cx) && !self.excluded;
                out.success()?;
                out.put_int(i32::from(include))?;
                if include {
                    out.put_binder(Some(task))?;
                }
                println!("APK_TASK_LIST count={}", u8::from(include));
                Ok(())
            }
            _ => {
                eprintln!("APK_TASK_UNSUPPORTED code={code}");
                Err(UNKNOWN)
            }
        }
    }
    pub fn app_task(
        &mut self,
        cx: &Context,
        system: &mut System,
        code: u32,
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        if !self.in_history(cx) {
            return out.status(IllegalState);
        }
        match code {
            APP_TASK_INFO => {
                p.finish()?;
                let tasks = cx.pkg.data()?.tasks()?;
                let visible = self.overview == Overview::Active;
                let info = &tasks.recent[usize::from(visible)];
                let root = self.name(cx.pkg, 0);
                let depth = self.index();
                // The package stage verifies this region of the installed
                // framework's encoding before sending either task snapshot.
                const BEFORE: i32 = 8 * 4;
                const AFTER: i32 = 17 * 4;
                check(info.size() > AFTER)?;
                out.success()?;
                out.append(info, 0, BEFORE)?;
                out.copy(&tasks.base[usize::from(self.excluded)])?;
                for class in [Some(root), Some(self.name(cx.pkg, depth)), None, Some(root)] {
                    if let Some(name) = class {
                        out.put_name(&cx.pkg.id.name)?;
                        out.put_name(name)?;
                    } else {
                        out.put_string(None)?;
                    }
                }
                out.put_int((depth + 1) as i32)?;
                out.put_long(if visible {
                    time::uptime()
                } else {
                    self.last_visible
                })?;
                if let Some(description) = &self.description {
                    out.copy(description)?;
                } else {
                    out.put_int(0)?;
                }
                out.append(info, AFTER, info.size() - AFTER)?;
                println!("APK_TASK_INFO depth={depth} visible={}", u8::from(visible));
                Ok(())
            }
            APP_TASK_FRONT => {
                if package::application(p, cx.app).is_err()
                    || p.name()? != cx.pkg.id.name
                    || !p.end()
                {
                    return out.status(Security);
                }
                if self.overview == Overview::Parked {
                    if !self.available(cx) || self.resumed || cfg!(feature = "paired") {
                        return out.status(IllegalState);
                    }
                    system.clipboard.resume();
                    self.transition(cx, false)?;
                } else if self.overview != Overview::Active {
                    return out.status(IllegalState);
                }
                out.success()
            }
            APP_TASK_EXCLUDE => {
                let excluded = bit(p)?;
                p.finish()?;
                self.excluded = excluded;
                out.success()
            }
            _ => {
                eprintln!("APK_APP_TASK_UNSUPPORTED code={code}");
                Err(UNKNOWN)
            }
        }
    }
}
