#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use bndroid_tools::pair::Evidence;
use std::{
    env,
    io::{self, BufRead, Read},
    path::PathBuf,
};

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let folder = PathBuf::from(args.next().context("missing session folder")?);
    ensure!(args.next().is_none(), "extra pair options");
    let mut input = io::stdin().lock();
    let mut header = String::new();
    (&mut input).take(1 << 20).read_line(&mut header)?;
    ensure!(header.ends_with('\n'), "incomplete capture list");
    let evidence: Evidence = serde_json::from_str(&header)?;
    let mut log = String::new();
    input.take(64 << 20).read_to_string(&mut log)?;
    ensure!(log.len() < 64 << 20, "oversized event log");
    evidence.verify(&folder, &log)
}
