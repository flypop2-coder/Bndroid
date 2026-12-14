//! Pure configuration, shared by interactive and headless sessions.
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    fs,
    io::Write,
    net::{Ipv4Addr, TcpListener},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub locale: String,
    pub headless: bool,
    pub online: bool,
    pub camera: bool,
    pub poster: Option<PathBuf>,
}
pub(super) fn device_name() -> Result<String> {
    let id = getrandom::u64().map_err(|_| anyhow::anyhow!("无法为本次临时设备创建独立名称。"))?;
    Ok(format!("Bndroid{id:016x}"))
}
pub(super) fn free_port() -> Result<u16> {
    (5554..=5584)
        .rev()
        .step_by(2)
        .find(|port| {
            let Ok(_console) = TcpListener::bind((Ipv4Addr::LOCALHOST, *port)) else {
                return false;
            };
            TcpListener::bind((Ipv4Addr::LOCALHOST, *port + 1)).is_ok()
        })
        .context("找不到可用的模拟器端口。")
}
fn path(value: &Path) -> Result<&str> {
    let text = value.to_str().context("无效的模拟器路径。")?;
    ensure!(
        value.is_absolute() && !text.contains(['\r', '\n', '\0']),
        "无效的模拟器路径。"
    );
    Ok(text)
}
fn valid_name(name: &str) -> bool {
    name.strip_prefix("Bndroid").is_some_and(|id| {
        id.len() == 16
            && id
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    })
}
impl Options {
    fn cameras(&self) -> (&'static str, &'static str) {
        if self.camera {
            ("virtualscene", "emulated")
        } else {
            ("none", "none")
        }
    }
    pub(super) fn configure(&self, root: &Path, name: &str, image: &Path) -> Result<()> {
        ensure!(valid_name(name), "无效的临时设备名称。");
        let folder = root.join(format!("{name}.avd"));
        let avd = path(&folder)?;
        let image = path(image)?;
        let (back, front) = self.cameras();
        fs::DirBuilder::new().mode(0o700).create(&folder)?;
        writeln!(
            fs::File::create_new(root.join(format!("{name}.ini")))?,
            "avd.ini.encoding=UTF-8\npath={avd}"
        )?;
        let config = format!(
            "AvdId={name}
avd.ini.displayname={name}
avd.ini.encoding=UTF-8
abi.type=arm64-v8a
hw.cpu.arch=arm64
hw.cpu.ncore=4
hw.ramSize=3072
hw.gpu.enabled=yes
hw.gpu.mode=swiftshader
hw.lcd.width=720
hw.lcd.height=1600
hw.lcd.density=320
hw.keyboard=yes
hw.mainKeys=no
hw.sdCard=no
hw.camera.back={back}
hw.camera.front={front}
hw.audioInput=no
hw.battery=yes
PlayStore.enabled=false
disk.dataPartition.size=6G
fastboot.forceColdBoot=yes
image.sysdir.1={image}/
showDeviceFrame=no
"
        );
        fs::File::create_new(folder.join("config.ini"))?.write_all(config.as_bytes())?;
        Ok(())
    }
    pub(super) fn arguments(&self, name: &str, port: u16) -> Result<Vec<String>> {
        ensure!(
            valid_name(name) && (5554..=5584).contains(&port) && port.is_multiple_of(2),
            "无效的临时设备配置。"
        );
        ensure!(
            matches!(self.locale.as_str(), "zh-CN" | "en-US" | "ja-JP" | "ko-KR"),
            "不支持该系统语言。"
        );
        let (rear, front) = self.cameras();
        let port = port.to_string();
        let mut args = vec![
            "-avd",
            name,
            "-port",
            &port,
            "-no-snapshot",
            "-no-cache",
            "-no-boot-anim",
            "-gpu",
            "swiftshader",
            "-camera-back",
            rear,
            "-camera-front",
            front,
            "-read-only",
            "-no-metrics",
        ];
        let wall;
        if let Some(p) = &self.poster {
            ensure!(
                self.camera
                    && matches!(
                        p.file_name().and_then(|n| n.to_str()),
                        Some("poster.jpg" | "poster.png")
                    ),
                "仅支持暂存的虚拟场景海报。"
            );
            wall = format!("wall={}", path(p)?);
            args.extend(["-virtualscene-poster", &wall]);
        }
        if self.headless {
            args.extend(["-no-window", "-no-audio"])
        }
        args.extend(["-feature", "-Uwb"]);
        if !self.online {
            args.extend([
                "-feature",
                "-WiFiPacketStream",
                "-netsim-args",
                "--debug-no-network --debug-no-wmedium",
                "-qemu",
                "-net",
                "none",
            ])
        }
        Ok(args.into_iter().map(str::to_owned).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NAME: &str = "Bndroid0123456789abcdef";
    fn options() -> Options {
        Options {
            locale: "ko-KR".to_owned(),
            headless: true,
            online: false,
            camera: false,
            poster: None,
        }
    }
    #[test]
    fn disposable_and_scoped() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let image = Path::new("/sdk/image");
        let opts = options();
        for bad in ["../other", "Bndroid123", "Bndroid0123456789abcdeG"] {
            assert!(opts.configure(root, bad, image).is_err())
        }
        assert!(
            opts.configure(root, NAME, Path::new("/sdk\ninvalid"))
                .is_err()
        );
        opts.configure(root, NAME, image).unwrap();
        assert!(opts.configure(root, NAME, image).is_err());
        let dir = root.join(format!("{NAME}.avd"));
        let ini = fs::read_to_string(root.join(format!("{NAME}.ini"))).unwrap();
        assert!(ini.contains(&format!("path={}", dir.display())));
        let config = fs::read_to_string(dir.join("config.ini")).unwrap();
        for value in [
            "image.sysdir.1=/sdk/image/",
            "hw.lcd.height=1600",
            "hw.camera.front=none",
            "hw.audioInput=no",
        ] {
            assert!(config.lines().any(|s| s == value))
        }
        assert!(!config.contains("sdcard.path=") && !config.contains("snapshot.path="));
        let offline = opts.arguments(NAME, 5584).unwrap();
        for flag in [
            "-read-only",
            "-no-window",
            "-no-audio",
            "-no-cache",
            "-no-metrics",
            "-no-snapshot",
        ] {
            assert!(offline.iter().any(|s| s == flag))
        }
        assert!(!offline.iter().any(|s| s == "-change-locale"));
        assert_eq!(&offline[offline.len() - 3..], ["-qemu", "-net", "none"]);
        let visible = Options {
            online: true,
            headless: false,
            ..opts
        }
        .arguments(NAME, 5554)
        .unwrap();
        assert!(!visible.iter().any(|s| s == "-no-window" || s == "-net"));
        assert!(visible.iter().any(|s| s == "-read-only"));
    }
    #[test]
    fn only_synthetic_cameras_and_staged_files() {
        let tmp = tempfile::tempdir().unwrap();
        let mut opts = options();
        opts.poster = Some(tmp.path().join("poster.jpg"));
        assert!(opts.arguments(NAME, 5574).is_err());
        opts.camera = true;
        let output = opts.arguments(NAME, 5574).unwrap();
        assert!(output.contains(&format!("wall={}/poster.jpg", tmp.path().display())));
        opts.configure(tmp.path(), NAME, Path::new("/sdk/image"))
            .unwrap();
        let config = fs::read_to_string(tmp.path().join(format!("{NAME}.avd/config.ini"))).unwrap();
        assert!(
            config.contains(
                "hw.camera.back=virtualscene\nhw.camera.front=emulated\nhw.audioInput=no"
            )
        );
        for bad in ["poster.jpg", "/somewhere/private.png"] {
            opts.poster = Some(bad.into());
            assert!(opts.arguments(NAME, 5574).is_err())
        }
        let bad = r#"{"locale":"ja-JP","camera":"webcam0","online":false,"headless":true}"#;
        assert!(serde_json::from_str::<Options>(bad).is_err());
    }
}
