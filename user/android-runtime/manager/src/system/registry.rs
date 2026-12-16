//! A temporary session exposes installed metadata without retaining a
//! launcher database, RemoteViews or jobs after the session closes.
use super::*;
pub fn widgets(Query { code, p, out, pkg }: Query<'_>) -> Result {
    match code {
        WIDGET_METADATA => {
            if p.int() != Ok(1) || !owner(p, pkg) {
                return out.status(Security);
            }
            let (Ok(name), Ok(key), true) = (p.name(), p.optional(), p.end()) else {
                return out.status(IllegalArgument);
            };
            let c = &pkg.data()?.catalog;
            for entry in &c.widgets {
                let component = &c.components[entry.component];
                if component.name != name || component.state.get() == 2 {
                    continue;
                }
                if let Some(i) = entry
                    .keys
                    .iter()
                    .enumerate()
                    .position(|(i, k)| key.as_ref().map_or(i == 0, |query| query == k))
                {
                    entry.selected.set(i);
                    println!("APK_PROVIDER_METADATA default={} hosts=0", u8::from(i == 0));
                    return out.success();
                }
            }
            out.status(IllegalArgument)
        }
        WIDGET_BITMAP_LIMIT | WIDGET_PIN_SUPPORTED => {
            p.finish()?;
            answer(
                out,
                if code == WIDGET_BITMAP_LIMIT {
                    widget_previews::LIMIT
                } else {
                    0
                },
            )
        }
        WIDGET_PROVIDERS => {
            if p.int().is_err() || p.int() != Ok(0) || p.optional().is_err() || !p.end() {
                return out.status(Security);
            }
            empty(out)
        }
        WIDGET_INHERITANCE => {
            if p.int() == Ok(0) && p.end() {
                out.success()
            } else {
                out.status(Security)
            }
        }
        WIDGET_IDS => {
            if p.int() != Ok(1) || !owner(p, pkg) || p.name().is_err() || !p.end() {
                return out.status(Security);
            }
            println!("APK_WIDGET_IDS count=0");
            answer(out, 0)
        }
        WIDGET_BIND_PERMISSION | WIDGET_BOUND => {
            if owner(p, pkg) && p.int() == Ok(0) && p.end() {
                answer(out, 0)
            } else {
                out.status(Security)
            }
        }
        WIDGET_HOST_IDS | WIDGET_INFO | WIDGET_CONFIG_PENDING | WIDGET_OPTIONS => {
            if !owner(p, pkg) || p.int().is_err() || !p.end() {
                return out.status(Security);
            }
            if code == WIDGET_OPTIONS {
                empty(out)
            } else {
                answer(out, 0)
            }
        }
        _ => Err(UNKNOWN),
    }
}
pub fn jobs(Query { code, p, out, pkg }: Query<'_>) -> Result {
    match code {
        JOB_CANCEL_ALL => {
            p.finish()?;
            return out.success();
        }
        JOB_ALL => {
            p.finish()?;
            return answer(out, 0);
        }
        JOB_CAN_RUN | JOB_PERMISSION => {
            if !owner(p, pkg) || code == JOB_PERMISSION && p.int() != Ok(0) || !p.end() {
                return out.status(Security);
            }
            return answer(out, 0);
        }
        JOB_SCHEDULE | JOB_ENQUEUE | JOB_CLEAR | JOB_LIST | JOB_PENDING | JOB_REASON
        | JOB_REASONS | JOB_HISTORY | JOB_CANCEL => (),
        _ => return Err(UNKNOWN),
    }
    p.optional()?;
    if matches!(code, JOB_SCHEDULE | JOB_ENQUEUE) {
        p.expect(1)?;
        let id = p.int()?;
        check(!p.end())?;
        println!(
            "APK_JOB_DECLINED id={id} enqueue={}",
            u8::from(code == JOB_ENQUEUE)
        );
        return answer(out, 0);
    }
    if !matches!(code, JOB_CLEAR | JOB_LIST) {
        p.int()?;
    }
    p.finish()?;
    match code {
        JOB_CLEAR | JOB_CANCEL => out.success(),
        JOB_LIST => empty(out),
        JOB_REASON => answer(out, -2),
        JOB_REASONS => {
            answer(out, 1)?;
            out.put_int(-2)
        }
        _ => answer(out, 0),
    }
}
pub fn shortcuts(Query { code, p, out, pkg }: Query<'_>) -> Result {
    if code == SHORTCUT_PIN_ENABLED {
        if p.int() != Ok(0) || p.int().is_err() || !p.end() {
            return out.status(Security);
        }
        return answer(out, 0);
    }
    if !owner(p, pkg) {
        return out.status(Security);
    }
    match code {
        SHORTCUT_SET | SHORTCUT_UPDATE | SHORTCUT_ADD => {
            p.expect(1)?;
            check(p.int()? >= 0 && !p.end())?;
            return answer(out, 0);
        }
        SHORTCUT_MAX | SHORTCUT_CALLS | SHORTCUT_CLEAR => (),
        SHORTCUT_LIST => {
            p.int()?;
        }
        SHORTCUT_USED => {
            p.name()?;
        }
        SHORTCUT_ENABLE | SHORTCUT_DISABLE | SHORTCUT_REMOVE | SHORTCUT_REMOVE_LONG => {
            for _ in 0..bounded(p, 0, 256)? {
                p.name()?;
            }
            if code == SHORTCUT_DISABLE {
                let message = bit(p)?;
                if message {
                    p.expect(1)?;
                    let n = bounded(p, 0, 1024)?;
                    let bytes = p.flat(p.pos(), (n + 4) & !3)?;
                    check(bytes[n as usize] == 0)?;
                    p.seek(p.pos() + bytes.len() as i32)?;
                }
                check(p.int()? == 0 || !message)?;
            }
        }
        _ => return Err(UNKNOWN),
    }
    if p.int() != Ok(0) || !p.end() {
        return out.status(Security);
    }
    match code {
        SHORTCUT_LIST => empty(out),
        SHORTCUT_MAX | SHORTCUT_CALLS => answer(out, 0),
        _ => out.success(),
    }
}
