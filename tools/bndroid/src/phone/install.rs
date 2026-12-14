//! Session-local package admission and delivery. Check an entire batch
//! before installing the first package. Charge partial installs immediately.
use super::{
    device::{self, Device, HOME, NOTES, TRANSFER},
    files::{local, path_str},
};
use crate::{
    apps::{self, App},
    avd::Sdk,
    packages::{self, Package, Profile},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

const GIB: u64 = 1024 * 1024 * 1024;
const LIMIT: usize = 16;

#[derive(Debug)]
pub struct Installed {
    pub name: String,
    pub version: u64,
    pub entry: String,
}
pub struct Catalog {
    pub apps: Vec<Installed>,
    remaining: u64,
}
impl Default for Catalog {
    fn default() -> Self {
        Self {
            apps: vec![],
            remaining: 2 * GIB,
        }
    }
}
fn stage(sdk: &Sdk, root: &Path, path: &Path, locale: &str, remaining: u64) -> Result<Package> {
    fs::create_dir(root)?;
    packages::Request {
        source: local(path)?,
        folder: root.into(),
        tools: sdk.root.join("build-tools/36.1.0"),
        profile: Profile::Sdk,
        locale: locale.into(),
        remaining,
        expansions: true,
    }
    .stage()
}
fn charge(app: &Package) -> u64 {
    app.base.size
        + app.parts.iter().map(|p| p.file.size).sum::<u64>()
        + app.expansions.iter().map(|p| p.file.size).sum::<u64>()
}
impl Catalog {
    pub fn stage(
        &self,
        sdk: &Sdk,
        root: &Path,
        paths: &[PathBuf],
        locale: &str,
    ) -> Result<Vec<Package>> {
        ensure!(
            self.apps.len() + paths.len() <= LIMIT,
            "本次最多可安装 {LIMIT} 个外部应用。"
        );
        let mut remaining = self.remaining;
        let mut seen = [HOME, NOTES, TRANSFER]
            .into_iter()
            .map(String::from)
            .collect::<BTreeSet<_>>();
        seen.extend(self.apps.iter().map(|a| a.name.clone()));
        let mut batch = Vec::new();
        for (i, path) in paths.iter().enumerate() {
            let path = local(path)?;
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            ensure!(
                path.is_dir() || matches!(ext.as_str(), "apk" | "apks" | "apkm" | "xapk"),
                "请选择已签名 APK、分包目录、APKS、XAPK 或 APKM。"
            );
            let app = stage(
                sdk,
                &root.join(format!("package-{i:02}")),
                &path,
                locale,
                remaining,
            )?;
            let name = &app.identity.package;
            ensure!(
                seen.insert(name.clone()),
                "本次会话已包含 {name}，请勿重复安装。"
            );
            if !app.identity.launch.is_empty() {
                device::component(&app.identity.launch, name)?;
            }
            remaining = remaining
                .checked_sub(charge(&app))
                .context("APK 和扩展包合计最多 2 GiB。")?;
            println!(
                "已校验  {name}  ·  {} 个安装文件  ·  SHA-256 {}",
                1 + app.parts.len(),
                app.install_sha256
            );
            if !app.expansions.is_empty() {
                println!(
                    "另有 {} 个 OBB 文件。APK 签名不覆盖扩展数据，请仅使用可信来源。",
                    app.expansions.len()
                )
            }
            batch.push(app)
        }
        Ok(batch)
    }
    pub fn add(
        &mut self,
        device: &mut impl Device,
        builtins: &[Package],
        extra: &[Package],
    ) -> Result<()> {
        let installed = device.shell(&["pm", "list", "packages", "--user", "0"])?;
        preflight(
            &installed,
            builtins
                .iter()
                .chain(extra)
                .map(|a| a.identity.package.as_str()),
        )?;
        for package in builtins {
            install(device, package)?;
        }
        for package in extra {
            install(device, package)?;
            let id = &package.identity;
            self.remaining = self
                .remaining
                .checked_sub(charge(package))
                .context("安装超出设备限制。")?;
            self.apps.push(Installed {
                name: id.package.clone(),
                version: id.version,
                entry: id.launch.clone(),
            });
            // Installation is committed even if a later expansion transfer fails.
            if !package.expansions.is_empty() {
                let folder = format!("/sdcard/Android/obb/{}", id.package);
                device.shell(&["mkdir", "-p", &folder])?;
                for entry in &package.expansions {
                    entry.verify(&id.package, id.version)?;
                    let path = format!("{folder}/{}", entry.name);
                    device.shell(&["test", "!", "-e", &path])?;
                    device.raw(
                        &["push", path_str(&entry.file.path)?, &path],
                        360,
                        &[],
                        None,
                    )?;
                    let hash = device.shell_timeout(&["sha256sum", &path], 180)?;
                    ensure!(
                        hash.split_whitespace()
                            .eq([entry.file.sha256.as_str(), &path]),
                        "设备内 OBB 的内容与本地副本不符。"
                    );
                    println!(
                        "已复制  {}  ·  {} B  ·  SHA-256 {}",
                        entry.name, entry.file.size, entry.file.sha256
                    )
                }
            }
        }
        Ok(())
    }
}
fn preflight<'a>(existing: &str, names: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = existing
        .lines()
        .filter_map(|l| l.strip_prefix("package:"))
        .filter(|p| !p.is_empty() && !p.contains(char::is_whitespace))
        .map(String::from)
        .collect::<BTreeSet<_>>();
    ensure!(!seen.is_empty(), "临时设备未列出任何系统包。");
    for name in names {
        ensure!(
            seen.insert(name.to_owned()),
            "设备已有 {name}，请从应用库打开，不能覆盖现有应用。"
        );
    }
    Ok(())
}
fn install(device: &mut impl Device, app: &Package) -> Result<()> {
    let name = &app.identity.package;
    let command = if app.parts.is_empty() {
        "install"
    } else {
        "install-multiple"
    };
    let mut args = [command, "--no-incremental", "--user", "0"]
        .map(String::from)
        .to_vec();
    for part in std::iter::once(&app.base).chain(app.parts.iter().map(|s| &s.file)) {
        args.push(path_str(&part.path)?.to_owned());
    }
    let out = device.call(args, 300, &[], None)?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || !stdout.lines().any(|l| l.trim() == "Success") {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let error = stderr
            .split(|c: char| c != '_' && !c.is_ascii_uppercase())
            .chain(stdout.split(|c: char| c != '_' && !c.is_ascii_uppercase()))
            .find(|s| s.starts_with("INSTALL_") && s.len() <= 100)
            .unwrap_or("安装服务错误");
        bail!("Android 拒绝安装 {name}  {error}")
    }
    let paths = device.shell(&["pm", "path", "--user", "0", name])?;
    ensure!(
        paths.lines().count() == 1 + app.parts.len()
            && paths.lines().all(|p| p.starts_with("package:/data/app/")),
        "Android 未能核对 {name} 的安装文件。"
    );
    println!("已安装  {name}");
    Ok(())
}

pub fn builtins(sdk: &Sdk, root: &Path, extra: &[Package], transfer: bool) -> Result<Vec<Package>> {
    let pinned = extra
        .iter()
        .map(|a| a.identity.package.to_owned())
        .collect::<Vec<_>>();
    let mut items = vec![
        (App::Home(Some(&pinned)), "home", HOME),
        (App::Notes, "notes", NOTES),
    ];
    if transfer {
        items.push((App::Transfer, "transfer", TRANSFER));
    }
    let mut built = Vec::new();
    for (app, stem, expected) in items {
        apps::build(&sdk.root, root, app)
            .with_context(|| format!("构建临时应用 {expected} 失败。"))?;
        let package = stage(
            sdk,
            &root.join(format!("verified-{stem}")),
            &root.join(format!("{stem}.apk")),
            "en-US",
            GIB,
        )?;
        ensure!(
            package.identity.package == expected
                && package.signers.as_slice() == [super::samples::LOCAL_SIGNER],
            "内置应用身份不符。"
        );
        built.push(package)
    }
    Ok(built)
}
pub fn receipt(app: &Package) -> Value {
    let mut record = json!({"package":app.identity.package,"version":app.identity.version.to_string(),"install_sha256":app.install_sha256,
        "signers":app.signers,"parts":1+app.parts.len()});
    if !app.expansions.is_empty() {
        record["expansions"] = Value::Array(
            app.expansions
                .iter()
                .map(|a| json!({"name":a.name,"size":a.file.size,"sha256":a.file.sha256}))
                .collect(),
        )
    }
    record
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_replace_or_duplicate_a_batch() {
        let os = "package:android\npackage:com.android.launcher3";
        assert!(preflight(os, ["demo.apk", "com.android.launcher3"].into_iter()).is_err());
        assert!(preflight(os, ["a.b", "a.b"].into_iter()).is_err());
        assert!(preflight("", ["a.b"].into_iter()).is_err());
        preflight(os, ["a.b", "b.c"].into_iter()).unwrap();
    }
    #[test]
    fn paths_must_be_bounded_before_staging() {
        let sdk = Sdk {
            root: "/absent".into(),
            image: "/absent".into(),
        };
        let temp = tempfile::tempdir().unwrap();
        let app = Catalog::default();
        assert!(
            app.stage(
                &sdk,
                temp.path(),
                &vec![PathBuf::from("x.apk"); LIMIT + 1],
                "en-US"
            )
            .unwrap_err()
            .to_string()
            .contains("16")
        );
    }
}
