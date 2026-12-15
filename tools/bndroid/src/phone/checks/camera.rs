//! Check actual MediaStore output, lens and foreground camera activity
//! on the disposable Android image. Never opt in to location tagging.
use super::super::{files::MIB, image};
use super::{Device, Report, device, ms, tree, ui, wait_focus};
use crate::digest;
use anyhow::{Context, Result, bail, ensure};
use regex_lite::Regex;
use serde_json::json;
use std::{collections::BTreeMap, sync::LazyLock};

const CAMERA: &str = "com.android.camera2";
const ENTRY: &str = "com.android.camera.CameraActivity";
const IMAGES: &str = "content://media/external/images/media";
const FIELDS: &str = "_id:_size:mime_type:width:height:owner_package_name:is_pending";

pub(super) fn client<'a>(data: &'a str, owner: &str) -> Option<&'a str> {
    let marker = format!("Client Package Name: {owner},");
    let mut ids = data.lines().filter_map(|line| {
        let (id, client) = line.strip_prefix("(Camera ID: ")?.split_once(", ")?;
        client.contains(&marker).then_some(id)
    });
    let id = ids.next()?.parse::<u32>().ok()?;
    if ids.next().is_some() {
        return None;
    }
    device::facing(data).get(&id).copied()
}
fn active(data: &str) -> Option<&str> {
    client(data, CAMERA)
}
fn lens(d: &mut impl Device, expected: Option<&str>) -> Result<String> {
    for _ in 0..15 {
        let status = d.shell_timeout(&["dumpsys", "media.camera"], 20)?;
        if let Some(name) = active(&status)
            && expected.is_none_or(|n| name == n)
        {
            return Ok(name.to_owned());
        }
        ms(400)
    }
    bail!("系统相机没有打开指定镜头。")
}
fn press(d: &mut impl Device, n: &ui::Node) -> Result<()> {
    ensure!(
        n.pkg == CAMERA && n.clickable && n.enabled && n.upright,
        "系统相机界面与预期不符。"
    );
    ui::activity(d, CAMERA, ENTRY)?;
    ui::tap(d, n.center()?)?;
    ms(550);
    Ok(())
}
fn location(nodes: &[ui::Node]) -> Result<(&ui::Node, &ui::Node)> {
    let check = ui::resource(nodes, CAMERA, "check_box", true)?;
    let confirm = ui::resource(nodes, CAMERA, "confirm_button", true)?;
    ensure!(
        check.class == "android.widget.CheckBox" && check.checkable && check.checked.is_some(),
        "相机位置标记控件与预期不符。"
    );
    Ok((check, confirm))
}
fn setup(d: &mut impl Device) -> Result<()> {
    let mut nodes = tree(d)?;
    if nodes
        .iter()
        .any(|n| n.id == "com.android.camera2:id/check_box")
    {
        let (check, _) = location(&nodes)?;
        if check.checked == Some(true) {
            press(d, check)?;
            nodes = tree(d)?;
        }
        let (check, confirm) = location(&nodes)?;
        ensure!(check.checked == Some(false), "无法关闭相机的位置标记。");
        press(d, confirm)?;
        ms(1000);
        nodes = tree(d)?;
    }
    ui::resource(&nodes, CAMERA, "shutter_button", true)?;
    Ok(())
}
fn switch(d: &mut impl Device, target: &str) -> Result<()> {
    let mut nodes = tree(d)?;
    if !nodes
        .iter()
        .any(|n| n.id == "com.android.camera2:id/camera_toggle_button")
    {
        press(
            d,
            ui::resource(&nodes, CAMERA, "mode_options_toggle", true)?,
        )?;
        nodes = tree(d)?;
    }
    press(
        d,
        ui::resource(&nodes, CAMERA, "camera_toggle_button", true)?,
    )?;
    lens(d, Some(target))?;
    ms(1000);
    Ok(())
}

pub(super) type Photos = BTreeMap<u64, (u64, u32, u32)>;
#[cfg(test)]
fn photos(data: &str) -> Photos {
    parse_photos(data, CAMERA)
}
fn parse_photos(data: &str, owner: &str) -> Photos {
    static ROW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^Row: [0-9]+ _id=([0-9]+), _size=([0-9]+), mime_type=image/jpeg, width=([0-9]+), height=([0-9]+), ",
        r"owner_package_name=([a-zA-Z0-9._]+), is_pending=0$"
    )).unwrap()
    });
    data.lines()
        .filter_map(|line| {
            let row = ROW.captures(line)?;
            if &row[5] != owner {
                return None;
            }
            let (id, size, width, height) = (
                row[1].parse().ok()?,
                row[2].parse().ok()?,
                row[3].parse::<u32>().ok()?,
                row[4].parse().ok()?,
            );
            ((1..=8 * MIB).contains(&size) && width.min(height) >= 320)
                .then_some((id, (size, width, height)))
        })
        .collect()
}
pub(super) fn images(d: &mut impl Device, owner: &str) -> Result<Photos> {
    Ok(parse_photos(
        &d.shell(&[
            "content",
            "query",
            "--user",
            "0",
            "--uri",
            IMAGES,
            "--projection",
            FIELDS,
        ])?,
        owner,
    ))
}
fn photograph(d: &mut impl Device, r: &mut Report) -> Result<()> {
    let previous = images(d, CAMERA)?;
    let shutter = ui::locate(d, CAMERA, "shutter_button", true)?;
    ensure!(lens(d, None)? == "Back", "当前镜头已变化。");
    press(d, &shutter)?;
    new_photo(d, r, CAMERA, previous, "photo")
}
pub(super) fn new_photo(
    d: &mut impl Device,
    r: &mut Report,
    owner: &str,
    previous: Photos,
    key: &str,
) -> Result<()> {
    for _ in 0..20 {
        let mut added = images(d, owner)?;
        added.retain(|id, _| !previous.contains_key(id));
        if let Some((id, (size, width, height))) = added.pop_first() {
            ensure!(added.is_empty(), "拍摄后媒体库中新增多张照片。");
            let bytes = d.raw(
                &[
                    "shell",
                    "-T",
                    "content",
                    "read",
                    "--user",
                    "0",
                    "--uri",
                    &format!("{IMAGES}/{id}"),
                ],
                20,
                &[],
                None,
            )?;
            let dims = image::jpeg(&bytes)?;
            ensure!(
                bytes.len() as u64 == size && (dims == (width, height) || dims == (height, width)),
                "相机输出的 JPEG 与媒体记录不符。"
            );
            r.data[key] =
                json!({"bytes":size,"width":width,"height":height,"sha256":digest(&bytes)});
            r.check("camera-media-jpeg");
            return Ok(());
        }
        ms(450);
    }
    bail!("拍摄后未在媒体库找到新照片。")
}
pub fn launch(d: &mut impl Device, r: &mut Report) -> Result<()> {
    let (pkg, entry) = device::launch_camera(d)?;
    r.data["target"] = json!(pkg);
    r.data["component"] = json!(entry);
    if r.folder.is_none() {
        println!("首次进入可取消位置记录。点右下角的更多选项可以切换镜头，拍照后向左滑查看。");
        return Ok(());
    }
    wait_focus(d, &pkg, 20)?;
    ms(2000);
    ui::activity(d, CAMERA, ENTRY)?;
    let info = d.shell(&["dumpsys", "package", CAMERA])?;
    info.lines()
        .find(|l| l.trim_start().starts_with("versionCode=20002000 "))
        .context("当前系统相机未经过操作验收，请去掉 --capture 手动体验。")?;
    setup(d)?;
    if lens(d, None)? != "Front" {
        switch(d, "Front")?
    }
    r.screen(d, "front", CAMERA)?;
    switch(d, "Back")?;
    r.screen(d, "rear", CAMERA)?;
    r.check("camera-switch");
    photograph(d, r)?;
    ui::activity(d, CAMERA, ENTRY)?;
    ui::swipe(d, CAMERA, [602, 950, 99, 950, 398])?;
    ms(950);
    ui::locate(d, CAMERA, "filmstrip_bottom_control_share", true)?;
    r.screen(d, "photograph", CAMERA)?;
    r.check("camera-review");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn active_client_requires_one_matching_static_lens() {
        let dump = "== Camera HAL device device@1.0/internal/10 (v3.6) static information: ==\n Facing: Back\n Facing: Front\n== Camera HAL device device@1.0/internal/1 (v3.6) static information: ==\n Facing: Front\n";
        let client =
            "(Camera ID: 10, PID: 1110, Client Package Name: com.android.camera2, user=0)\n";
        assert_eq!(active(&format!("{client}{dump}")), Some("Back"));
        for wrong in [
            client.replace("10,", "4,"),
            client.replace("camera2", "camera3"),
            client.repeat(2),
            String::new(),
        ] {
            assert!(active(&format!("{wrong}{dump}")).is_none())
        }
    }
    #[test]
    fn introduction_requires_a_recognized_toggle_and_confirmation() {
        let xml = format!(
            r#"<hierarchy rotation="0"><node package="{CAMERA}" resource-id="{CAMERA}:id/check_box" class="android.widget.CheckBox" checkable="true" checked="false" enabled="true"/><node package="{CAMERA}" resource-id="{CAMERA}:id/confirm_button" enabled="true"/></hierarchy>"#
        );
        let nodes = ui::parse(xml.as_bytes()).unwrap();
        assert_eq!(location(&nodes).unwrap().0.checked, Some(false));
        for bad in [
            xml.replace("CheckBox", "Button"),
            xml.replace("confirm_button", "unknown"),
            xml.replace("checked", "other"),
        ] {
            assert!(location(&ui::parse(bad.as_bytes()).unwrap()).is_err())
        }
    }
    #[test]
    fn completed_jpegs_only() {
        let row = "Row: 0 _id=291, _size=95003, mime_type=image/jpeg, width=960, height=1280, owner_package_name=com.android.camera2, is_pending=0";
        assert_eq!(photos(row).get(&291), Some(&(95003, 960, 1280)));
        for (old, new) in [
            ("jpeg", "png"),
            ("camera2", "app1"),
            ("95003", "9500300"),
            ("960", "0"),
            ("pending=0", "pending=1"),
        ] {
            assert!(photos(&row.replace(old, new)).is_empty())
        }
    }
}
