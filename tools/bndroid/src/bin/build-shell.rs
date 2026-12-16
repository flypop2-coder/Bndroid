//! Compatibility entry point for the guest build scripts. SDK Home uses
//! the same application builders directly, without starting this tool.
#![forbid(unsafe_code)]
use anyhow::{Context, Result, bail};
use bndroid_tools::{
    apps::{self, App, Counter, Fixture},
    runtime,
};
use std::{env, path::PathBuf};

fn main() -> Result<()> {
    let sdk = runtime::sdk_root()?;
    let out =
        PathBuf::from(env::var_os("BNDROID_ART_PROBE_DIR").context("Missing session directory")?)
            .canonicalize()?;
    let args = env::args().skip(1).collect::<Vec<_>>();
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    let app = match words.as_slice() {
        [] => return apps::application(&sdk, &out, Fixture::selected()),
        ["--ndk-check", mode] => return apps::native_check(&sdk, &out, mode),
        ["--abi", mode] => return apps::checks(&sdk, &out, mode),
        ["--probe", name] => return runtime::probe(&sdk, &out, name),
        ["--framework"] => return runtime::framework(&sdk, &out, false),
        ["--framework-apk"] => return runtime::framework(&sdk, &out, true),
        ["--runtime", roles @ ..] => return runtime::build(&sdk, &out, roles),
        ["--permissions"] => return apps::permissions(&sdk, &out),
        ["--split-counter"] => {
            return apps::application(&sdk, &out, Fixture::Counter(Counter::Split));
        }
        ["--relay-resources"] => return apps::relay_material(&out),
        ["--android-home"] if out.join("Installed.java").is_file() => App::Home(None),
        ["--android-home"] => App::Home(Some(&[])),
        ["--android-transfer"] => App::Transfer,
        ["--android-notes"] => App::Notes,
        ["--address"] => App::Address,
        ["--navigation"] => App::Navigation { single_task: false },
        ["--navigation-single-task"] => App::Navigation { single_task: true },
        ["--relay"] => App::Relay,
        ["--expansion"] => App::Postcards,
        ["--preview", target] => App::Preview(target),
        [flag @ ("--bill" | "--bill-expanded")] => {
            let path = apps::bill(&sdk, &out, *flag == "--bill-expanded")?;
            println!("BILL_DIR={}", path.display());
            return Ok(());
        }
        _ => bail!("unknown Android application build target"),
    };
    apps::build(&sdk, &out, app)
}
