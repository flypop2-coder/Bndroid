//! Validate window metrics and attachment order independently of the guest.
//! Ignore unrelated Android logging. A missing attachment, unexpected
//! replacement or callback from a different PID invalidates the receipt.
use anyhow::{Context, Result, bail, ensure};

const OPEN: &str = "APK_TASK_OPEN ";
const REPLACE: &str = "APK_TASK_REPLACE ";
const STEP: &str = "APK_TASK_STEP ";
const CLEAR: &str = "APK_CLEAR_TOP ";
const MOVE: &str = "APK_REORDER_BEGIN ";
const RECREATE: &str = "APK_RECREATE_BEGIN ";
fn relevant(row: &str) -> bool {
    row.starts_with("APK_SURFACE_COVERING")
        || row.starts_with("APK_REORDER_")
        || row.starts_with("APK_RECREATE_")
        || row.starts_with("APK_CLEAR_")
        || row.starts_with(OPEN)
        || row.starts_with("APK_TASK_REPLACE")
        || row.starts_with("APK_TASK_SKIPPED_RESUME")
        || row.starts_with(STEP)
            && matches!(
                row.rsplit_once(" step="),
                Some((_, "9" | "14" | "15" | "16"))
            )
        || row.starts_with("ANDROID_LOG pid=")
            && row
                .split_once(" tag=bndroid-preview message=PREVIEW_")
                .is_some_and(|(_, name)| {
                    [
                        "METRICS",
                        "ATTACHED",
                        "CHILD_ATTACHED",
                        "ROOT_REPLACED",
                        "RETIRING",
                        "RETIRED",
                        "STOPPED_REMOVED",
                        "WINDOW_MOVED",
                    ]
                    .iter()
                    .any(|p| name.starts_with(p))
                })
}
fn number(part: &str, key: &str) -> Result<u32> {
    let s = part.strip_prefix(key).context("wrong task key")?;
    let v = s.parse::<u32>()?;
    ensure!(v.to_string() == s, "non-canonical task field");
    Ok(v)
}
struct Check<'a> {
    rows: std::iter::Peekable<std::vec::IntoIter<&'a str>>,
    prefix: String,
    metrics: String,
    sequence: Option<u32>,
    visits: Vec<u32>,
    last: u32,
}
impl<'a> Check<'a> {
    fn expect(&mut self, row: &str) -> Result<()> {
        let current = self.rows.next().context("missing window event")?;
        ensure!(current == row, "expected {row}, got {current}");
        Ok(())
    }
    fn preview(&mut self, record: &str) -> Result<()> {
        self.expect(&format!("{}{record}", self.prefix))
    }
    fn attach(&mut self, root: bool, first: bool) -> Result<()> {
        self.preview(&format!("{}{}", self.metrics, if root { 0 } else { 1 }))?;
        self.preview(if first {
            "ATTACHED display=0 focus=1"
        } else if root {
            "ROOT_REPLACED"
        } else {
            "CHILD_ATTACHED"
        })
    }
    fn seq(&mut self, s: &str) -> Result<u32> {
        let v = number(s, "seq=")?;
        ensure!(
            v != 0 && *self.sequence.get_or_insert(v) == v,
            "changed session"
        );
        Ok(v)
    }
    fn open(&mut self, args: &str, first: bool) -> Result<()> {
        let (s, v) = args.split_once(' ').context("task visit")?;
        let seq = self.seq(s)?;
        let visit = number(v, "visit=")?;
        ensure!(
            visit > self.last && self.visits.len() < 7,
            "invalid new visit"
        );
        self.last = visit;
        self.visits.push(visit);
        let replacing = self.rows.peek().is_some_and(|row| row.starts_with(REPLACE));
        ensure!(
            !first || replacing && self.visits.len() == 1,
            "initial window did not replace the dispatcher"
        );
        if replacing {
            let depth = self.visits.len();
            self.expect(&format!("{REPLACE}{args} depth={depth}"))?;
            for (step, name) in [
                (14, "RETIRING_PAUSED"),
                (15, "RETIRING_STOPPED"),
                (16, "RETIRED"),
            ] {
                self.preview(name)?;
                self.expect(&format!("{STEP}{args} step={step}"))?;
            }
            self.visits.pop();
        }
        // A forwarding child or promoted splash can finish in onCreate.
        // It has a live token and destruction callback, but no window.
        // Only its successor attaches and owns the eventual return.
        let depth = self.visits.len();
        let mut forwarded = false;
        while self
            .rows
            .peek()
            .is_some_and(|r| r.starts_with("APK_TASK_SKIPPED_RESUME"))
        {
            ensure!(
                depth < 7 && (!replacing || depth == 0),
                "invalid forwarding depth"
            );
            self.expect(&format!("APK_TASK_SKIPPED_RESUME seq={seq}"))?;
            self.last = self.last.checked_add(1).context("visit overflow")?;
            self.expect(&format!("{STEP}seq={seq} visit={} step=16", self.last))?;
            forwarded = true;
        }
        if replacing || forwarded {
            self.expect(&format!("APK_TASK_REPLACED seq={seq} depth={depth}"))?;
            if let Some(top) = self.visits.last_mut() {
                *top = self.last
            }
        }
        self.attach(self.visits.is_empty(), first)
    }
    fn pop(&mut self, args: &str) -> Result<()> {
        let (s, v) = args
            .strip_suffix(" step=9")
            .and_then(|s| s.split_once(' '))
            .context("unmatched retirement")?;
        self.seq(s)?;
        ensure!(
            self.visits.pop() == Some(number(v, "visit=")?),
            "out-of-order parent restoration"
        );
        Ok(())
    }
    fn recreate(&mut self, args: &str) -> Result<()> {
        let (s, d) = args.split_once(' ').context("configuration relaunch")?;
        self.seq(s)?;
        let depth = self.visits.len();
        ensure!(
            number(d, "depth=")? as usize == depth,
            "wrong relaunch depth"
        );
        self.preview(&format!("STOPPED_REMOVED depth={depth}"))?;
        self.expect(&format!("APK_RECREATE_RESUMED {args}"))?;
        self.attach(depth == 0, false)
    }
    fn reorder(&mut self, args: &str) -> Result<()> {
        let mut fields = args.split(' ');
        let seq = self.seq(fields.next().context("missing move sequence")?)?;
        let depth = number(fields.next().context("missing move depth")?, "depth=")? as usize;
        let target = number(fields.next().context("missing move target")?, "target=")? as usize;
        ensure!(
            fields.next().is_none() && depth == self.visits.len() && target < depth,
            "invalid move target"
        );
        self.expect(&format!("APK_REORDER_PAUSED seq={seq}"))?;
        let number = if target == 0 {
            self.visits.remove(0);
            self.last = self.last.checked_add(1).context("visit counter overflow")?;
            self.last
        } else {
            self.visits.remove(target - 1)
        };
        self.expect(&format!("APK_REORDER_STOPPED seq={seq} visit={number}"))?;
        self.visits.push(number);
        self.preview(&format!("WINDOW_MOVED depth={target}"))?;
        self.expect(&format!("APK_REORDER_RESUMED seq={seq} depth={depth}"))
    }
    fn clear(&mut self, args: &str) -> Result<()> {
        let mut fields = args.split(' ');
        let mut next = || fields.next().context("missing clear field");
        let seq = self.seq(next()?)?;
        let depth = number(next()?, "depth=")? as usize;
        let target = number(next()?, "target=")? as usize;
        let reuse = number(next()?, "reuse=")?;
        ensure!(
            fields.next().is_none()
                && depth == self.visits.len()
                && target <= depth
                && reuse <= 1
                && (reuse == 0 || target < depth),
            "invalid clear target"
        );
        let step = |d: usize, id: usize| format!("APK_CLEAR_STEP seq={seq} depth={d} step={id}");
        if reuse == 0 {
            self.preview("RETIRING_PAUSED")?
        }
        self.expect(&step(depth, 19))?;
        if reuse == 0 {
            self.preview("RETIRING_STOPPED")?
        }
        self.expect(&step(depth, 20))?;
        if reuse == 0 {
            self.preview("RETIRED")?
        }
        for d in (target + 1..=depth).rev() {
            if d != depth {
                self.preview(&format!("STOPPED_REMOVED depth={d}"))?
            }
            self.expect(&step(d, 21))?;
        }
        self.visits.truncate(target);
        if reuse == 1 {
            return self.expect(&step(target, 22));
        }
        if depth > target {
            self.preview(&format!("STOPPED_REMOVED depth={target}"))?
        }
        self.expect(&format!("APK_CLEAR_RECREATED seq={seq} depth={target}"))?;
        self.expect(&format!("APK_CLEAR_RESUMED seq={seq} depth={target}"))?;
        self.attach(target == 0, false)
    }
}

pub fn verify(text: &str, pid: u64, bars: bool) -> Result<()> {
    let prefix =
        format!("ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_");
    let insets = if bars { "56,48" } else { "0" };
    let metrics = format!("METRICS width=720 height=1600 density=320 insets={insets} child=");
    let mut rows = Vec::new();
    let mut first = false;
    let mut attached = false;
    for row in text.lines() {
        // Validate before filtering. Otherwise a malformed parent resume
        // vanishes from the stream as if its visit were still open.
        if let Some(event) = row.strip_prefix(STEP) {
            let mut fields = event.split(' ');
            let seq = number(fields.next().context("missing task sequence")?, "seq=")?;
            let visit = number(fields.next().context("missing task visit")?, "visit=")?;
            let step = number(fields.next().context("missing task event")?, "step=")?;
            ensure!(
                fields.next().is_none() && seq > 0 && visit > 0 && step > 0,
                "invalid task event"
            );
        }
        if row == "APK_FRAME seq=1 touches=0" {
            ensure!(!first && attached, "unexpected initial frame");
            first = true;
        }
        if relevant(row) {
            attached |= row.strip_prefix(&prefix) == Some("ATTACHED display=0 focus=1");
            rows.push(row);
        }
    }
    ensure!(first && pid != 0, "missing first frame");
    let mut state = Check {
        rows: rows.into_iter().peekable(),
        prefix,
        metrics,
        sequence: None,
        visits: vec![],
        last: 0,
    };
    if state.rows.peek().is_some_and(|r| r.starts_with(OPEN)) {
        let child = state.rows.next().unwrap().strip_prefix(OPEN).unwrap();
        ensure!(child.ends_with(" visit=1"), "invalid initial child");
        if state.rows.peek().is_some_and(|r| r.starts_with(REPLACE)) {
            // The dispatcher finished before its first draw. Authenticate
            // all its retirement events and the successor's first attach.
            state.open(child, true)?;
        } else {
            // A queued child can cover the launcher's first draw only
            // after the authenticated grant and both attachments.
            state.expect("APK_SURFACE_COVERING depth=1")?;
            state.attach(true, true)?;
            state.open(child, false)?;
        }
    } else {
        state.attach(true, true)?;
    }
    while let Some(row) = state.rows.next() {
        if let Some(args) = row.strip_prefix(OPEN) {
            state.open(args, false)?
        } else if let Some(args) = row.strip_prefix(STEP) {
            state.pop(args)?
        } else if let Some(args) = row.strip_prefix(RECREATE) {
            state.recreate(args)?
        } else if let Some(args) = row.strip_prefix(MOVE) {
            state.reorder(args)?
        } else if let Some(args) = row.strip_prefix(CLEAR) {
            state.clear(args)?
        } else {
            bail!("unexpected window event {row}")
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dispatcher_can_retire_before_the_first_display_attachment() {
        let p = "ANDROID_LOG pid=41 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_";
        let log = format!(
            "APK_TASK_OPEN seq=7 visit=1\nAPK_TASK_REPLACE seq=7 visit=1 depth=1\n\
             {p}RETIRING_PAUSED\nAPK_TASK_STEP seq=7 visit=1 step=14\n\
             {p}RETIRING_STOPPED\nAPK_TASK_STEP seq=7 visit=1 step=15\n\
             {p}RETIRED\nAPK_TASK_STEP seq=7 visit=1 step=16\nAPK_TASK_REPLACED seq=7 depth=0\n\
             {p}METRICS width=720 height=1600 density=320 insets=56,48 child=0\n\
             {p}ATTACHED display=0 focus=1\nAPK_FRAME seq=1 touches=0\n"
        );
        verify(&log, 41, true).unwrap();
        for row in log.lines() {
            assert!(verify(&log.replacen(row, "", 1), 41, true).is_err());
        }
        for (from, to) in [
            ("pid=41", "pid=42"),
            ("depth=1", "depth=2"),
            ("step=15", "step=14"),
            ("child=0", "child=1"),
            ("seq=7", "seq=9"),
        ] {
            assert!(verify(&log.replacen(from, to, 1), 41, true).is_err());
        }
    }

    #[test]
    fn recreation_preserves_depth_and_requires_both_callback_pairs() {
        let prefix = "ANDROID_LOG pid=41 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_";
        let metrics = "METRICS width=720 height=1600 density=320 insets=56,48 child=";
        let start = format!(
            "{prefix}{metrics}0\n{prefix}ATTACHED display=0 focus=1\nAPK_FRAME seq=1 touches=0\n"
        );
        let end = format!(
            "APK_RECREATE_BEGIN seq=7 depth=0\n{prefix}STOPPED_REMOVED depth=0\n\
            APK_RECREATE_RESUMED seq=7 depth=0\n{prefix}{metrics}0\n{prefix}ROOT_REPLACED\n"
        );
        verify(&format!("{start}{end}"), 41, true).unwrap();
        for line in end.lines() {
            let incomplete = end.replacen(line, "", 1);
            assert!(verify(&format!("{start}{incomplete}"), 41, true).is_err());
        }
        for key in ["pid=41", "seq=7", "depth=0", "child=0"] {
            let altered = end.replacen(key, "invalid", 1);
            assert!(verify(&format!("{start}{altered}"), 41, true).is_err());
        }
    }

    #[test]
    fn early_child_forwarding_attaches_and_pops_only_the_successor() {
        let prefix = "ANDROID_LOG pid=41 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_";
        let metrics = "METRICS width=720 height=1600 density=320 insets=56,48 child=";
        let log = format!(
            "{prefix}{metrics}0\n{prefix}ATTACHED display=0 focus=1\nAPK_FRAME seq=1 touches=0\n\
             APK_TASK_OPEN seq=1 visit=1\nAPK_TASK_SKIPPED_RESUME seq=1\n\
             APK_TASK_STEP seq=1 visit=2 step=16\nAPK_TASK_REPLACED seq=1 depth=1\n\
             {prefix}{metrics}1\n{prefix}CHILD_ATTACHED\nAPK_TASK_STEP seq=1 visit=2 step=9\n"
        );
        verify(&log, 41, true).unwrap();
        for field in [
            "SKIPPED_RESUME",
            "step=16",
            "depth=1",
            "visit=2 step=9",
            "CHILD_ATTACHED",
            "child=1",
        ] {
            assert!(verify(&log.replacen(field, "invalid", 1), 41, true).is_err());
        }
        assert!(verify(&log.replace("visit=2 step=9", "visit=1 step=9"), 41, true).is_err());
    }

    #[test]
    fn startup_visit_keeps_both_authenticated_windows() {
        let prefix = "ANDROID_LOG pid=41 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_";
        let metrics = "METRICS width=720 height=1600 density=320 insets=0 child=";
        let log = format!(
            "APK_TASK_OPEN seq=1 visit=1\nAPK_SURFACE_COVERING depth=1\n\
            {prefix}{metrics}0\n{prefix}ATTACHED display=0 focus=1\nAPK_FRAME seq=1 touches=0\n\
            {prefix}{metrics}1\n{prefix}CHILD_ATTACHED\nAPK_TASK_STEP seq=1 visit=1 step=9\n"
        );
        verify(&log, 41, false).unwrap();
        for field in [
            "COVERING",
            "depth=1",
            "visit=1",
            "child=1",
            "pid=41",
            "child=0",
            "CHILD_ATTACHED",
        ] {
            assert!(verify(&log.replacen(field, "invalid", 1), 41, false).is_err());
        }
    }
    #[test]
    fn moves_must_reuse_the_exact_stopped_window_and_preserve_return_order() {
        let prefix = "ANDROID_LOG pid=41 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_";
        let metrics = "METRICS width=720 height=1600 density=320 insets=0 child=";
        let start = format!(
            "{prefix}{metrics}0\n{prefix}ATTACHED display=0 focus=1\nAPK_FRAME seq=1 touches=0\n\
            APK_TASK_OPEN seq=1 visit=1\n{prefix}{metrics}1\n{prefix}CHILD_ATTACHED\n\
            APK_TASK_OPEN seq=1 visit=2\n{prefix}{metrics}1\n{prefix}CHILD_ATTACHED\n"
        );
        for (target, visit) in [(0, 3), (1, 1)] {
            let log = format!(
                "{start}APK_REORDER_BEGIN seq=1 depth=2 target={target}\n\
                APK_REORDER_PAUSED seq=1\nAPK_REORDER_STOPPED seq=1 visit={visit}\n\
                {prefix}WINDOW_MOVED depth={target}\nAPK_REORDER_RESUMED seq=1 depth=2\n\
                APK_TASK_STEP seq=1 visit={visit} step=9\nAPK_TASK_STEP seq=1 visit=2 step=9\n"
            );
            verify(&log, 41, false).unwrap();
            for (from, to) in [
                ("target=", "target=2"),
                ("WINDOW_MOVED", "RETIRED"),
                ("REORDER_PAUSED", "REORDER_STOPPED"),
                ("visit=2 step=9", "visit=1 step=9"),
                ("REORDER_RESUMED seq=1", "REORDER_RESUMED seq=3"),
            ] {
                assert!(verify(&log.replace(from, to), 41, false).is_err())
            }
        }
    }

    #[test]
    fn recreation_requires_fresh_metrics_and_retirement() {
        let prefix = "ANDROID_LOG pid=41 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_";
        let metrics = "METRICS width=720 height=1600 density=320 insets=0 child=";
        let log = format!(
            "{prefix}{metrics}0\n{prefix}ATTACHED display=0 focus=1\nAPK_FRAME seq=1 touches=0\n\
            APK_TASK_OPEN seq=3 visit=1\n{prefix}{metrics}1\n{prefix}CHILD_ATTACHED\n\
            APK_CLEAR_TOP seq=3 depth=1 target=0 reuse=0\n{prefix}RETIRING_PAUSED\nAPK_CLEAR_STEP seq=3 depth=1 step=19\n\
            {prefix}RETIRING_STOPPED\nAPK_CLEAR_STEP seq=3 depth=1 step=20\n{prefix}RETIRED\n\
            APK_CLEAR_STEP seq=3 depth=1 step=21\n{prefix}STOPPED_REMOVED depth=0\n\
            APK_CLEAR_RECREATED seq=3 depth=0\nAPK_CLEAR_RESUMED seq=3 depth=0\n{prefix}{metrics}0\n{prefix}ROOT_REPLACED\n"
        );
        verify(&log, 41, false).unwrap();
        for line in log.lines() {
            assert!(
                verify(&log.replacen(line, "", 1), 41, false).is_err(),
                "accepted removal {line}"
            )
        }
        for (before, after) in [
            ("target=0", "target=1"),
            ("reuse=0", "reuse=1"),
            ("depth=1", "depth=2"),
            ("step=19", "step=20"),
            ("RESUMED seq=3", "RESUMED seq=4"),
        ] {
            assert!(verify(&log.replacen(before, after, 1), 41, false).is_err())
        }
    }
}
