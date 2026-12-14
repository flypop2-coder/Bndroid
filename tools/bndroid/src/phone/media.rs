//! Acceptance checks for actual pixels and Android playback state.
use super::{
    device::{self, Device},
    image::{Pixels, delta},
    report::Report,
    samples::{READER, VIDEO},
};
use anyhow::{Result, bail, ensure};
use regex_lite::Regex;
use serde_json::json;
use std::{sync::LazyLock, thread, time::Duration};

pub fn postcards(report: &mut Report) -> Result<()> {
    let first = report.picture("activity")?;
    let coast = report.picture("step-01")?;
    let lake = report.picture("step-02")?;
    ensure!(
        [&first, &coast, &lake]
            .iter()
            .all(|f| f.width == 720 && f.height == 1600),
        "明信片画面尺寸不符。"
    );
    let mut changed = 0;
    let mut restored = 0;
    for y in (280..1040).step_by(20) {
        for x in (50..670).step_by(20) {
            let before = first.color(x, y);
            changed += usize::from(delta(before, coast.color(x, y)) > 32);
            restored += usize::from(delta(before, lake.color(x, y)) <= 5);
        }
    }
    ensure!(
        changed >= 500 && restored >= 1100,
        "未核实明信片的切换与恢复。"
    );
    report.check("postcards");
    Ok(())
}
fn page(frame: &Pixels, second: bool) -> bool {
    let patches = if second {
        [
            (98, 440, [255, 204, 163]),
            (476, 572, [248, 97, 64]),
            (164, 772, [17, 136, 153]),
            (520, 1268, [255, 245, 230]),
        ]
    } else {
        [
            (98, 440, [40, 63, 124]),
            (232, 558, [254, 241, 202]),
            (516, 906, [102, 138, 193]),
            (520, 1268, [242, 245, 252]),
        ]
    };
    if frame.width != 720 || frame.height != 1600 {
        return false;
    }
    for (x, y, want) in patches {
        let mut sum = [0usize; 3];
        for row in y - 8..y + 8 {
            for col in x - 8..x + 8 {
                for (value, add) in sum.iter_mut().zip(frame.color(col, row)) {
                    *value += usize::from(add)
                }
            }
        }
        if delta(sum.map(|v| (v / 256) as u8), want) > 22 {
            return false;
        }
    }
    for (top, bottom, min) in [(265, 364, 3800), (1110, 1260, 2200)] {
        if frame.rgb[top * 2160..bottom * 2160]
            .iter()
            .step_by(3)
            .filter(|&&c| c < 95)
            .count()
            < min
        {
            return false;
        }
    }
    true
}
fn focus(d: &mut impl Device, pkg: &str, activity: &str) -> Result<()> {
    ensure!(
        device::current(d)?.is_some_and(|(p, c)| p == pkg && c == activity),
        "前台活动已切换，取消操作。"
    );
    Ok(())
}
pub fn pdf(device: &mut impl Device, report: &mut Report) -> Result<()> {
    const READER_ACTIVITY: &str = "com.artifex.mupdf.mini.DocumentActivity";
    let name = READER.package;
    for (shot, x, second) in [
        ("opened", "", false),
        ("cove", "636", true),
        ("lake", "84", false),
    ] {
        focus(device, name, READER_ACTIVITY)?;
        if !x.is_empty() {
            device.shell(&["input", "tap", x, "814"])?;
            thread::sleep(Duration::from_millis(1300));
            report.screen(device, shot, name)?;
        }
        ensure!(
            report.data["screens"][shot]["focus"] == format!("{name}/{READER_ACTIVITY}")
                && page(&report.picture(shot)?, second),
            "未收到完整的 MuPDF 页面。"
        );
    }
    report.check("pdf-render");
    report.check("pdf-pages");
    println!("已核实 MuPDF 打开 PDF、翻到第二页和返回第一页。");
    Ok(())
}
fn state(dump: &str) -> Option<(&str, u64)> {
    static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^state=PlaybackState \{state=(PLAYING\(3\)|PAUSED\(2\)), position=([0-9]+), .*error=null\}$").unwrap()
    });
    let mut expected = false;
    let mut found = None;
    for line in dump.lines().map(str::trim) {
        if let Some(package) = line.strip_prefix("package=") {
            expected = package == VIDEO.package
        }
        if expected && line.starts_with("state=") {
            if let Some(c) = PATTERN.captures(line) {
                if found.is_some() {
                    return None;
                }
                found = Some((
                    if c[1].starts_with("PLAY") {
                        "PLAYING"
                    } else {
                        "PAUSED"
                    },
                    c[2].parse().ok()?,
                ));
            }
            expected = false;
        }
    }
    found
}
fn tutorial(frame: &Pixels) -> bool {
    if frame.width != 1600 || frame.height != 720 {
        return false;
    }
    let green = |x, y| delta(frame.color(x, y), [61, 214, 132]) <= 22;
    let area = |left, right, top, bottom| {
        (left..right)
            .step_by(30)
            .map(|x| (top..bottom).step_by(30).filter(|&y| green(x, y)).count())
            .sum::<usize>()
    };
    area(580, 1500, 210, 600) >= 290 && area(180, 370, 130, 590) < 15
}
const PLAYER: &str = "com.brouken.player.PlayerActivity";
fn status(device: &mut impl Device, mode: &str) -> Result<u64> {
    for _ in 0..20 {
        focus(device, VIDEO.package, PLAYER)?;
        let response = device.shell(&["dumpsys", "media_session"])?;
        if let Some((state, position)) = state(&response)
            && state == mode
            && position < 60000
        {
            return Ok(position);
        }
        thread::sleep(Duration::from_millis(300));
    }
    bail!("Android 播放状态与预期不符。")
}
fn key(device: &mut impl Device, cmd: &str) -> Result<()> {
    focus(device, VIDEO.package, PLAYER)?;
    device.shell(&["input", "keyevent", &format!("KEYCODE_MEDIA_{cmd}")])?;
    Ok(())
}
fn moving(a: &Pixels, b: &Pixels) -> bool {
    if [a, b]
        .iter()
        .any(|p| p.width != 1600 || p.height != 720 || tutorial(p))
    {
        return false;
    }
    let mut count = 0;
    for y in (112..360).step_by(8) {
        for x in (260..1340).step_by(8) {
            count += usize::from(delta(a.color(x, y), b.color(x, y)) >= 14)
        }
    }
    count >= 500
}
pub fn video(device: &mut impl Device, report: &mut Report) -> Result<()> {
    let package = VIDEO.package;
    status(device, "PLAYING")?;
    key(device, "PAUSE")?;
    let paused = status(device, "PAUSED")?;
    thread::sleep(Duration::from_millis(800));
    ensure!(status(device, "PAUSED")? == paused, "暂停后进度发生变化。");
    report.screen(device, "paused", package)?;
    if tutorial(&report.picture("paused")?) {
        focus(device, package, PLAYER)?;
        device.shell(&["input", "tap", "287", "323"])?;
        thread::sleep(Duration::from_millis(800));
        ensure!(
            status(device, "PAUSED")? == paused,
            "播放器的提示面板已变化。"
        );
        report.screen(device, "controls", package)?;
        ensure!(
            !tutorial(&report.picture("controls")?),
            "无法关闭播放器提示。"
        );
    }
    report.check("media-paused");
    key(device, "PLAY")?;
    status(device, "PLAYING")?;
    thread::sleep(Duration::from_millis(2500));
    report.screen(device, "playing", package)?;
    key(device, "PAUSE")?;
    let later = status(device, "PAUSED")?;
    ensure!(
        paused + 1000 < later && later < paused + 18000,
        "继续播放后未读到有效的时间跨度。"
    );
    report.data["media"] = json!({"first_ms":paused,"second_ms":later});
    report.check("media-progress");
    key(device, "PLAY")?;
    status(device, "PLAYING")?;
    thread::sleep(Duration::from_millis(5500));
    report.screen(device, "resumed", package)?;
    ensure!(
        moving(&report.picture("playing")?, &report.picture("resumed")?),
        "播放时画面未出现预期变化。"
    );
    report.check("video-frames");
    println!("已核对第三方播放器的进度、画面、暂停与继续播放。");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_use_overlay_and_large_area_motion() {
        let mut frame = Pixels {
            width: 1600,
            height: 720,
            rgb: vec![0; 1600 * 720 * 3],
        };
        assert!(!tutorial(&frame));
        for y in 180..660 {
            for x in 480..1480 {
                let k = 3 * (y * 1600 + x);
                frame.rgb[k..k + 3].copy_from_slice(&[61, 214, 132]);
            }
        }
        for y in 300..410 {
            let k = 3 * (1600 * y + 580);
            frame.rgb[k..k + 820].fill(255)
        }
        assert!(tutorial(&frame));
        let blank = Pixels {
            width: 1600,
            height: 720,
            rgb: vec![41; 1600 * 720 * 3],
        };
        assert!(!moving(&frame, &blank));
        frame.rgb.fill(0);
        assert!(!moving(&frame, &frame));
        assert!(moving(&frame, &blank));
    }
    #[test]
    fn current_playback_must_come_from_one_player() {
        let row = "package=com.brouken.player\nstate=PlaybackState {state=PLAYING(3), position=2142, buffered position=52176, error=null}\n";
        assert_eq!(state(row), Some(("PLAYING", 2142)));
        assert_eq!(
            state(&row.replace("PLAYING(3)", "PAUSED(2)")),
            Some(("PAUSED", 2142))
        );
        for bad in [
            row.repeat(2),
            row.replace("error=null", "error=aborted"),
            row.replace("com.brouken.player", "other.app"),
        ] {
            assert_eq!(state(&bad), None)
        }
    }
}
