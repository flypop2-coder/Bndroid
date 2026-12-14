//! Usage: framework-contract <verified runtime directory> <output.codes>
#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use std::{env, path::PathBuf};
fn main() -> Result<()> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let runtime = args.next().context("missing verified runtime directory")?;
    let output = args.next().context("missing output.codes path")?;
    ensure!(
        args.next().is_none() && output.extension().is_some_and(|s| s == "codes"),
        "expected runtime and output.codes"
    );
    bndroid_tools::contract::extract(&runtime, &output)
}
