//! Install a normal three-screen APK on a fresh guest. Verify the same
//! sequence through both public callbacks and rendered TextViews.
#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use bndroid_tools::{apps, runtime};
use clap::Parser;
use serde_json::{Value, json};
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
const EXPECTED: [&str; 23] = [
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
    "DESTROY Library 3",
];

// Cover a middle window, the root, a missing destination, a second
// instance of the same class, flags with CLEAR_TOP and an already
// visible destination. Finishing the moved windows must reveal each
// original instance in order, including the newly promoted root.
const REORDER: [(&str, &str); 16] = [
    ("open_album", "Album 1"),
    ("open_photo", "Photo 1"),
    ("bring_album", "Album 1 / North"),
    ("close_album", "Photo 1"),
    ("bring_album", "Album 2"),
    ("bring_library", "Library 1 / North"),
    ("close_library", "Album 2"),
    ("close_album", "Photo 1"),
    ("bring_album", "Album 3"),
    ("open_photo", "Photo 2"),
    ("bring_album", "Album 3 / North"),
    ("open_photo", "Photo 3"),
    ("return_album", "Album 3 / North"),
    ("repeat_album", "Album 3 / West"),
    ("close_album", "Photo 2"),
    ("close_photo", "Photo 1"),
];
const MOVED: [&str; 19] = [
    "CREATE Library 1",
    "CREATE Album 1",
    "CREATE Photo 1",
    "REUSE Album 1 / North",
    "DESTROY Album 1",
    "CREATE Album 2",
    "REUSE Library 1 / North",
    "DESTROY Library 1",
    "DESTROY Album 2",
    "CREATE Album 3",
    "CREATE Photo 2",
    "REUSE Album 3 / North",
    "CREATE Photo 3",
    "DESTROY Photo 3",
    "REUSE Album 3 / North",
    "REUSE Album 3 / West",
    "DESTROY Album 3",
    "DESTROY Photo 2",
    "DESTROY Photo 1",
];

#[derive(Parser)]
struct Options {
    /// Use Android SDK as the reference implementation for the same UI assertions.
    #[arg(long)]
    sdk: bool,
    /// Exercise REORDER_TO_FRONT, including promotion of a new task root.
    #[arg(long)]
    reorder: bool,
}

fn verify(log: &str, reorder: bool) -> Result<()> {
    let callbacks = log
        .lines()
        .filter_map(|line| {
            line.split_once(" tag=bndroid-navigation message=")
                .map(|(_, s)| s)
        })
        .collect::<Vec<_>>();
    ensure!(
        callbacks == if reorder { &MOVED[..] } else { &EXPECTED[..] },
        "unexpected Android callbacks {callbacks:?}"
    );
    let transitions = log
        .lines()
        .filter(|line| line.starts_with("APK_CLEAR_TOP "))
        .collect::<Vec<_>>();
    ensure!(
        log.contains("APK_LIFECYCLE_COMPLETE ")
            && !log.contains("APK_TASK_REJECTED")
            && !log.contains("APK_CLIENT_DENIED"),
        "task or window cleanup incomplete"
    );
    let moves = log
        .lines()
        .filter(|line| line.starts_with("APK_REORDER_BEGIN "))
        .collect::<Vec<_>>();
    if reorder {
        ensure!(
            moves
                == [
                    "APK_REORDER_BEGIN seq=1 depth=2 target=1",
                    "APK_REORDER_BEGIN seq=1 depth=2 target=0",
                    "APK_REORDER_BEGIN seq=1 depth=2 target=1"
                ]
                && log.matches("PREVIEW_WINDOW_MOVED ").count() == 3
                && log.matches("APK_REORDER_RESUMED ").count() == 3,
            "unexpected moves {moves:?}"
        );
        ensure!(
            transitions == ["APK_CLEAR_TOP seq=1 depth=3 target=2 reuse=1"]
                && log.matches("APK_NEW_INTENT seq=1 depth=2 step=10").count() == 1,
            "incorrect flag precedence or duplicate top Activity"
        );
        return Ok(());
    }
    ensure!(
        moves.is_empty()
            && transitions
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
            && log.matches("PREVIEW_STOPPED_REMOVED ").count() == 4,
        "task or window cleanup incomplete"
    );
    Ok(())
}
fn capture(root: &Path, apk: &Path, flow: &Path, sdk: bool) -> Result<PathBuf> {
    let mut cmd = Command::new(root.join("Bndroid.command"));
    let (prefix, base) = if sdk {
        cmd.arg("--android");
        ("本次 SDK 截图记录  ", ".bndroid/android-sdk")
    } else {
        ("Building framework-apk in ", ".bndroid/art-runtime")
    };
    let mut child = cmd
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
        if let Some(path) = line.strip_prefix(prefix) {
            folder = Some(PathBuf::from(path))
        }
    }
    ensure!(child.wait()?.success(), "navigation guest failed");
    let folder = folder.context("no capture directory")?.canonicalize()?;
    ensure!(
        folder.parent() == Some(root.join(base).canonicalize()?.as_path()),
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
    let options = Options::parse();
    let sequence = if options.reorder {
        &REORDER[..]
    } else {
        &STEPS[..]
    };
    apps::build(&runtime::sdk_root()?, work.path(), apps::App::Navigation)?;
    let apk = work.path().join("navigation.apk");
    let flow = work.path().join("flow.json");
    let steps = sequence
        .iter()
        .map(|(tap, text)| json!({"tap":tap,"expect":{"id":"status","text":text}}))
        .collect::<Vec<_>>();
    let plan = json!({"package":"org.bndroid.navigation","component":"org.bndroid.navigation.Library",
        "install_sha256":bndroid_tools::digest(&fs::read(&apk)?),"steps":steps});
    fs::write(&flow, plan.to_string())?;
    let folder = capture(&root, &apk, &flow, options.sdk)?;
    let join = if options.sdk { '-' } else { '_' };
    for index in 1..=sequence.len() {
        ensure!(
            folder.join(format!("step{join}{index:02}.png")).is_file(),
            "missing step {index}"
        )
    }
    if options.sdk {
        let state: Value = serde_json::from_slice(&fs::read(folder.join("session.json"))?)?;
        ensure!(
            state["status"] == "ok"
                && state["component"] == plan["component"]
                && state["steps"] == json!(sequence.len())
                && state["checks"]
                    .as_array()
                    .is_some_and(|a| a.contains(&json!("flow"))),
            "incomplete SDK flow"
        );
    } else {
        verify(
            &fs::read_to_string(folder.join("serial.log"))?,
            options.reorder,
        )?;
    }
    println!(
        "NAVIGATION_OK transitions={} evidence={}",
        sequence.len(),
        folder.display()
    );
    Ok(())
}
