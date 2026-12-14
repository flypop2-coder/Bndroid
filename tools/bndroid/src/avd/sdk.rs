//! Discovery and environment for a local Android 16 ARM64 SDK.
use anyhow::{Context, Result, bail, ensure};
use rustix::fs::{Access, access};
use serde::Serialize;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Serialize, Clone)]
pub struct Sdk {
    pub root: PathBuf,
    pub image: PathBuf,
}

fn env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}
fn home() -> Result<PathBuf> {
    env_path("HOME").context("未指定用户主目录。")
}
fn absolute(path: PathBuf) -> Result<PathBuf> {
    let path = if let Ok(part) = path.strip_prefix("~") {
        home()?.join(part)
    } else {
        path
    };
    path.canonicalize()
        .with_context(|| format!("无效的 SDK 目录  {}", path.display()))
}
fn executable(path: &Path) -> bool {
    path.is_file() && access(path, Access::EXEC_OK).is_ok()
}

fn validate_image(data: &str) -> Result<()> {
    let get = |key| {
        data.lines()
            .filter_map(|line| line.split_once('='))
            .filter(|(name, _)| name.trim() == key)
            .map(|(_, value)| value.trim())
            .next_back()
    };
    ensure!(
        get("SystemImage.Abi") == Some("arm64-v8a")
            && matches!(get("AndroidVersion.ApiLevel"), Some("36" | "36.1")),
        "请选择 Android 16 / API 36 的 arm64-v8a 系统映像。"
    );
    Ok(())
}
impl Sdk {
    pub fn discover() -> Result<Self> {
        let root = absolute(
            match env_path("ANDROID_SDK_ROOT").or_else(|| env_path("ANDROID_HOME")) {
                Some(root) => root,
                None => home()?.join("Library/Android/sdk"),
            },
        )?;
        let image = absolute(env_path("BNDROID_ANDROID_IMAGE").unwrap_or_else(|| {
            root.join("system-images/android-36.1/google_apis_playstore/arm64-v8a")
        }))?;
        let sdk = Self { root, image };
        sdk.validate()?;
        Ok(sdk)
    }
    fn validate(&self) -> Result<()> {
        let mut missing = Vec::new();
        let props = self.image.join("source.properties");
        for path in [
            &self.root.join("platforms/android-36/android.jar"),
            &props,
            &self.image.join("system.img"),
            &self.image.join("ramdisk.img"),
        ] {
            if !path.is_file() {
                missing.push(path.display().to_string())
            }
        }
        let tools = self.root.join("build-tools/36.1.0");
        for path in [
            self.adb(),
            self.emulator(),
            tools.join("aapt2"),
            tools.join("apksigner"),
            tools.join("zipalign"),
            tools.join("d8"),
        ] {
            if !executable(&path) {
                missing.push(path.display().to_string())
            }
        }
        let path = env::var_os("PATH").unwrap_or_default();
        for name in ["java", "javac", "bash"] {
            if !env::split_paths(&path).any(|dir| executable(&dir.join(name))) {
                missing.push(name.to_owned())
            }
        }
        if !missing.is_empty() {
            bail!(
                "Android SDK 兼容模式缺少以下文件或工具\n{}",
                missing.join("\n")
            )
        }
        validate_image(&fs::read_to_string(props)?)
    }
    fn adb(&self) -> PathBuf {
        self.root.join("platform-tools/adb")
    }
    fn emulator(&self) -> PathBuf {
        self.root.join("emulator/emulator")
    }
    pub(super) fn command(&self, emulator: bool, avd: &Path) -> Command {
        let mut cmd = Command::new(if emulator {
            self.emulator()
        } else {
            self.adb()
        });
        cmd.env_clear()
            .envs(clean(env::vars_os()))
            .env("ANDROID_HOME", &self.root)
            .env("ANDROID_SDK_ROOT", &self.root)
            .env("ANDROID_AVD_HOME", avd);
        cmd
    }
}
fn keep(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    !name.starts_with("BNDROID_APK")
        && !name.starts_with("ADB_")
        && !matches!(
            &*name,
            "ANDROID_SERIAL"
                | "ANDROID_ADB_SERVER_PORT"
                | "ANDROID_AVD_HOME"
                | "ANDROID_LOG_TAGS"
                | "ANDROID_EMULATOR_LAUNCHER_DIR"
                | "BNDROID_INBOX_CHECK"
        )
}
fn clean(
    vars: impl Iterator<Item = (OsString, OsString)>,
) -> impl Iterator<Item = (OsString, OsString)> {
    vars.filter(|(key, _)| keep(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supported_images_only() {
        for api in ["35", "36", "36.1", "37"] {
            for abi in ["arm64-v8a", "x86_64"] {
                let properties =
                    format!("AndroidVersion.ApiLevel={api}\r\nSystemImage.Abi={abi}\r\n");
                assert_eq!(
                    validate_image(&properties).is_ok(),
                    matches!(api, "36" | "36.1") && abi == "arm64-v8a"
                )
            }
        }
    }
    #[test]
    fn no_default_device_or_server_redirect() {
        let vars = [
            "ANDROID_SERIAL",
            "ANDROID_ADB_SERVER_PORT",
            "ANDROID_AVD_HOME",
            "BNDROID_APK_TEST",
            "ADB_SERVER_SOCKET",
            "ADB_VENDOR_KEYS",
            "PATH",
            "JAVA_HOME",
        ]
        .into_iter()
        .map(|key| (key.into(), OsString::new()));
        assert_eq!(
            clean(vars).map(|(k, _)| k).collect::<Vec<_>>(),
            ["PATH", "JAVA_HOME"]
        );
    }
}
