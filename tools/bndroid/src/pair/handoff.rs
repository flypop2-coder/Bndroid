//! Every accepted share must retire the sender's chooser before parking.
//! For the two built-in, unprotected apps the fresh thumbnail is mandatory.
use anyhow::{Context, Result, ensure};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    Ready,
    Accepted,
    Dismissed,
    Repainted,
    Paused,
    Stopped,
    Pictured,
    Parked,
}

pub(super) fn verify(log: &str) -> Result<()> {
    use Step::*;
    let mut step = Ready;
    let mut completed = 0;
    let mut owner = None;
    for line in log.lines() {
        if line.starts_with("APK_REGISTERED pid=")
            && line.contains(" package=org.bndroid.counter ")
            && line.contains(" uid=10001 ")
        {
            let id =
                line.split_whitespace().nth(1).context("missing sender")?[4..].parse::<u32>()?;
            ensure!(id > 0 && owner.replace(id).is_none(), "unexpected sender");
        }
        let preview = line
            .split_once(" buffer=0 priority=4 tag=bndroid-preview message=")
            .filter(|(_, msg)| {
                *msg == "PREVIEW_SHARE_TO_TASK" || msg.starts_with("PREVIEW_CARD_REFRESH ")
            });
        if let Some((source, message)) = preview {
            let pid = source
                .strip_prefix("ANDROID_LOG pid=")
                .context("missing preview PID")?
                .parse::<u64>()?;
            ensure!(Some(pid as u32) == owner, "share transition on wrong task");
            step = match (step, message) {
                (Accepted, "PREVIEW_SHARE_TO_TASK") => Dismissed,
                (Dismissed, "PREVIEW_CARD_REFRESH visible=1") => Repainted,
                _ => anyhow::bail!("unexpected share frame at {step:?}"),
            };
        } else if line == "APK_PAIR_SEND from=1 to=0"
            || line.starts_with("APK_PAIR_FILE from=1 to=0 ")
        {
            ensure!(
                step == Ready
                    && completed < 3
                    && (completed == 0) == line.starts_with("APK_PAIR_SEND "),
                "unexpected share request"
            );
            step = Accepted;
        } else if step != Ready
            && (line.starts_with("APK_PAIR_SWITCH ")
                || line.starts_with("APK_PAIR_CARD ")
                || line.starts_with("APK_PAIR_PARKED ")
                || line.starts_with("APK_OVERVIEW_PAUSED ")
                || line.starts_with("APK_OVERVIEW_STOPPED "))
        {
            step = match (step, line) {
                (Repainted, "APK_OVERVIEW_PAUSED depth=0") => Paused,
                (Paused, "APK_OVERVIEW_STOPPED depth=0") => Stopped,
                (Stopped, "APK_PAIR_CARD lane=1 visible=1") => Pictured,
                (Pictured, "APK_PAIR_PARKED lane=1") => Parked,
                (Parked, "APK_PAIR_SWITCH from=1 to=0") => {
                    completed += 1;
                    Ready
                }
                _ => anyhow::bail!("unexpected handoff at {step:?}"),
            };
        }
    }
    ensure!(
        step == Ready && completed == 3,
        "incomplete text and picture handoffs"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_accept_a_fresh_visible_sender_frame_before_each_switch() {
        let log="APK_REGISTERED pid=8 package=org.bndroid.counter uid=10001 sha256=0\n".to_owned()
            + &["SEND from=1 to=0","FILE from=1 to=0 kind=2","FILE from=1 to=0 kind=2"].map(|request|format!(
                "APK_PAIR_{request}\n\
                ANDROID_LOG pid=8589934600 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_SHARE_TO_TASK\n\
                ANDROID_LOG pid=8589934600 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_CARD_REFRESH visible=1\n\
                APK_OVERVIEW_PAUSED depth=0\nAPK_OVERVIEW_STOPPED depth=0\n\
                APK_PAIR_CARD lane=1 visible=1\nAPK_PAIR_PARKED lane=1\nAPK_PAIR_SWITCH from=1 to=0\n")).concat();
        verify(&log).unwrap();
        let lines: Vec<_> = log.lines().collect();
        for i in 0..lines.len() {
            let mut loss = lines.clone();
            loss.remove(i);
            assert!(verify(&loss.join("\n")).is_err(), "{i}");
            if i > 1 && i % 8 != 1 {
                let mut reversed = lines.clone();
                reversed.swap(i, i - 1);
                assert!(verify(&reversed.join("\n")).is_err(), "{i}");
            }
        }
        for (before, after) in [
            ("visible=1", "visible=0"),
            ("lane=1 visible=1", "lane=1 visible=0"),
            ("pid=8589934600", "pid=7"),
        ] {
            assert!(verify(&log.replacen(before, after, 1)).is_err());
        }
    }
}
