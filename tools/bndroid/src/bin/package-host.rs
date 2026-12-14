//! Stable JSON bridge for callers which still build the QEMU rootfs or UI.
#![forbid(unsafe_code)]
use anyhow::{Result, ensure};
use bndroid_tools::packages::{self, Request};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    io::{self, Read},
    path::PathBuf,
    process::ExitCode,
};

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase", deny_unknown_fields)]
enum Task {
    Stage(Request),
    Select {
        locale: String,
        available: BTreeSet<String>,
    },
    Copy {
        source: PathBuf,
        target: PathBuf,
        limit: u64,
    },
}

fn execute() -> Result<()> {
    let mut input = io::stdin().lock();
    let mut data = Vec::new();
    input.by_ref().take(1024 * 1024).read_to_end(&mut data)?;
    ensure!(data.len() < 1024 * 1024, "Invalid host request");
    let separator = data.iter().position(|&v| v == b'\n').unwrap_or(data.len());
    let task = serde_json::from_slice::<Task>(&data[..separator])?;
    let out = io::stdout().lock();
    match task {
        Task::Stage(req) => serde_json::to_writer(out, &req.stage()?)?,
        Task::Select { locale, available } => serde_json::to_writer(
            out,
            &packages::select(
                data.get(separator + 1..).unwrap_or_default(),
                &available,
                &locale,
            )?,
        )?,
        Task::Copy {
            source,
            target,
            limit,
        } => serde_json::to_writer(out, &packages::capture(&source, &target, limit)?)?,
    }
    Ok(())
}
fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}
