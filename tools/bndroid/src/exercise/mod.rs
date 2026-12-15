//! Identical user actions on the SDK emulator and on AndroidBox. The only
//! geometry difference is the area occupied by Android's system bars.
//! Plans never include system dialogs, permission grants or remote services.
mod board;
mod pins;
mod proof;

pub(crate) const MAPS_SHA256: &str =
    "d2cf20e0d4b8b092f7a9fbc693359e41cf4eae48da2b62ee3fdc0d1d38a1f010";

use crate::phone::image::Pixels;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum App {
    Calculator,
    Stopwatch,
    Calendar,
    Notebook,
    Puzzles,
    Sudoku,
    Markor,
    MapDownload,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Step {
    pub name: &'static str,
    pub action: Action,
    pub settle_ms: u64,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Tap(u32, u32),
    Type(&'static str),
    Wait,
}

#[derive(Serialize)]
pub struct Plan {
    pub app: App,
    pub launcher: &'static str,
    pub steps: Vec<Step>,
    pub sdk: bool,
}

impl Plan {
    pub fn for_release(package: &str, digest: &str, sdk: bool) -> Result<Self> {
        let pin = pins::RELEASES
            .iter()
            .find(|p| p.package == package && p.sha256 == digest)
            .context("--exercise 需要已登记的原版 APK，版本和 SHA-256 必须匹配。")?;
        let y = |n: u32, sdk_y: u32| if sdk { sdk_y } else { n };
        let tap = |name, x, y| Step {
            name,
            action: Action::Tap(x, y),
            settle_ms: 900,
        };
        // The guest enables its notification shade for the stopwatch.
        // Both systems then reserve 48 px below the Activity.
        let bottom = |name, x, h| {
            tap(
                name,
                x,
                if sdk || pin.app == App::Stopwatch {
                    h - 48
                } else {
                    h
                },
            )
        };
        let steps = match pin.app {
            App::Calculator => vec![
                bottom("six", 444, 1154),
                bottom("multiply", 612, 986),
                bottom("expression", 108, 986),
                bottom("product", 612, 1492),
                bottom("erased-unit", 444, 1492),
                bottom("cleared", 444, 1492),
                bottom("four", 108, 1154),
                bottom("literal", 276, 1322),
                bottom("answer", 612, 1492),
            ],
            App::Calendar => vec![
                tap("next-month", 664, y(182, 230)),
                tap("this-month", 56, y(182, 230)),
                tap("last-month", 56, y(182, 230)),
                tap("restored-month", 664, y(182, 230)),
            ],
            App::Stopwatch => vec![
                bottom("stopwatch", 450, 1520),
                bottom("running", 360, 1360),
                Step {
                    name: "elapsed",
                    action: Action::Wait,
                    settle_ms: 1450,
                },
                bottom("paused", 360, 1360),
                Step {
                    name: "still",
                    action: Action::Wait,
                    settle_ms: 1250,
                },
                bottom("clock", 90, 1520),
            ],
            App::Notebook => vec![
                Step {
                    name: "note",
                    action: Action::Type("bndroid"),
                    settle_ms: 800,
                },
                Step {
                    name: "edited",
                    action: Action::Type(" 2026"),
                    settle_ms: 800,
                },
            ],
            App::Puzzles => vec![
                Step {
                    settle_ms: 1800,
                    ..tap("sudoku", 360, y(240, 288))
                },
                Step {
                    settle_ms: 3200,
                    ..tap("easy-board", 360, y(300, 348))
                },
            ],
            App::Sudoku => vec![
                bottom("dismissed", 141, 1332),
                Step {
                    settle_ms: 2600,
                    ..bottom("new-game", 631, 1512)
                },
                Step {
                    settle_ms: 3500,
                    ..bottom("easy", 566, 1020)
                },
            ],
            App::MapDownload => vec![Step {
                name: "download-ready",
                action: Action::Wait,
                settle_ms: 1600,
            }],
            App::Markor => vec![
                tap("view", 651, 1529),
                tap("intro-3", 651, 1529),
                tap("intro-4", 651, 1529),
                tap("final-slide", 651, 1529),
            ],
        };
        Ok(Self {
            app: pin.app,
            launcher: pin.launcher,
            steps,
            sdk,
        })
    }

    pub fn check_launcher(&self, component: &str) -> Result<()> {
        ensure!(component == self.launcher, "入口与已登记的操作脚本不符。");
        Ok(())
    }

    pub fn pictures(&self) -> impl Iterator<Item = &'static str> + '_ {
        std::iter::once("activity").chain(self.steps.iter().map(|s| s.name))
    }

    /// Use the same on-disk RGB evidence and thresholds on both targets.
    pub fn verify_screens(&self, dir: &Path) -> Result<()> {
        let load = |name: &str| -> Result<Pixels> {
            let path = dir.join(format!("{name}.png"));
            ensure!(path.metadata()?.len() <= 8 * 1024 * 1024, "截图过大。");
            let frame = Pixels::load(&path)?;
            ensure!(
                (frame.width, frame.height) == (720, 1600),
                "操作验收需要竖屏。"
            );
            Ok(frame)
        };
        self.verify_grid(dir)?;
        if self.app == App::MapDownload {
            proof::map_download(&load("download-ready")?)?;
        }
        for (from, to, area, check) in proof::checks(self.app, self.sdk) {
            let delta = proof::count(&load(from)?, &load(to)?, area);
            ensure!(
                check.contains(&delta),
                "画面核对失败 {from} → {to}，选区内有 {delta} 个像素发生变化，预期 {check:?}。"
            );
        }
        Ok(())
    }
}

impl Plan {
    /// Each delivered release and each key must lead to a presented frame.
    /// Do not accept skipped events, extra input, or a mismatched close.
    pub fn verify_input(&self, log: &str) -> Result<()> {
        ensure!(!self.sdk, "only the guest has a virtio input log");
        if self.app == App::MapDownload {
            let mut lines = log.lines().filter(|l| l.starts_with("APK_PERMISSION_"));
            for expected in [
                "APK_PERMISSION_QUEUED",
                "APK_PERMISSION_PAUSE depth=0",
                "APK_PERMISSION_RESULT count=2 granted=0",
                "APK_PERMISSION_RESUMED depth=0",
            ] {
                ensure!(lines.next() == Some(expected), "地图请求定位的回调不完整。");
            }
            ensure!(
                lines.next().is_none() && log.lines().any(|l| l.starts_with("APK_TASK_REPLACED ")),
                "地图未进入下载页面。"
            );
        }
        let mut last = 0;
        let mut touches = 0;
        let mut keys = 0;
        let mut closed = false;
        let mut expected = Vec::new();
        for step in &self.steps {
            match step.action {
                Action::Tap(_, _) => expected.push(true),
                Action::Type(s) => expected.extend(std::iter::repeat_n(false, s.len())),
                Action::Wait => (),
            }
        }
        let mut actions = expected.into_iter();
        let mut pointers = self
            .steps
            .iter()
            .filter_map(|step| match step.action {
                Action::Tap(x, y) => Some((x, y)),
                _ => None,
            })
            .flat_map(|(x, y)| {
                [
                    format!("APK_POINTER action=0 x={x} y={y}"),
                    format!("APK_POINTER action=1 x={x} y={y}"),
                ]
            });
        let mut releases = 0;
        for line in log.lines() {
            if line.starts_with("APK_POINTER ") {
                ensure!(
                    !closed && last > 0 && pointers.next().as_deref() == Some(line),
                    "触摸坐标与操作计划不符。"
                );
                if line.starts_with("APK_POINTER action=1 ") {
                    releases += 1;
                }
            } else if let Some(value) = line.strip_prefix("APK_FRAME seq=") {
                let (seq, count) = value.split_once(" touches=").context("invalid frame")?;
                let n: u32 = seq.parse()?;
                let current: u32 = count.parse()?;
                ensure!(
                    !closed && n > last && (last != 0 || (n == 1 && current == 0)),
                    "画面顺序不连续。"
                );
                if current != touches {
                    ensure!(
                        current == touches + 1
                            && current == releases
                            && actions.next() == Some(true),
                        "触摸事件与计划不一致。"
                    );
                    touches = current;
                }
                last = n;
            } else if let Some(value) = line.strip_prefix("APK_KEY_FRAME seq=") {
                let (seq, count) = value.split_once(" events=").context("invalid key frame")?;
                ensure!(
                    !closed
                        && last > 0
                        && seq.parse::<u32>()? == last
                        && count.parse::<usize>()? == keys + 1
                        && actions.next() == Some(false),
                    "按键事件与计划不一致。"
                );
                keys += 1;
            } else if line.starts_with("APK_SCREEN_CLOSED ") {
                let (frames, count) = line
                    .split_once(" frames=")
                    .context("missing frames")?
                    .1
                    .split_once(" touches=")
                    .context("missing touches")?;
                ensure!(
                    !closed
                        && last > 0
                        && frames.parse::<u32>()? >= last
                        && count.parse::<u32>()? == touches
                        && actions.next().is_none()
                        && pointers.next().is_none(),
                    "会话提前结束。"
                );
                closed = true;
            }
        }
        ensure!(closed, "会话没有正常结束。");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    #[test]
    fn release_pins_bind_entry_and_inputs_on_both_targets() {
        let mut hashes = BTreeSet::new();
        for p in pins::RELEASES {
            assert!(hashes.insert(p.sha256));
            assert_eq!(p.sha256.len(), 64);
            assert!(Plan::for_release("other", p.sha256, true).is_err());
            assert!(Plan::for_release(p.package, &"a".repeat(64), false).is_err());
            for sdk in [true, false] {
                let plan = Plan::for_release(p.package, p.sha256, sdk).unwrap();
                plan.check_launcher(p.launcher).unwrap();
                assert!(plan.check_launcher("foreign.Activity").is_err());
                let all = plan.pictures().collect::<BTreeSet<_>>();
                assert_eq!(all.len(), 1 + plan.steps.len());
                for step in plan.steps {
                    match step.action {
                        Action::Tap(x, y) => {
                            assert!((20..700).contains(&x) && (58..1550).contains(&y))
                        }
                        Action::Type(word) => {
                            assert!(word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' '))
                        }
                        Action::Wait => assert!(step.settle_ms >= 1000),
                    }
                }
                let mut covered = BTreeSet::new();
                for (a, b, [x, y, w, h], range) in proof::checks(p.app, sdk) {
                    assert!(x + w <= 720 && y + h <= 1600 && range.start() <= range.end());
                    covered.insert(a);
                    covered.insert(b);
                }
                assert_eq!(all, covered);
            }
        }
    }

    #[test]
    fn input_proof_requires_all_frames_in_order_and_a_single_close() {
        let validate = |app: App, taps: u32, keys: u32| {
            let pin = pins::RELEASES.iter().find(|p| p.app == app).unwrap();
            let plan = Plan::for_release(pin.package, pin.sha256, false).unwrap();
            let mut log = String::from("APK_FRAME seq=1 touches=0\n");
            let mut seq = 1;
            for touch in 1..=taps {
                let Action::Tap(x, y) = plan.steps[(touch - 1) as usize].action else {
                    unreachable!()
                };
                log.push_str(&format!(
                    "APK_POINTER action=0 x={x} y={y}\nAPK_POINTER action=1 x={x} y={y}\n"
                ));
                seq += 1;
                log.push_str(&format!("APK_FRAME seq={seq} touches={touch}\n"));
            }
            for key in 1..=keys {
                seq += 1;
                log.push_str(&format!(
                    "APK_FRAME seq={seq} touches={taps}\nAPK_KEY_FRAME seq={seq} events={key}\n"
                ));
            }
            assert!(plan.verify_input(&log).is_err());
            log.push_str(&format!(
                "APK_SCREEN_CLOSED pid=5 app_pid=4 frames={seq} touches={taps}\n"
            ));
            plan.verify_input(&log).unwrap();
            for bad in [
                log.replace("seq=2 ", "seq=1 "),
                log.replace("touches=0", "touches=3"),
                log.repeat(2),
                log.replace("seq=2 ", "seq=9 "),
            ] {
                assert!(plan.verify_input(&bad).is_err());
            }
        };
        validate(App::Calendar, 4, 0);
        validate(App::Notebook, 0, 12);
    }
}
