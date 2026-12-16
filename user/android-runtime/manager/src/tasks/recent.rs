//! A process can enumerate only its own live task. The task binder is
//! private to that stack and uses the normal foreground transition.
use super::*;
use crate::system::System;

impl Stack {
    fn starting_root(&self, cx: &Context) -> bool {
        // The initial ActivityRecord already belongs to the requester
        // while its Application is attaching. It is not yet on screen.
        cx.pkg.id.screen
            && !self.draining
            && !self.exiting
            && matches!(
                cx.owner.snapshot().0,
                Phase::BindingApplication | Phase::Bound
            )
    }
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
            TASK_RUNNING => {
                let max = p.int()?;
                let visible_recents = bit(p)?;
                // Never include caller extras, including on a request to keep them.
                bit(p)?;
                let display = p.int()?;
                p.finish()?;
                let include = max > 0
                    && matches!(display, -1 | 0)
                    && (self.in_history(cx) || self.starting_root(cx))
                    && !(visible_recents && self.excluded);
                out.success()?;
                out.put_int(i32::from(include))?;
                if include {
                    self.write_info(cx, out, false)?;
                }
                println!("APK_RUNNING_TASKS count={}", u8::from(include));
                Ok(())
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
    fn write_info(&self, cx: &Context, out: &mut Parcel, recent: bool) -> Result {
        let tasks = cx.pkg.data()?.tasks()?;
        let visible = self.overview == Overview::Active && !self.starting_root(cx);
        let templates = if recent {
            &tasks.recent
        } else {
            &tasks.running
        };
        let info = &templates[usize::from(visible)];
        let root = self.name(cx.pkg, 0);
        let depth = self.index();
        // The package stage verifies this region of the installed
        // framework's encoding before sending either task snapshot.
        let before = if recent { 8 * 4 } else { 7 * 4 };
        let after = before + 9 * 4;
        check(info.size() > after)?;
        out.append(info, 0, before)?;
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
        out.append(info, after, info.size() - after)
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
                out.success()?;
                self.write_info(cx, out, true)?;
                println!(
                    "APK_TASK_INFO depth={} visible={}",
                    self.index(),
                    u8::from(self.overview == Overview::Active)
                );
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
