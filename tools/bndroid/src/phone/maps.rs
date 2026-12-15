//! Verified inputs for --demo maps. The host fetches only missing files.
//! The APK runs in a separate AVD with both networks off.
use super::{Options, checks::maps::WORLD, files::path_str};
use crate::{digest, exercise::MAPS_SHA256};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};
use tempfile::NamedTempFile;

const APP: &str = "community/organicmaps-2026.12.02-5-android.apk";
const RELEASE: &str = "https://github.com/organicmaps/organicmaps/releases/download/2026.12.02-5-android/OrganicMaps-26120205-web-release.apk";
const MIRRORS: &[&str] = &[
    "https://omaps.webfreak.org/maps",
    "https://cdn-us4.organicmaps.app/maps",
];

fn cached(path: &Path, urls: &[String], bytes: u64, hash: &str) -> Result<()> {
    if path.try_exists()? {
        ensure!(
            !path.is_symlink() && path.is_file() && path.metadata()?.len() == bytes,
            "本地文件与指定版本不符，原文件已保留。{}",
            path.display()
        );
        return Ok(());
    }
    let parent = path.parent().context("无效的地图缓存路径。")?;
    fs::create_dir_all(parent)?;
    println!(
        "下载 {}  ·  {:.1} MiB",
        path.file_name().unwrap_or_default().to_string_lossy(),
        bytes as f64 / 1048576.
    );
    for url in urls {
        let file = NamedTempFile::new_in(parent)?;
        let child = Command::new("curl")
            .args([
                "--disable",
                "--fail",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--connect-timeout",
                "15",
                "--max-time",
                "5400",
                "--speed-limit",
                "1024",
                "--speed-time",
                "45",
                "--max-filesize",
                &bytes.to_string(),
                "--progress-bar",
                "--output",
                "-",
                "--url",
                url,
            ])
            .stdin(Stdio::null())
            .stdout(file.as_file().try_clone()?)
            .status()
            .context("需要 curl 下载地图演示。")?;
        if !child.success()
            || file.as_file().metadata()?.len() != bytes
            || digest(&fs::read(file.path())?) != hash
        {
            continue;
        }
        file.as_file().sync_all()?;
        file.persist_noclobber(path)
            .context("无法保存地图演示文件。")?;
        return Ok(());
    }
    anyhow::bail!(
        "未能下载或验证指定版本。可将原版文件放在 {}",
        path.display()
    );
}

pub(super) fn inputs(opts: &mut Options, repo: &Path) -> Result<()> {
    let demos = repo.join(".bndroid/demos");
    let apk = demos.join(APP);
    cached(&apk, &[RELEASE.to_owned()], 66_071_726, MAPS_SHA256)?;
    opts.apk = Some(apk);
    for ((name, sha), bytes) in WORLD.into_iter().zip([57_133_940, 8_333_614]) {
        let file = demos.join("atlas").join(name);
        let mirrors = MIRRORS
            .iter()
            .map(|base| format!("{base}/{name}"))
            .collect::<Vec<_>>();
        cached(&file, &mirrors, bytes, sha)?;
        opts.app_file.push(format!("{name}={}", path_str(&file)?));
    }
    println!("Organic Maps  ·  世界概览地图  ·  数据 © OpenStreetMap 贡献者");
    println!("本演示会在临时模拟器中拒绝定位并重新打开地图，可以离线移动和缩放。");
    Ok(())
}
