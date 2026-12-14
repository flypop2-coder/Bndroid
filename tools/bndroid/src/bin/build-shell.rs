//! Entry for existing fixture builders. The same functions are used in-process by SDK Home.
#![forbid(unsafe_code)]
use anyhow::{Context, Result, bail};
use bndroid_tools::apps::{self, App};
use std::{env, path::PathBuf};

fn main() -> Result<()> {
    let sdk = match env::var_os("ANDROID_SDK_ROOT")
        .or_else(|| env::var_os("ANDROID_HOME"))
        .filter(|path| !path.is_empty())
    {
        Some(path) => PathBuf::from(path),
        None => {
            PathBuf::from(env::var_os("HOME").context("Missing HOME")?).join("Library/Android/sdk")
        }
    };
    let out =
        PathBuf::from(env::var_os("BNDROID_ART_PROBE_DIR").context("Missing session directory")?)
            .canonicalize()?;
    let args = env::args().skip(1).collect::<Vec<_>>();
    let app = match args.as_slice() {
        [kind] if kind == "--android-home" => App::Home(None),
        [kind] if kind == "--android-transfer" => App::Transfer,
        [kind] if kind == "--android-notes" => App::Notes,
        [kind] if kind == "--expansion" => App::Postcards,
        [kind, target] if kind == "--preview" => App::Preview(target),
        [kind] if matches!(kind.as_str(), "--bill" | "--bill-expanded") => {
            let path = apps::bill(&sdk, &out, kind == "--bill-expanded")?;
            println!("BILL_DIR={}", path.display());
            return Ok(());
        }
        _ => bail!("Unknown Android application build target"),
    };
    apps::build(&sdk, &out, app)
}
