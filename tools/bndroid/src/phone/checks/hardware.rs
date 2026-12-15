//! Hardware journeys run only in a new, owned AVD with a package compiled
//! locally in Prepared::new. No live microphone, USB device or carrier.
use super::{Device, Report, camera, ms, tree, ui};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;

const APP: &str = "org.bndroid.device";
const MAIN: &str = "org.bndroid.device.DeviceActivity";
const CAMERA: &str = "org.bndroid.device.CameraActivity";
const AUDIO: &str = "org.bndroid.device.VoiceActivity";
const DIAL: &str = "org.bndroid.device.DialActivity";
const FIX: &str = "org.bndroid.device.PositionActivity";

fn press(d: &mut impl Device, entry: &str, id: &str) -> Result<()> {
    let node = ui::locate(d, APP, id, true)?;
    ensure!(node.clickable && node.upright, "不可点击的硬件控件 {id}");
    ui::activity(d, APP, entry)?;
    ui::press(d, &node)?;
    ms(490);
    Ok(())
}

fn back(d: &mut impl Device, entry: &str) -> Result<()> {
    ui::activity(d, APP, entry)?;
    d.shell(&["input", "keyevent", "KEYCODE_BACK"])?;
    ms(690);
    ui::activity(d, APP, MAIN)
}

fn lens(d: &mut impl Device, side: &str) -> Result<()> {
    for _ in 0..14 {
        let data = d.shell_timeout(&["dumpsys", "media.camera"], 20)?;
        if camera::client(&data, APP) == Some(side) {
            ms(850);
            ui::activity(d, APP, CAMERA)?;
            ui::locate(d, APP, "camera_shutter", true)?;
            return Ok(());
        }
        ms(350);
    }
    bail!("Bndroid 未能取得虚拟镜头 {side}。")
}

pub fn camera_access(d: &mut impl Device, target: &str, entry: &str) -> Result<()> {
    ensure!(target == APP && entry == CAMERA, "相机入口与本地构建不符。");
    ensure!(
        d.shell(&[
            "pm",
            "grant",
            "--user",
            "0",
            APP,
            "android.permission.CAMERA"
        ])?
        .is_empty(),
        "虚拟镜头不可用。"
    );
    Ok(())
}

pub fn optics(d: &mut impl Device, r: &mut Report, standalone: bool) -> Result<()> {
    if !standalone {
        press(d, MAIN, "camera")?;
    }
    for (side, screen, tag) in [
        ("Back", "rear", "rear_photo"),
        ("Front", "front", "front_photo"),
    ] {
        if side == "Front" {
            press(d, CAMERA, "camera_lens")?;
        }
        lens(d, side)?;
        r.screen(d, screen, APP)?;
        let pixels = r.picture(screen)?;
        ensure!(
            pixels
                .rgb
                .chunks_exact(3)
                .skip(400 * 720)
                .take(700 * 720)
                .filter(|p| p.iter().any(|&c| c > 22))
                .count()
                > 45_000,
            "取景器缺少有效画面。"
        );
        ui::activity(d, APP, CAMERA)?;
        ui::tap(d, (358, 710))?;
        ms(680);
        let before = camera::images(d, APP)?;
        press(d, CAMERA, "camera_shutter")?;
        camera::new_photo(d, r, APP, before, tag)?;
        r.check(if side == "Back" {
            "camera2-back"
        } else {
            "camera2-front"
        });
        ms(870);
        press(d, CAMERA, "camera_review")?;
        ui::locate(d, APP, "camera_saved", true)?;
        r.screen(
            d,
            if side == "Back" {
                "rear-review"
            } else {
                "front-review"
            },
            APP,
        )?;
        press(d, CAMERA, "close")?;
        lens(d, side)?;
    }
    ensure!(
        r.data["rear_photo"]["sha256"] != r.data["front_photo"]["sha256"],
        "前后镜头照片重复。"
    );
    if standalone {
        r.check("camera-switch");
        r.check("camera-review");
        r.data["photo"] = r.data["rear_photo"].clone();
        ui::activity(d, APP, CAMERA)?;
        d.shell(&["input", "keyevent", "KEYCODE_BACK"])?;
        super::wait_focus(d, super::HOME, 15)?;
    } else {
        back(d, CAMERA)?;
    }
    let active = d.shell_timeout(&["dumpsys", "media.camera"], 20)?;
    ensure!(
        !active.contains("Client Package Name: org.bndroid.device,"),
        "退出后相机仍然在使用。"
    );
    r.check("camera2-review-release");
    Ok(())
}

fn voice(d: &mut impl Device, r: &mut Report) -> Result<()> {
    press(d, MAIN, "voice")?;
    r.screen(d, "recorder", APP)?;
    // The live waveform and elapsed counter prevent UIAutomator from
    // reaching an idle state. Both labels share the same fixed control.
    let toggle = ui::locate(d, APP, "voice_record", true)?;
    ensure!(toggle.upright && toggle.clickable, "未找到录音按键。");
    ui::activity(d, APP, AUDIO)?;
    ui::press(d, &toggle)?;
    ms(3350);
    r.screen(d, "recording", APP)?;
    ui::activity(d, APP, AUDIO)?;
    ui::press(d, &toggle)?;
    ms(960);
    ui::locate(d, APP, "voice_saved", true)?;
    r.screen(d, "recorded", APP)?;
    r.check("aac-clip");
    press(d, AUDIO, "voice_play")?;
    ms(380);
    let output = d.shell_timeout(&["dumpsys", "audio"], 20)?;
    let uid = d.shell(&["cmd", "package", "list", "packages", "-U", APP])?;
    let account = uid
        .trim()
        .strip_prefix("package:org.bndroid.device uid:")
        .context("没有找到录音应用的 UID。")?
        .parse::<u32>()?;
    ensure!(
        output
            .lines()
            .any(|line| line.contains(&format!("u/pid:{account}/"))
                && line.contains("state:started")),
        "系统未确认录音播放。"
    );
    r.screen(d, "playing", APP)?;
    back(d, AUDIO)?;
    r.check("aac-playback");
    Ok(())
}

fn position(d: &mut impl Device, r: &mut Report) -> Result<()> {
    d.shell(&[
        "cmd",
        "location",
        "set-location-enabled",
        "true",
        "--user",
        "0",
    ])?;
    d.text(&["emu", "geo", "fix", "139.6503", "35.6762"], 10)?;
    press(d, MAIN, "position")?;
    press(d, FIX, "position_locate")?;
    for _ in 0..5 {
        let result = d.text(&["emu", "geo", "fix", "139.6503", "35.6762"], 10)?;
        ensure!(
            result.lines().any(|line| line == "OK"),
            "虚拟位置注入失败。"
        );
        ms(750);
        let entries = tree(d)?;
        let read = |id: &str| -> Option<f64> {
            ui::resource(&entries, APP, id, true)
                .ok()?
                .text
                .strip_suffix('°')?
                .parse()
                .ok()
        };
        if read("position_lat").is_some_and(|x| (x - 35.6762).abs() < 0.0001)
            && read("position_lon").is_some_and(|x| (x - 139.6503).abs() < 0.0001)
        {
            ui::activity(d, APP, FIX)?;
            back(d, FIX)?;
            r.check("synthetic-location");
            return Ok(());
        }
    }
    bail!("定位结果与临时模拟位置不符。")
}

fn radio(d: &mut impl Device, slot: Option<usize>, expected: u8) -> Result<usize> {
    for _ in 0..12 {
        let state = d.shell_timeout(&["dumpsys", "telephony.registry"], 20)?;
        let states = state
            .lines()
            .filter_map(|line| line.trim().strip_prefix("mCallState="))
            .map(str::parse::<u8>)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut matching = states.iter().enumerate().filter(|(_, v)| **v == expected);
        if let Some((index, _)) = matching.next()
            && slot.is_none()
            && matching.next().is_none()
        {
            return Ok(index);
        }
        if let Some(index) = slot
            && states.get(index) == Some(&expected)
        {
            return Ok(index);
        }
        ms(530);
    }
    bail!("系统未进入预期的模拟电话状态 {expected}。")
}

fn telecom(d: &mut impl Device, r: &mut Report) -> Result<()> {
    press(d, MAIN, "phone")?;
    let buttons = tree(d)?;
    for digit in ["5", "0", "8"] {
        let node = ui::exactly(&buttons, APP, digit, |n| n.clickable && n.text == digit)?;
        ui::activity(d, APP, DIAL)?;
        ui::press(d, node)?;
    }
    ensure!(
        ui::locate(d, APP, "dial_digits", true)?.text == "508",
        "号码输入不符。"
    );
    press(d, DIAL, "dial_erase")?;
    ensure!(
        ui::locate(d, APP, "dial_digits", true)?.text == "50",
        "退格失败。"
    );
    back(d, DIAL)?;
    r.check("keypad");
    // Virtual modem only. Never grant CALL_PHONE, issue ACTION_CALL,
    // select a SIM, dial a number or accept calls on the user's phone.
    // -net none remains in force. Enable only the virtual modem,
    // without Wi-Fi or mobile data, for the duration of this journey.
    let result = virtual_line(d, r);
    let restore = d.shell(&["cmd", "connectivity", "airplane-mode", "enable"]);
    result?;
    restore?;
    Ok(())
}

fn virtual_line(d: &mut impl Device, r: &mut Report) -> Result<()> {
    d.shell(&["cmd", "connectivity", "airplane-mode", "disable"])?;
    d.shell(&["svc", "wifi", "disable"])?;
    d.shell(&["svc", "data", "disable"])?;
    ms(4100);
    ensure!(
        matches!(
            d.shell(&["settings", "get", "global", "wifi_on"])?.as_str(),
            "0" | "3"
        ) && d.shell(&["settings", "get", "global", "mobile_data"])? == "0",
        "未能关闭虚拟设备的数据连接。"
    );
    let result = d.text(&["emu", "gsm", "call", "5550108"], 12)?;
    ensure!(result.lines().any(|l| l == "OK"), "模拟来电失败。");
    let check = (|| -> Result<usize> {
        ms(1200);
        let list = d.text(&["emu", "gsm", "list"], 12)?;
        println!(
            "虚拟调制解调器  {}",
            list.chars().take(128).collect::<String>()
        );
        let slot = radio(d, None, 1)?;
        r.check("virtual-ring");
        let accepted = d.text(&["emu", "gsm", "accept", "5550108"], 12)?;
        ensure!(accepted.lines().any(|l| l == "OK"), "虚拟接听失败。");
        ms(1100);
        radio(d, Some(slot), 2)?;
        r.check("virtual-active");
        Ok(slot)
    })();
    let cancel = d.text(&["emu", "gsm", "cancel", "5550108"], 12)?;
    let slot = check?;
    ensure!(cancel.lines().any(|l| l == "OK"), "虚拟挂断失败。");
    ms(1000);
    radio(d, Some(slot), 0)?;
    r.check("virtual-idle");
    Ok(())
}

pub fn capture(d: &mut impl Device, r: &mut Report) -> Result<()> {
    ui::activity(d, APP, MAIN)?;
    r.data["simulation"] = json!({"microphone":"no-host-input","lenses":"virtual","location":"synthetic","telephony":"emulator-only"});
    for permission in [
        "CAMERA",
        "RECORD_AUDIO",
        "ACCESS_COARSE_LOCATION",
        "ACCESS_FINE_LOCATION",
    ] {
        let result = d.shell(&[
            "pm",
            "grant",
            "--user",
            "0",
            APP,
            &format!("android.permission.{permission}"),
        ])?;
        ensure!(result.is_empty(), "授权临时硬件演示失败。");
    }
    println!("验证模拟拨号键盘与虚拟来电，不连接运营商。");
    telecom(d, r).context("虚拟电话")?;
    ms(850);
    super::device::start(d, APP, MAIN)?;
    super::wait_focus(d, APP, 12)?;
    println!("验证 Bndroid Camera2 双镜头、照片和资源回收。");
    optics(d, r, false).context("自研相机")?;
    println!("验证临时录音文件和系统音频播放。");
    voice(d, r).context("录音与播放")?;
    println!("验证模拟 GPS 与界面坐标。");
    position(d, r).context("单次定位")?;

    Ok(())
}
