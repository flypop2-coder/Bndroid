//! Install a normal three-screen APK on a fresh guest. Verify the same
//! sequence through both public callbacks and rendered TextViews.
#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const STEPS: [(&str, &str); 13] = [
    ("open_album", "Album 1"),
    ("open_photo", "Photo 1"),
    ("restore_library", "Library 1 / North"),
    ("open_album", "Album 2"),
    ("open_photo", "Photo 2"),
    ("refresh_album", "Album 3"),
    ("close_album", "Library 1 / North"),
    ("open_album", "Album 4"),
    ("open_photo", "Photo 3"),
    ("refresh_library", "Library 2"),
    ("refresh_library", "Library 3"),
    ("open_album", "Album 5"),
    ("close_album", "Library 3"),
];
const EXPECTED: [&str; 22] = [
    "CREATE Library 1",
    "CREATE Album 1",
    "CREATE Photo 1",
    "DESTROY Photo 1",
    "DESTROY Album 1",
    "REUSE Library 1 / North",
    "CREATE Album 2",
    "CREATE Photo 2",
    "DESTROY Photo 2",
    "DESTROY Album 2",
    "CREATE Album 3",
    "DESTROY Album 3",
    "CREATE Album 4",
    "CREATE Photo 3",
    "DESTROY Photo 3",
    "DESTROY Album 4",
    "DESTROY Library 1",
    "CREATE Library 2",
    "DESTROY Library 2",
    "CREATE Library 3",
    "CREATE Album 5",
    "DESTROY Album 5",
];
fn verify(log: &str) -> Result<()> {
    let callbacks = log
        .lines()
        .filter_map(|line| {
            line.split_once(" tag=bndroid-navigation message=")
                .map(|(_, s)| s)
        })
        .collect::<Vec<_>>();
    ensure!(
        callbacks.starts_with(&EXPECTED) && callbacks[EXPECTED.len()..] == ["DESTROY Library 3"],
        "unexpected Android callbacks {callbacks:?}"
    );
    let transitions = log
        .lines()
        .filter(|line| line.starts_with("APK_CLEAR_TOP "))
        .collect::<Vec<_>>();
    ensure!(
        transitions
            == [
                "APK_CLEAR_TOP seq=1 depth=2 target=0 reuse=1",
                "APK_CLEAR_TOP seq=1 depth=2 target=1 reuse=0",
                "APK_CLEAR_TOP seq=1 depth=2 target=0 reuse=0",
                "APK_CLEAR_TOP seq=1 depth=0 target=0 reuse=0"
            ],
        "unexpected task operations {transitions:?}"
    );
    ensure!(
        log.matches("APK_CLEAR_RECREATED ").count() == 3
            && log.matches("APK_CLEAR_RESUMED ").count() == 3
            && log.matches("PREVIEW_STOPPED_REMOVED ").count() == 4
            && log.contains("APK_LIFECYCLE_COMPLETE ")
            && !log.contains("APK_TASK_REJECTED")
            && !log.contains("APK_CLIENT_DENIED"),
        "task or window cleanup incomplete"
    );
    Ok(())
}
fn capture(root: &Path, apk: &Path, flow: &Path) -> Result<PathBuf> {
    let mut child = Command::new(root.join("Bndroid.command"))
        .args(["--apk"])
        .arg(apk)
        .args(["--capture", "--locale", "en-US", "--flow"])
        .arg(flow)
        .env("PYTHONUNBUFFERED", "1")
        .stdout(Stdio::piped())
        .current_dir(root)
        .spawn()?;
    let mut folder = None;
    for line in BufReader::new(child.stdout.take().context("missing launcher output")?).lines() {
        let line = line?;
        println!("{line}");
        if let Some(path) = line.strip_prefix("Building framework-apk in ") {
            folder = Some(PathBuf::from(path))
        }
    }
    ensure!(child.wait()?.success(), "navigation guest failed");
    let folder = folder.context("no capture directory")?.canonicalize()?;
    ensure!(
        folder.parent() == Some(root.join(".bndroid/art-runtime").canonicalize()?.as_path()),
        "unexpected evidence directory"
    );
    Ok(folder)
}
fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let work = tempfile::Builder::new()
        .prefix("bndroid-navigation-")
        .tempdir()?;
    let built = Command::new("bash")
        .arg(root.join("fixtures/art-runtime/build-app.sh"))
        .arg("--navigation")
        .env("BNDROID_ART_PROBE_DIR", work.path())
        .status()?;
    ensure!(built.success(), "could not build navigation APK");
    let apk = work.path().join("navigation.apk");
    let flow = work.path().join("flow.json");
    let steps = STEPS
        .iter()
        .map(|(tap, text)| json!({"tap":tap,"expect":{"id":"status","text":text}}))
        .collect::<Vec<_>>();
    let plan = json!({"package":"org.bndroid.navigation","component":"org.bndroid.navigation.Library",
        "install_sha256":bndroid_tools::digest(&fs::read(&apk)?),"steps":steps});
    fs::write(&flow, plan.to_string())?;
    let folder = capture(&root, &apk, &flow)?;
    for index in 1..=STEPS.len() {
        ensure!(
            folder.join(format!("step_{index:02}.png")).is_file(),
            "missing step {index}"
        )
    }
    verify(&fs::read_to_string(folder.join("serial.log"))?)?;
    println!(
        "NAVIGATION_OK transitions={} evidence={}",
        STEPS.len(),
        folder.display()
    );
    Ok(())
}
