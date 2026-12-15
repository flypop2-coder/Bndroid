//! Bndroid's user-facing command line. The SDK shortcut, terminal and
//! Finder all resolve to the same validated plan before starting a guest.
#![forbid(unsafe_code)]
mod menu;
mod options;
mod route;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use options::Options;
use route::{Plan, Route};
use rustix::io::{FdFlags, fcntl_setfd};
use std::{
    env,
    io::{Seek, Write},
    os::unix::{
        io::AsRawFd,
        process::{CommandExt, ExitStatusExt},
    },
    path::PathBuf,
    process::{Command, ExitCode},
};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("Bndroid checkout")
}

/// Dedicated Finder entry. Both paths always start a visible Bndroid
/// guest. Do not inherit an unattended session's display backend.
#[derive(Parser)]
#[command(
    name = "Bndroid-QEMU.command",
    about = "打开 Bndroid 桌面或 APK，使用 QEMU 临时磁盘"
)]
struct QemuWindow {
    #[arg(value_name = "APK")]
    apk: Option<String>,
    #[arg(long, value_parser=bndroid_tools::LOCALES, default_value="zh-CN")]
    locale: String,
}
impl QemuWindow {
    fn options(self) -> Options {
        Options {
            demo: self.apk.is_none().then(|| "desktop".into()),
            apk: self.apk,
            locale: Some(self.locale),
            ..Default::default()
        }
    }
}
fn arguments(args: Vec<String>) -> Vec<String> {
    let [base, marker, rest @ ..] = args.as_slice() else {
        return args;
    };
    if marker != "--bndroid-sdk-shortcut" {
        return args;
    }
    if rest.is_empty() {
        return vec![base.to_owned(), "--demo".into(), "phone".into()];
    }
    let mut expanded = vec![
        base.to_owned(),
        "--android".into(),
        "--bndroid-keyboard".into(),
    ];
    let mut paths = true;
    for (i, value) in rest.iter().enumerate() {
        if value.starts_with('-') {
            paths = false
        }
        if paths {
            expanded.push(if i == 0 { "--apk" } else { "--install" }.to_owned())
        }
        expanded.push(value.clone());
    }
    expanded
}
fn guide() {
    let repo = root();
    print!("{}", include_str!("guide.txt"));
    for (label, path) in [
        ("详细环境要求", "docs/milestones/androidbox/APK_BINDING.md"),
        ("计算器路径", ".bndroid/demos/OpenCalc.v3.2.1.apk"),
        ("脚本示例", "fixtures/art-runtime/opencalc.json"),
    ] {
        println!("  {label}    {}", repo.join(path).display());
    }
}

// Do not duplicate paths, URL parameters or text in a new process's argv.
// The request descriptor is inherited by one scenario adapter, which closes
// it before starting children. The terminal stays available for user input.
fn execute(plan: Plan, menu: bool) -> Result<u8> {
    execute_with_display(plan, menu, false)
}
fn execute_with_display(plan: Plan, menu: bool, window: bool) -> Result<u8> {
    match plan.route {
        Route::DeviceTree => {
            let file = plan.args["device_tree"]
                .as_str()
                .context("缺少设备树路径")?;
            bndroid_tools::device::inspect(file.as_ref())?;
            return Ok(0);
        }
        Route::DeviceCheck => {
            bndroid_tools::device::check()?;
            return Ok(0);
        }
        Route::DeviceKit => {
            bndroid_tools::apps::device_kit()?;
            return Ok(0);
        }
        Route::Android => {
            bndroid_tools::phone::run(serde_json::from_value(serde_json::Value::Object(
                plan.args,
            ))?)?;
            return Ok(0);
        }
        Route::Menu => {
            menu::Menu::default().run()?;
            return Ok(0);
        }
        Route::Guide => {
            guide();
            return Ok(0);
        }
        _ => {}
    }
    let mut data = tempfile::tempfile()?;
    serde_json::to_writer(&mut data, &plan)?;
    data.flush()?;
    ensure!(
        data.stream_position()? < 1024 * 1024,
        "启动选项总长度超过 1 MiB。"
    );
    data.rewind()?;
    fcntl_setfd(&data, FdFlags::empty())?;
    let mut cmd = Command::new("python3");
    if window {
        cmd.env_remove("BNDROID_QEMU_DISPLAY");
    }
    cmd.arg(root().join("scripts/android_demo.py"))
        .arg("--scenario-fd")
        .arg(data.as_raw_fd().to_string());
    if !menu {
        return Err(cmd.exec()).context("无法启动场景脚本，需要 Python 3.10 或更新版本。");
    }
    let child = cmd
        .status()
        .context("无法启动场景脚本，需要 Python 3.10 或更新版本。")?;
    Ok(child
        .code()
        .unwrap_or_else(|| 128 + child.signal().unwrap_or(1)) as u8)
}

fn main() -> ExitCode {
    let args = env::args_os()
        .map(|s| s.into_string())
        .collect::<Result<Vec<_>, _>>();
    let Ok(args) = args else {
        eprintln!("请选择 UTF-8 编码的路径。");
        return ExitCode::from(2);
    };
    let window = args
        .get(1)
        .is_some_and(|marker| marker == "--bndroid-qemu-window");
    let opts = if window {
        QemuWindow::parse_from(&args[1..]).options()
    } else {
        Options::parse_from(arguments(args))
    };
    let plan = match opts.plan(false) {
        Ok(plan) => plan,
        Err(err) => {
            eprintln!("Bndroid  ·  {err:#}");
            return ExitCode::from(2);
        }
    };
    match execute_with_display(plan, false, window) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("Bndroid  ·  {err:#}");
            ExitCode::FAILURE
        }
    }
}
#[cfg(test)]
mod tests;
