//! Evidence for the bundled SDK Clock. Verify the six broker gestures,
//! their redraws and the stopwatch's own start / pause / reset records.
use anyhow::{Context, Result, ensure};

const TAPS: [(u32, u32); 6] = [
    (504, 1520),
    (360, 1312),
    (360, 1312),
    (148, 1312),
    (360, 1520),
    (216, 1520),
];
const MESSAGE: &str =
    " buffer=0 priority=4 tag=AlarmClock message=Adjusting stopwatch from Stopwatch ";

fn reading(text: &str, expected: &str) -> Result<u64> {
    let mut fields = text
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .context("state body")?
        .split(", ");
    ensure!(
        fields.next().and_then(|s| s.strip_prefix("state=")) == Some(expected),
        "wrong stopwatch state"
    );
    let mut times = fields.filter_map(|s| s.strip_prefix("accumulatedTime="));
    let result = times
        .next()
        .context("elapsed milliseconds")?
        .parse::<u64>()?;
    ensure!(times.next().is_none(), "ambiguous elapsed time");
    Ok(result)
}
pub fn verify(log: &str, pid: u64, touches: u32, frames: u32) -> Result<()> {
    ensure!(pid != 0 && touches == 6, "unexpected clock session");
    let mut down = false;
    let mut rendered = false;
    let (mut count, mut last, mut animated, mut states, mut paused) = (0usize, 0, 0, 0, 0);
    for row in log.lines() {
        if let Some(args) = row.strip_prefix("APK_POINTER ") {
            let &(x, y) = TAPS.get(count).context("extra clock touch")?;
            ensure!(
                (down || rendered) && args == format!("action={} x={x} y={y}", u8::from(down)),
                "unexpected clock touch"
            );
            if down {
                count += 1;
                rendered = false
            }
            down = !down;
        } else if let Some(args) = row.strip_prefix("APK_FRAME ") {
            let (seq, presses) = args.split_once(" touches=").context("frame count")?;
            let frame = seq
                .strip_prefix("seq=")
                .context("frame sequence")?
                .parse::<u32>()?;
            ensure!(
                presses == count.to_string() && frame > last && frame <= frames,
                "stale clock frame"
            );
            last = frame;
            rendered = true;
            if count == 2 && !down {
                animated += 1
            }
        } else if let Some((owner, body)) = row.split_once(MESSAGE) {
            ensure!(
                owner == format!("ANDROID_LOG pid={pid}") && !down && count == states + 2,
                "stopwatch transition outside owning tap"
            );
            let (before, after) = body
                .split_once(" to Stopwatch ")
                .context("stopwatch update")?;
            let current = match states {
                0 => ("RESET", "RUNNING"),
                1 => ("RUNNING", "PAUSED"),
                2 => ("PAUSED", "RESET"),
                _ => anyhow::bail!("unexpected stopwatch update"),
            };
            let old = reading(before, current.0)?;
            let new = reading(after, current.1)?;
            ensure!(old == paused, "lost paused time");
            if states == 1 {
                ensure!(new > 0, "empty paused time");
                paused = new;
            } else {
                ensure!(new == 0, "nonzero start or reset")
            }
            states += 1;
        }
    }
    ensure!(
        count == TAPS.len() && rendered && !down && animated >= 3 && last == frames && states == 3,
        "incomplete clock sequence"
    );
    Ok(())
}

/// Compare two full visible readings independent of the blinking opacity.
/// Each byte is the red channel of the same 300×240 inner dial crop. The
/// app's dark theme has a flat background. Removing the lowest and highest
/// intensities as absolute thresholds preserves even the thin strokes.
pub const SIZE: usize = 300 * 240;
fn shape(digits: &[u8]) -> Option<Vec<bool>> {
    if digits.len() != SIZE {
        return None;
    }
    let low = *digits.iter().min()?;
    let high = *digits.iter().max()?;
    if high < 126 || high - low < 95 {
        return None;
    }
    let threshold = low + (high - low) / 2;
    let mask = digits
        .iter()
        .map(|&value| value > threshold)
        .collect::<Vec<_>>();
    let n = mask.iter().filter(|&&b| b).count();
    (1000..=SIZE / 3).contains(&n).then_some(mask)
}
pub fn same(a: &[u8], b: &[u8]) -> bool {
    let (Some(first), Some(second)) = (shape(a), shape(b)) else {
        return false;
    };
    // Quantization changes only the antialiased boundaries. Changes to
    // even one segment must not pass, regardless of the overall contrast.
    first
        .iter()
        .zip(second)
        .filter(|(x, y)| **x != *y)
        .take(33)
        .count()
        <= 32
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> String {
        let mut s = "APK_FRAME seq=1 touches=0\n".to_string();
        let mut seq = 1;
        for (i, (x, y)) in TAPS.iter().enumerate() {
            for action in 0..2 {
                s.push_str(&format!("APK_POINTER action={action} x={x} y={y}\n"))
            }
            if (1..=3).contains(&i) {
                let states = ["RESET", "RUNNING", "PAUSED", "RESET"];
                let encode = |n: usize| {
                    format!(
                        "{{state={}, accumulatedTime={}}}",
                        states[n],
                        if n == 2 { 5340 } else { 0 }
                    )
                };
                s.push_str(&format!(
                    "ANDROID_LOG pid=4{MESSAGE}{} to Stopwatch {}\n",
                    encode(i - 1),
                    encode(i)
                ));
            }
            for _ in 0..if i == 1 { 3 } else { 1 } {
                seq += 1;
                s.push_str(&format!("APK_FRAME seq={seq} touches={}\n", i + 1));
            }
        }
        s
    }
    #[test]
    fn tied_to_clock_and_the_matching_tap() {
        let log = sample();
        let accept = |text: &str| verify(text, 4, 6, 9).is_ok();
        assert!(accept(&log));
        for (a, b) in [
            ("pid=4", "pid=5"),
            ("5340", "5341"),
            ("state=PAUSED", "state=RUNNING"),
            ("x=504", "x=503"),
            ("action=1", "action=0"),
            ("touches=3", "touches=4"),
            ("seq=5", "seq=4"),
        ] {
            assert!(!accept(&log.replacen(a, b, 1)));
        }
        assert!(!accept(&log.replace("5340", "0")));
        assert!(!accept(&log.replace(MESSAGE, " unexpected")));
        assert!(verify(&log, 4, 5, 9).is_err());
        assert!(verify(&log, 4, 6, 10).is_err());
    }
    #[test]
    fn same_glyphs_can_blink_but_a_different_reading_fails() {
        let mut lit = vec![25u8; SIZE];
        lit[10_000..15_000].fill(228);
        let mut dim = lit.clone();
        dim[10_000..15_000].fill(152);
        assert!(same(&lit, &dim));
        assert!(!same(&lit, &vec![255; SIZE]));
        assert!(!same(&lit, &vec![22; SIZE]));
        assert!(!same(&lit, &dim[1..]));
        dim[13000..13060].fill(25);
        assert!(!same(&lit, &dim));
    }
}
