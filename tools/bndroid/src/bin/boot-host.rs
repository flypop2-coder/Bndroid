//! Local length-bounded pipe between the rootfs adapter and Rust boot
//! policy. Paths received here are table keys, never host file names.
#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use bndroid_tools::boot::{self, Identity, Mode, flags, profiles};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    io::{self, Read},
};

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Libraries {
        available: BTreeSet<String>,
        apk: bool,
    },
    Profiles {
        mode: Mode,
        package: Option<Identity>,
    },
    Record {
        package: Identity,
    },
    Template {
        profiles: Vec<profiles::Profile>,
        package: Identity,
    },
    Launch {
        mode: Mode,
        package: Option<Identity>,
        vm: Vec<String>,
        environment: Vec<String>,
        heap: Option<String>,
        reusable: bool,
    },
    Flags,
    Members {
        container: String,
    },
}

const MAX: usize = 108 * (1024 * 1024 + 4) + 1024 * 1024;
fn main() -> Result<()> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(MAX as u64 + 1)
        .read_to_end(&mut bytes)?;
    let separator = bytes
        .iter()
        .position(|b| *b == b'\n')
        .context("expected boot request")?;
    ensure!(
        bytes.len() <= MAX && separator < 1024 * 1024,
        "invalid boot request size"
    );
    let request = serde_json::from_slice(&bytes[..separator])?;
    let data = &bytes[separator + 1..];
    let out = io::stdout().lock();
    ensure!(
        data.is_empty() || matches!(&request, Request::Flags | Request::Members { .. }),
        "trailing boot data"
    );
    match request {
        Request::Libraries { available, apk } => {
            serde_json::to_writer(out, &boot::public_libraries(&available, apk)?)?
        }
        Request::Profiles { mode, package } => {
            serde_json::to_writer(out, &profiles::plan(mode, package.as_ref())?)?
        }
        Request::Record { package } => serde_json::to_writer(out, &package.record()?)?,
        Request::Template { profiles, package } => {
            serde_json::to_writer(out, &profiles::template(profiles, &package)?)?
        }
        Request::Launch {
            mode,
            package,
            vm,
            environment,
            heap,
            reusable,
        } => serde_json::to_writer(
            out,
            &profiles::launch(
                mode,
                package.as_ref(),
                &vm,
                &environment,
                heap.as_deref(),
                reusable,
            )?,
        )?,
        Request::Flags => serde_json::to_writer(out, &flags::prepare(data)?)?,
        Request::Members { container } => {
            serde_json::to_writer(out, &flags::one(&container, data)?)?
        }
    }
    Ok(())
}
