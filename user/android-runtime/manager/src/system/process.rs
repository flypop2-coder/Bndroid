//! AIDL process state and attribution. Only the original Binder identity
//! can read the admitted application's grants.
use super::*;
pub fn app_ops(Query { code, p, out, pkg }: Query<'_>) -> Result {
    if code == OPS_COLLECT {
        p.int()?;
        p.finish()?;
        return answer(out, 0);
    }
    let note = matches!(code, OPS_NOTE | OPS_NOTE_DEVICE);
    let device = matches!(code, OPS_DEVICE | OPS_RAW_DEVICE | OPS_NOTE_DEVICE);
    if !matches!(code, OPS_PACKAGE | OPS_CHECK | OPS_RAW | OPS_AUDIO) && !note && !device {
        return Err(UNKNOWN);
    }
    let operation = if code == OPS_PACKAGE {
        -1
    } else {
        let n = p.int()?;
        if n < 0 {
            return out.status(IllegalArgument);
        }
        n
    };
    if code == OPS_AUDIO {
        p.int()?;
    }
    let uid = p.int()?;
    let name = p.name()?;
    let tag = if device || code == OPS_RAW || note {
        p.optional()?
    } else {
        None
    };
    let device = if device { p.int()? } else { 0 };
    if note {
        p.boolean()?;
        p.optional()?;
        p.boolean()?;
    }
    p.finish()?;
    let own = uid == calling_uid() as i32 && name == pkg.id.name;
    if code == OPS_PACKAGE {
        return answer(out, if own { 0 } else { 2 });
    }
    let grants = &pkg.data()?.catalog.grants;
    let allowed = match operation {
        40 => grants.wake_lock,
        4 => grants.contacts & 1 != 0,
        5 => grants.contacts & 2 != 0,
        62 => grants.contacts & 4 != 0,
        _ => false,
    };
    let mode = if !own || device != 0 {
        2
    } else if allowed {
        0
    } else {
        1
    };
    if !note {
        return answer(out, mode);
    }
    answer(out, 1)?;
    out.put_byte(if tag.is_some() { 12 } else { 8 })?;
    out.put_int(mode)?;
    out.put_int(operation)?;
    if let Some(tag) = tag {
        out.put_name(&tag)?
    }
    out.put_name(&name)
}
pub fn legacy(Query { code, p, out, .. }: Query<'_>) -> Result {
    if !matches!(code, LEGACY_PHONE | LEGACY_IDENTIFIER) {
        return Err(UNKNOWN);
    }
    p.optional()?;
    p.optional()?;
    p.optional()?;
    p.int()?;
    p.int()?;
    p.finish()?;
    answer(out, -1)
}
// API 36.1 Debug.MemoryInfo. A missing or inaccessible PID has a zeroed
// record in the same array position. The guest tracks physical mappings,
// not Android allocator tags, so use "other" instead of guessing a heap.
fn process_memory(p: &Parcel, out: &mut Parcel) -> Result {
    let count = bounded(p, 0, 128)?;
    let mut by_pid = std::collections::BTreeMap::new();
    let mut rows = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let pid = p.int()?;
        let data = if pid <= 0 {
            [0; 4]
        } else if let Some(row) = by_pid.get(&pid) {
            *row
        } else {
            let row = crate::kernel::process_memory(pid)?;
            by_pid.insert(pid, row);
            row
        };
        rows.push(data);
    }
    p.finish()?;
    answer(out, count)?;
    for [pss, rss, private, shared] in rows {
        out.put_int(1)?;
        // Dalvik, native, other. No swap accounting or OEM extensions.
        for _ in 0..18 {
            out.put_int(0)?;
        }
        for value in [pss, 0, rss, 0, 0, private, shared, 0, 0, 0] {
            out.put_int(value)?;
        }
        const STATS: i32 = 32 * 9;
        out.put_int(STATS)?;
        for _ in 0..STATS {
            out.put_int(0)?;
        }
    }
    println!("APK_PROCESS_MEMORY count={count}");
    Ok(())
}

pub fn state(Query { code, p, out, pkg }: Query<'_>) -> Result {
    let name = &pkg.id.name;
    if code == ACTIVITY_CONFIGURATION {
        p.finish()?;
        let display = pkg.data()?.display()?;
        out.success()?;
        return out.copy(&display.config);
    }
    if code == ACTIVITY_BACKGROUND_RESTRICTED {
        if p.name()? != *name {
            return out.status(Security);
        }
        p.finish()?;
        return answer(out, 0);
    }
    if code == ACTIVITY_PROCESS_ERRORS {
        p.finish()?;
        // Only the calling application is visible. Fatal app exits close
        // its Binder session instead of retaining a crashed process record.
        return answer(out, -1); // No ProcessErrorStateInfo records.
    }
    if code == ACTIVITY_PROCESS_MEMORY {
        return process_memory(p, out);
    }
    if code == ACTIVITY_MEMORY_INFO {
        p.finish()?;
        let (free, total) = crate::kernel::memory()?;
        let threshold = total / 16;
        answer(out, 1)?;
        // ActivityManager.MemoryInfo, SDK 36.1. No separate OEM-advertised
        // capacity or per-process-class low-memory killer in this guest.
        for bytes in [total, free, total, threshold] {
            out.put_long(bytes)?;
        }
        out.put_bool(free <= threshold)?;
        for _ in 0..4 {
            out.put_long(threshold)?;
        }
        return Ok(());
    }
    if matches!(code, ACTIVITY_HISTORY | ACTIVITY_START_HISTORY) {
        if !p.optional().is_ok_and(|n| n.is_none_or(|n| &n == name))
            || (code == ACTIVITY_HISTORY && !matches!(p.int(), Ok(0..)))
            || !matches!(p.int(), Ok(0..))
            || p.int() != Ok(0)
            || !p.end()
        {
            return out.status(Security);
        }
        return empty(out);
    }
    Err(UNKNOWN)
}

pub(crate) struct Process<'a> {
    pub pid: u32,
    pub name: &'a str,
    pub started: i64,
    pub activity: bool,
    pub top: bool,
    pub focused: bool,
    pub service: bool,
    pub foreground: bool,
}

impl Process<'_> {
    // RunningAppProcessInfo in the session's Android 36.1 framework.
    // Each process has its own PID/name but the same owning package.
    pub(crate) fn write(&self, out: &mut Parcel, package: &str, uid: u32) -> Result {
        let (importance, state) = if self.top {
            (100, 2) // TOP
        } else if self.foreground {
            (125, 4) // FOREGROUND_SERVICE
        } else if self.service {
            (300, 10) // SERVICE
        } else if self.activity {
            (400, 16) // CACHED_ACTIVITY
        } else {
            (400, 19) // CACHED_EMPTY
        };
        out.put_int(1)?;
        let at = out.pos();
        out.put_int(0)?;
        out.put_name(self.name)?;
        out.put_int(self.pid as i32)?;
        out.put_int(uid as i32)?;
        out.put_int(1)?;
        out.put_name(package)?;
        for value in [
            -1,
            if self.activity { 4 } else { 0 },
            0,
            importance,
            0,
            0,
            0,
            -1,
            0,
            state,
            self.focused.into(),
        ] {
            out.put_int(value)?
        }
        out.put_long(self.started)?;
        let end = out.pos();
        out.seek(at)?;
        out.put_int(end - at)?;
        out.seek(end)
    }
}
