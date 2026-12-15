//! Read-only, local USB inventory for the Chinese Xiaomi Civi 4 Pro.
//! Keep separate from the AVD transport. There is no arbitrary shell,
//! app management, identifier query or boot/flash operation in this API.
mod tree;
pub use tree::inspect;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    process::{Command, Stdio},
    time::Duration,
};

const PROPERTIES: &[&str] = &[
    "ro.product.brand",
    "ro.product.model",
    "ro.product.device",
    "ro.product.board",
    "ro.board.platform",
    "ro.soc.model",
    "ro.boot.hardware",
    "ro.product.cpu.abilist",
    "ro.build.version.release",
    "ro.build.version.sdk",
    "ro.build.version.incremental",
    "ro.build.version.security_patch",
    "ro.product.first_api_level",
    "ro.vendor.api_level",
    "ro.boot.slot_suffix",
    "ro.boot.dynamic_partitions",
    "ro.virtual_ab.enabled",
    "ro.treble.enabled",
    "ro.boot.flash.locked",
    "ro.boot.verifiedbootstate",
    "ro.boot.vbmeta.device_state",
    "ro.boot.avb_version",
];
const TARGET: &[(&str, &str)] = &[
    ("ro.product.brand", "Xiaomi"),
    ("ro.product.model", "24053PY09C"),
    ("ro.product.device", "chenfeng"),
    ("ro.product.board", "chenfeng"),
    ("ro.board.platform", "pineapple"),
    ("ro.soc.model", "SM8635"),
    ("ro.boot.hardware", "qcom"),
];
const SERVICES: &[&str] = &[
    "phone",
    "telecom",
    "media.camera",
    "media.audio_flinger",
    "audio",
    "location",
];
const FEATURES: &[&str] = &[
    "telephony",
    "telephony.calling",
    "telephony.ims",
    "telephony.gsm",
    "camera.any",
    "camera.front",
    "camera.autofocus",
    "camera.flash",
    "camera.raw",
    "camera.level.full",
    "microphone",
    "location.gps",
    "location.network",
    "sensor.accelerometer",
    "sensor.gyroscope",
    "sensor.compass",
    "sensor.light",
    "sensor.barometer",
];

fn inventory() -> String {
    format!(
        r#"for p in {}; do echo "$p=$(getprop "$p")"; done
echo "kernel=$(uname -r)"
echo "page_size=$(getconf PAGE_SIZE)"
wm size
wm density
for s in {}; do service check "$s"; done
pm list features | grep '^feature:android.hardware\.'"#,
        PROPERTIES.join(" "),
        SERVICES.join(" ")
    )
}

fn report(raw: &str) -> Result<Value> {
    ensure!(raw.len() <= 64 * 1024, "USB 响应过长。");
    let mut props = BTreeMap::new();
    let mut services = BTreeSet::new();
    let mut features = BTreeSet::new();
    for line in raw.lines() {
        if let Some(name) = line.strip_prefix("feature:android.hardware.") {
            if FEATURES.contains(&name) {
                features.insert(name);
            }
            continue;
        }
        if let Some(name) = line
            .strip_prefix("Service ")
            .and_then(|s| s.strip_suffix(": found"))
        {
            if SERVICES.contains(&name) {
                services.insert(name);
            }
            continue;
        }
        let (name, value) = if let Some(v) = line.strip_prefix("Physical size: ") {
            ("size", v)
        } else if let Some(v) = line.strip_prefix("Physical density: ") {
            ("density", v)
        } else if let Some((key, v)) = line.split_once('=') {
            if !PROPERTIES.contains(&key) && !matches!(key, "kernel" | "page_size") {
                continue;
            }
            (key, v)
        } else {
            continue;
        };
        ensure!(
            value.len() <= 128
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" ._+,-/".contains(&b))
                && props.insert(name, value).is_none(),
            "USB 属性无效或重复。"
        );
    }
    ensure!(
        TARGET.iter().all(|(k, v)| props.get(k) == Some(v)),
        "当前设备与小米 Civi 4 Pro 国行版（chenfeng / 24053PY09C）不匹配。"
    );
    let prop = |key: &str| props.get(key).copied().unwrap_or("");
    let api = prop("ro.build.version.sdk")
        .parse::<u32>()
        .context("没有有效的 Android API 等级。")?;
    let unlocked =
        prop("ro.boot.flash.locked") == "0" && prop("ro.boot.vbmeta.device_state") == "unlocked";
    let mut blockers = vec![
        "kernel_target_is_qemu_virt",
        "missing_chenfeng_boot_and_vendor_integration",
        "unverified_modem_camera_audio_gnss_drivers",
    ];
    if !unlocked {
        blockers.push("bootloader_locked_or_unknown");
    }
    let minimum = api >= 31
        && prop("ro.product.cpu.abilist")
            .split(',')
            .any(|abi| abi == "arm64-v8a");
    let declared = |feature: &str, deps: &[&str]| {
        features.contains(feature) && deps.iter().all(|s| services.contains(s))
    };
    Ok(json!({
        "target":"Xiaomi Civi 4 Pro", "properties":props, "features":features, "binder_services":services,
        "android_kit_meets_minimum_sdk_abi":minimum,
        "declarations_and_services":{
            "dialer":declared(if api>=33 {"telephony.calling"} else {"telephony"},&["phone","telecom"]),
            "camera":declared("camera.any",&["media.camera"]),
            "microphone":declared("microphone",&["media.audio_flinger","audio"]),
            "gps":declared("location.gps",&["location"]),
        },
        "functional_tests_run":false, "flash_ready":false, "flash_blockers":blockers,
    }))
}

pub fn check() -> Result<()> {
    let sdk = crate::runtime::sdk_root()?;
    let work = tempfile::tempdir()?;
    let mut adb = Command::new(sdk.join("platform-tools/adb"));
    for key in [
        "ANDROID_SERIAL",
        "ANDROID_ADB_SERVER_ADDRESS",
        "ANDROID_ADB_SERVER_PORT",
        "ADB_SERVER_SOCKET",
    ] {
        adb.env_remove(key);
    }
    adb.args(["-d", "shell", "-T", &inventory()]);
    let result = crate::command::run(
        adb,
        work.path(),
        Stdio::null(),
        Duration::from_secs(45),
        || Ok(()),
    )?
    .context("读取 USB 设备状态超时。")?;
    ensure!(
        result.status.success(),
        "请仅连接一部已授权 USB 调试的小米 Civi 4 Pro。"
    );
    let status = report(std::str::from_utf8(&result.stdout)?)?;
    println!("{}", serde_json::to_string_pretty(&status)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn board() -> String {
        let mut s = String::from("ro.build.version.sdk=35\nro.product.cpu.abilist=arm64-v8a\n");
        for (k, v) in TARGET {
            s.push_str(&format!("{k}={v}\n"))
        }
        s
    }
    #[test]
    fn board_id_alone_is_not_authority_to_flash_or_collect_identifiers() {
        let text = board();
        for key in ["chenfeng", "SM8635", "24053PY09C"] {
            assert!(report(&text.replace(key, "different")).is_err());
        }
        assert!(report(&(text.clone() + "ro.product.model=24053PY09C\n")).is_err());
        let info=report(&(text+"ro.boot.flash.locked=0\nro.boot.vbmeta.device_state=unlocked\nro.serialno=SENSITIVE\nService SENSITIVE: found\nfeature:android.hardware.SENSITIVE\n")).unwrap();
        assert_eq!(info["flash_ready"], false);
        assert_eq!(info["android_kit_meets_minimum_sdk_abi"], true);
        assert!(!info.to_string().contains("SENSITIVE"));
        assert!(!inventory().contains("serial"));
    }

    #[test]
    fn minimums_and_runtime_services_are_separate_checks() {
        let low = board().replace("sdk=35", "sdk=30") + "feature:android.hardware.camera.any\n";
        let a = report(&low).unwrap();
        assert_eq!(a["android_kit_meets_minimum_sdk_abi"], false);
        assert_eq!(a["declarations_and_services"]["camera"], false);
        let b = report(&(low + "Service media.camera: found\n")).unwrap();
        assert_eq!(b["declarations_and_services"]["camera"], true);
        assert_eq!(b["functional_tests_run"], false);
        assert_eq!(b["flash_ready"], false);
    }
}
