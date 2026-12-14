//! Android commands for exactly one owned device. Every argument is a
//! separate word. Never treat an APK label, URI or user input as a command.
use crate::{avd::Session, packages::valid_package};
use anyhow::{Context, Result, bail, ensure};
use regex_lite::Regex;
use std::{
    path::{Path, PathBuf},
    process::Output,
    sync::LazyLock,
    thread,
    time::{Duration, Instant},
};

pub const HOME: &str = "org.bndroid.home";
pub const NOTES: &str = "org.bndroid.notes";
pub const TRANSFER: &str = "org.bndroid.transfer";
pub const HOME_COMPONENT: &str = "org.bndroid.home/org.bndroid.preview.HomeActivity";
const KEYBOARD: &str = "org.bndroid.home/org.bndroid.preview.BndroidInput";
const ACTION: &str = "android.intent.action.MAIN";
const LAUNCHER: &str = "android.intent.category.LAUNCHER";
const CAMERA: &str = "android.media.action.STILL_IMAGE_CAMERA";

pub trait Device {
    fn call(
        &mut self,
        args: Vec<String>,
        timeout: u64,
        input: &[u8],
        source: Option<PathBuf>,
    ) -> Result<Output>;
    fn raw(
        &mut self,
        args: &[&str],
        timeout: u64,
        input: &[u8],
        source: Option<&Path>,
    ) -> Result<Vec<u8>> {
        let result = self.call(
            args.iter().map(|s| s.to_string()).collect(),
            timeout,
            input,
            source.map(Path::to_owned),
        )?;
        ensure!(result.status.success(), "临时设备命令失败。");
        Ok(result.stdout)
    }
    fn text(&mut self, args: &[&str], timeout: u64) -> Result<String> {
        Ok(
            String::from_utf8_lossy(&self.raw(args, timeout, &[], None)?)
                .trim()
                .to_owned(),
        )
    }
    fn shell_timeout(&mut self, args: &[&str], timeout: u64) -> Result<String> {
        let line = shlex::try_join(args.iter().copied())
            .map_err(|_| anyhow::anyhow!("无效的设备参数。"))?;
        self.text(&["shell", &line], timeout)
    }
    fn shell(&mut self, args: &[&str]) -> Result<String> {
        self.shell_timeout(args, 12)
    }
}
impl Device for Session {
    fn call(
        &mut self,
        args: Vec<String>,
        timeout: u64,
        input: &[u8],
        source: Option<PathBuf>,
    ) -> Result<Output> {
        self.execute(args, timeout, input, source)
    }
}

pub fn component(value: &str, package: &str) -> Result<String> {
    let name = if value.starts_with('.') {
        format!("{package}{value}")
    } else {
        value.into()
    };
    ensure!(
        name.len() <= 255
            && name.contains('.')
            && name.split('.').all(|piece| {
                piece.starts_with(|ch: char| ch.is_ascii_alphabetic() || matches!(ch, '_' | '$'))
                    && piece
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'$'))
            }),
        "无效的 Android Activity 名称。"
    );
    Ok(name)
}

fn parse_component(s: &str) -> Result<(String, String)> {
    let (pkg, activity) = s.split_once('/').context("设备没有返回可用的组件。")?;
    ensure!(valid_package(pkg), "无效的应用标识。");
    Ok((pkg.to_owned(), component(activity, pkg)?))
}

pub fn focus(dump: &str) -> Option<(String, String)> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^mCurrentFocus=Window\{[0-9a-f]+ u0 ([A-Za-z0-9_.$/]+)\}").unwrap()
    });
    dump.lines()
        .find_map(|line| parse_component(&RE.captures(line.trim_start())?[1]).ok())
}
pub fn current(device: &mut impl Device) -> Result<Option<(String, String)>> {
    Ok(focus(&device.shell(&["dumpsys", "window", "displays"])?))
}
pub fn permission_dialog(name: &str) -> bool {
    matches!(
        name,
        "com.android.permissioncontroller" | "com.google.android.permissioncontroller"
    )
}
pub fn wait_focus(device: &mut impl Device, pkg: &str, timeout: u64) -> Result<String> {
    let deadline = Instant::now() + Duration::from_secs(timeout);
    let mut previous = None;
    while Instant::now() < deadline {
        let found = current(device)?;
        if found == previous
            && let Some((name, activity)) = &found
        {
            if name == pkg {
                return Ok(activity.clone());
            }
            ensure!(
                !permission_dialog(name),
                "Android 正在等待权限选择。请去掉 --capture，在模拟器窗口中自行选择。"
            );
        }
        previous = found;
        thread::sleep(Duration::from_millis(360))
    }
    let owner = previous.map_or_else(|| "未知窗口".to_owned(), |f| f.0);
    bail!("无法确认 {pkg} 在前台，当前窗口为 {owner}。")
}
fn launch(device: &mut impl Device, flags: &[&str]) -> Result<()> {
    let reply = device.shell_timeout(
        &[&["am", "start", "-W", "--user", "0"][..], flags].concat(),
        55,
    )?;
    ensure!(
        reply.lines().any(|l| l.trim() == "Status: ok")
            && !reply.lines().any(|l| l.trim_start().starts_with("Error")),
        "Android 未能启动指定 Activity。"
    );
    Ok(())
}
pub fn resolve(device: &mut impl Device, name: &str, entry: Option<&str>) -> Result<String> {
    ensure!(valid_package(name), "无效的应用标识。");
    let want = entry
        .filter(|s| !s.is_empty())
        .map(|c| component(c, name))
        .transpose()?;
    let mut args = vec![
        "cmd",
        "package",
        "resolve-activity",
        "--brief",
        "--user",
        "0",
        "-a",
        ACTION,
        "-c",
        LAUNCHER,
    ];
    let target;
    if let Some(entry) = &want {
        target = format!("{name}/{entry}");
        args.extend(["-n", &target]);
    } else {
        args.push(name)
    }
    let output = device.shell(&args)?;
    let (pkg, activity) = parse_component(output.lines().last().unwrap_or_default())
        .with_context(|| format!("{name} 没有可用的启动入口，可以用 --install 安装为辅助应用。"))?;
    ensure!(
        pkg == name && want.is_none_or(|v| v == activity),
        "Android 解析的入口与指定组件不符。"
    );
    Ok(activity)
}
pub fn start(device: &mut impl Device, name: &str, entry: &str) -> Result<()> {
    ensure!(valid_package(name), "无效的应用标识。");
    let component = format!("{name}/{}", component(entry, name)?);
    launch(
        device,
        &[
            "-a",
            ACTION,
            "-c",
            LAUNCHER,
            "-f",
            "0x10200000",
            "-n",
            &component,
        ],
    )
}
pub fn incoming(device: &mut impl Device, slot: &str) -> Result<()> {
    launch(
        device,
        &["-n", "org.bndroid.transfer/.Incoming", "--es", "slot", slot],
    )
}
pub fn home(device: &mut impl Device) -> Result<()> {
    device.shell(&["input", "keyevent", "KEYCODE_HOME"])?;
    Ok(())
}
pub fn select_home(device: &mut impl Device) -> Result<()> {
    let response = device.shell(&[
        "cmd",
        "package",
        "set-home-activity",
        "--user",
        "0",
        HOME_COMPONENT,
    ])?;
    ensure!(
        response.contains("Success"),
        "临时设备未接受 Bndroid 桌面。"
    );
    let entry = device.shell(&[
        "cmd",
        "package",
        "resolve-activity",
        "--brief",
        "--user",
        "0",
        "-a",
        ACTION,
        "-c",
        "android.intent.category.HOME",
    ])?;
    ensure!(
        entry.lines().last() == Some(HOME_COMPONENT),
        "默认桌面与本次构建结果不符。"
    );
    home(device)?;
    wait_focus(device, HOME, 30)?;
    thread::sleep(Duration::from_millis(1400));
    Ok(())
}
pub fn keyboard(device: &mut impl Device) -> Result<()> {
    device.shell(&["ime", "enable", KEYBOARD])?;
    device.shell(&["ime", "set", KEYBOARD])?;
    ensure!(
        device.shell(&["settings", "get", "secure", "default_input_method"])? == KEYBOARD,
        "Android 未能启用 Bndroid 输入法。"
    );
    device.shell(&[
        "settings",
        "put",
        "secure",
        "show_ime_with_hard_keyboard",
        "1",
    ])?;
    Ok(())
}
pub fn orientation(device: &mut impl Device, wide: bool) -> Result<()> {
    let axis = if wide { "9.8:0:0" } else { "0:9.8:0" };
    let reply = device.text(&["emu", "sensor", "set", "acceleration", axis], 12)?;
    ensure!(
        reply.lines().last() == Some("OK"),
        "临时设备无法模拟旋转手机。"
    );
    device.shell(&["wm", "user-rotation", "free"])?;
    for _ in 0..20 {
        if device.shell(&["wm", "user-rotation"])? == "free" {
            let result = device.text(&["emu", "sensor", "get", "acceleration"], 12)?;
            if result
                .lines()
                .filter_map(|s| s.strip_prefix("acceleration = "))
                .any(|s| {
                    let fields: Vec<_> = s.trim().split(':').collect();
                    fields.len() == 3
                        && fields.iter().zip(axis.split(':')).all(|(f, expected)| {
                            f.parse::<f32>()
                                .is_ok_and(|v| (v - expected.parse::<f32>().unwrap()).abs() < 0.01)
                        })
                })
            {
                return Ok(());
            }
        }
        thread::sleep(Duration::from_millis(150))
    }
    bail!("临时设备未接受屏幕方向偏好。")
}

pub fn launch_camera(device: &mut impl Device) -> Result<(String, String)> {
    let info = device.shell(&[
        "cmd",
        "package",
        "resolve-activity",
        "--brief",
        "-a",
        CAMERA,
    ])?;
    let target = info.lines().last().context("设备未安装系统相机。")?;
    let pair = parse_component(target)?;
    ensure!(
        matches!(
            pair.0.as_str(),
            "com.android.camera2" | "com.google.android.GoogleCamera" | "com.android.camera"
        ),
        "该系统映像没有匹配的相机应用。"
    );
    launch(device, &["-a", CAMERA, "-n", target])?;
    Ok(pair)
}
pub fn facing(data: &str) -> std::collections::BTreeMap<u32, &str> {
    let mut devices = std::collections::BTreeMap::new();
    let mut camera = None;
    for line in data.lines() {
        if line.starts_with("==") {
            camera = line
                .strip_prefix("== Camera HAL device ")
                .and_then(|s| s.strip_suffix(") static information: =="))
                .and_then(|s| s.split_once(" (v"))
                .and_then(|(id, _)| id.rsplit_once('/'))
                .and_then(|(_, v)| v.parse::<u32>().ok());
        } else if let Some(value) = line.trim().strip_prefix("Facing: ")
            && matches!(value, "Front" | "Back")
            && let Some(id) = camera.take()
        {
            devices.insert(id, value);
        }
    }
    devices
}
fn both_lenses(data: &str) -> bool {
    let devices = facing(data);
    devices.values().any(|d| *d == "Front") && devices.values().any(|d| *d == "Back")
}
pub fn lenses(device: &mut impl Device) -> Result<()> {
    for _ in 0..8 {
        if both_lenses(&device.shell_timeout(&["dumpsys", "media.camera"], 20)?) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(450))
    }
    bail!("Android 没有识别两枚虚拟镜头。")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_requires_the_current_window_and_owner() {
        assert_eq!(
            focus(
                "mFocusedApp=Window{abcd u0 com.other/.C}\n mCurrentFocus=Window{fae9 u0 org.notes/.Main$Detail}"
            ),
            Some(("org.notes".to_owned(), "org.notes.Main$Detail".to_owned()))
        );
        for line in [
            "mCurrentFocus=Window{f u1 pkg.app/.Home}",
            "mCurrentFocus=Window{f u0 org.app/../Home}",
            "title=mCurrentFocus=Window{f u0 org.app/.Main}",
        ] {
            assert_eq!(focus(line), None)
        }
        assert!(component("org.bad name.A", "org.a").is_err());
    }
    #[test]
    fn two_distinct_lens_entries() {
        let status = "== Camera HAL device test/0 (v3.5) static information: ==\n Facing: Back\n== Camera HAL device test/1 (v3.5) static information: ==\n Facing: Front";
        assert!(both_lenses(status));
        assert!(!both_lenses(&status.replace("test/1", "test/0")));
        assert!(!both_lenses(&status.replace("Front", "Back")));
    }
}
