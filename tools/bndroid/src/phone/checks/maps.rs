//! First-run storage for the pinned offline release in a disposable AVD.
use super::{Device, Report, device, ui};
use crate::{app_files::Data, phone::image};
use anyhow::{Context, Result, ensure};
use std::time::{Duration, Instant};

const MAP: &str = "app.organicmaps.MwmActivity";
const DOWNLOAD: &str = "app.organicmaps.DownloadResourcesLegacyActivity";
const BASE: &str = "261202";
pub(crate) const WORLD: [(&str, &str); 2] = [
    (
        "261202/World.mwm",
        "cc42809d9cb42f7c00fe71ac8b19758ffbc3e87ffcf039c91181400fb7e05383",
    ),
    (
        "261202/WorldCoasts.mwm",
        "e06871e10a67154e786a2001f0c3490227b8598401dcf9f54f44f8bf247a787e",
    ),
];

pub fn validate(files: &[Data]) -> Result<()> {
    ensure!(
        WORLD.iter().all(|(name, sha)| files
            .iter()
            .any(|item| item.name == *name && item.file.sha256 == *sha)),
        "离线地图操作需要与当前版本匹配的 261202/World.mwm 和 261202/WorldCoasts.mwm。"
    );
    Ok(())
}

fn wait_for(d: &mut impl Device, app: &str, activity: &str) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(25);
    while Instant::now() < end {
        if let Some((pkg, name)) = device::current(d)? {
            ensure!(pkg == app, "地图窗口已变化，停止操作。");
            if name == activity {
                return Ok(());
            }
        }
        ui::ms(330);
    }
    anyhow::bail!("地图页面未就绪。")
}

pub fn prepare(d: &mut impl Device, app: &str) -> Result<()> {
    // Android populates the inherited app ACL when the app initializes
    // its files directory. This release creates an empty owner-only
    // version folder. Only replace that folder when it is still empty.
    wait_for(d, app, DOWNLOAD)?;
    let parent = format!("/sdcard/Android/data/{app}/files");
    let path = format!("{parent}/{BASE}");
    ui::activity(d, app, DOWNLOAD)?;
    d.shell(&["am", "force-stop", "--user", "0", app])
        .context("无法停止临时地图进程。")?;
    d.shell(&["ls", "-d", &parent])
        .context("地图文件目录尚未就绪。")?;
    d.shell(&["rmdir", &path])
        .context("版本目录不存在或已有文件，已取消导入。")?;
    Ok(())
}

pub fn open(d: &mut impl Device, app: &str) -> Result<()> {
    wait_for(d, app, MAP)?;
    let tree = ui::tree(d)?;
    if tree
        .iter()
        .any(|n| n.pkg == app && n.id == format!("{app}:id/alertTitle"))
    {
        ui::exactly(&tree, app, "location", |n| {
            n.id == format!("{app}:id/alertTitle")
                && matches!(
                    n.text.as_str(),
                    "Please enable Location Services"
                        | "请启用位置服务"
                        | "位置情報サービスを有効化してください"
                        | "위치 서비스를 작동시켜 주십시요."
                )
        })?;
        let close = ui::exactly(&tree, app, "close", |n| {
            n.id == "android:id/button2"
                && matches!(
                    n.text.as_str(),
                    "CLOSE" | "Close" | "关闭" | "閉じる" | "닫기"
                )
                && n.enabled
                && n.clickable
        })?;
        ui::activity(d, app, MAP)?;
        ui::press(d, close)?;
        ui::ms(900);
    }
    let tree = ui::tree(d)?;
    for id in ["map", "nav_zoom_in", "nav_zoom_out"] {
        ui::resource(&tree, app, id, true)?;
    }
    Ok(())
}

pub fn zoom(d: &mut impl Device, r: &mut Report, app: &str) -> Result<()> {
    for (button, shot) in [("nav_zoom_in", "zoom-in"), ("nav_zoom_out", "zoom-out")] {
        ui::activity(d, app, MAP)?;
        ui::field(d, app, button)?;
        ui::ms(1800);
        ui::activity(d, app, MAP)?;
        r.screen(d, shot, app)?;
    }
    let a = r.picture("activity")?;
    let b = r.picture("zoom-in")?;
    let c = r.picture("zoom-out")?;
    ensure!(
        [&a, &b, &c]
            .iter()
            .all(|p| (p.width, p.height) == (720, 1600)),
        "地图分辨率有误。"
    );
    let (mut moved, mut back) = (0, 0);
    for y in (185..1340).step_by(5) {
        for x in (65..585).step_by(5) {
            if image::delta(a.color(x, y), b.color(x, y)) > 24 {
                moved += 1;
                if image::delta(a.color(x, y), c.color(x, y)) <= 18 {
                    back += 1;
                }
            }
        }
    }
    ensure!(
        moved > 900 && back * 2 > moved,
        "地图在缩放后未显示可辨认的变化并恢复。"
    );
    r.check("offline-map-activity");
    r.check("offline-map-zoom");
    Ok(())
}
