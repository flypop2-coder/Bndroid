//! Android-specific startup policy, independent of child processes and the
//! framing used by the host. No install may happen until all checks return.
use super::{config::Options, transport::Connection};
use anyhow::{Context, Result, bail, ensure};
use std::{
    thread,
    time::{Duration, Instant},
};

trait Shell {
    fn query(&mut self, cmd: &str) -> Result<Option<String>>;
    fn run(&mut self, cmd: &str) -> Result<String> {
        self.query(cmd)?.context("临时设备无法完成系统设置。")
    }
    fn wait(&self, ms: u64) -> Result<()>;
}

impl Shell for Connection<'_> {
    fn query(&mut self, cmd: &str) -> Result<Option<String>> {
        Connection::query(self, cmd)
    }
    fn wait(&self, ms: u64) -> Result<()> {
        self.cancel.check()?;
        thread::sleep(Duration::from_millis(ms));
        self.cancel.check()
    }
}

fn language(device: &mut impl Shell, locale: &str) -> Result<()> {
    let mut tag = match locale {
        "zh-CN" => "zh-Hans-CN",
        "en-US" | "ja-JP" | "ko-KR" => locale,
        _ => bail!("不支持该系统语言。"),
    };
    let get = "cmd locale get-device-locale";
    if device.run(get)? == tag {
        return Ok(());
    }
    let available = device.run("cmd locale list-device-locales")?;
    if !available.lines().any(|v| v == tag) {
        ensure!(
            available.lines().any(|v| v == locale),
            "本机 Android 映像缺少 {locale}。"
        );
        tag = locale;
    }
    device.run(&format!("cmd locale set-device-locale {tag}"))?;
    for _ in 0..30 {
        if device.run(get)? == tag {
            return Ok(());
        }
        device.wait(200)?;
    }
    bail!("未能确认 Android 语言 {locale}。")
}

fn offline(device: &mut impl Shell) -> Result<()> {
    for command in [
        "cmd connectivity airplane-mode enable",
        "svc wifi disable",
        "svc data disable",
    ] {
        device.run(command)?;
    }
    for _ in 0..24 {
        if device.run("settings get global airplane_mode_on")? == "1"
            && matches!(
                device.run("settings get global wifi_on")?.as_str(),
                "0" | "3"
            )
        {
            return Ok(());
        }
        device.wait(250)?;
    }
    bail!("未能确认本次临时设备已关闭无线连接，未安装应用。")
}

fn prepare(device: &mut impl Shell, options: &Options) -> Result<()> {
    language(device, &options.locale)?;
    if !options.online {
        offline(device)?
    }
    for command in [
        "input keyevent KEYCODE_WAKEUP",
        "wm dismiss-keyguard",
        "settings put system screen_off_timeout 1800000",
        "settings put system accelerometer_rotation 0",
        "settings put system user_rotation 0",
        "cmd overlay enable-exclusive --category com.android.internal.systemui.navbar.gestural",
    ] {
        device.run(command)?;
    }
    for _ in 0..24 {
        if device.run("settings get secure navigation_mode")? == "2" {
            return Ok(());
        }
        device.wait(250)?;
    }
    bail!("系统映像不支持手势导航。")
}

fn ready(device: &mut impl Shell) -> Result<bool> {
    if device.query("getprop sys.boot_completed")?.as_deref() != Some("1")
        || !device
            .query("pm path android")?
            .is_some_and(|data| data.lines().any(|s| s.starts_with("package:")))
    {
        return Ok(false);
    }
    match device.query("getprop ro.build.version.sdk")?.as_deref() {
        Some("36") => Ok(true),
        None => Ok(false),
        Some(_) => bail!("临时设备系统版本不符。"),
    }
}
pub(super) fn boot(device: &mut Connection<'_>, options: &Options) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(240);
    while Instant::now() < deadline {
        if ready(device)? {
            return prepare(device, options);
        }
        device.wait(1000)?;
    }
    bail!(
        "临时设备未能在四分钟内完成 Android 16 和 {} 的启动。",
        options.locale
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Fake {
        history: Vec<String>,
        tag: String,
        wireless: bool,
        gesture: bool,
    }
    impl Shell for Fake {
        fn query(&mut self, cmd: &str) -> Result<Option<String>> {
            self.history.push(cmd.to_owned());
            if let Some(tag) = cmd.strip_prefix("cmd locale set-device-locale ") {
                self.tag = tag.to_owned()
            }
            Ok(Some(
                match cmd {
                    "cmd locale get-device-locale" => &self.tag,
                    "cmd locale list-device-locales" => "zh-Hans-CN\nko-KR\nen-US",
                    "settings get global airplane_mode_on" => "1",
                    "settings get global wifi_on" if !self.wireless => "3",
                    "settings get secure navigation_mode" if self.gesture => "2",
                    "getprop sys.boot_completed" => "1",
                    "pm path android" => "package:android",
                    "getprop ro.build.version.sdk" => "35",
                    _ => "",
                }
                .to_owned(),
            ))
        }
        fn wait(&self, _ms: u64) -> Result<()> {
            Ok(())
        }
    }
    #[test]
    fn canonical_language_only_when_available() {
        let mut fake = Fake::default();
        language(&mut fake, "zh-CN").unwrap();
        assert_eq!(fake.tag, "zh-Hans-CN");
        assert!(language(&mut fake, "ja-JP").is_err());
        assert_eq!(fake.tag, "zh-Hans-CN");
        language(&mut fake, "ko-KR").unwrap();
        assert_eq!(fake.tag, "ko-KR")
    }
    #[test]
    fn settings_fail_closed() {
        let mut fake = Fake {
            wireless: true,
            ..Default::default()
        };
        assert!(ready(&mut fake).is_err());
        let options = Options {
            locale: "en-US".to_owned(),
            headless: false,
            online: false,
            camera: false,
            poster: None,
        };
        assert!(prepare(&mut fake, &options).is_err());
        assert!(!fake.history.iter().any(|s| s.starts_with("input ")));
        fake.wireless = false;
        assert!(prepare(&mut fake, &options).is_err());
        fake.gesture = true;
        prepare(&mut fake, &options).unwrap();
        fake.history.clear();
        prepare(
            &mut fake,
            &Options {
                online: true,
                ..options
            },
        )
        .unwrap();
        assert!(
            !fake
                .history
                .iter()
                .any(|s| s.starts_with("svc ") || s.starts_with("cmd connectivity"))
        );
    }
}
