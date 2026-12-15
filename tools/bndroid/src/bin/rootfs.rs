//! Build locally verified system images. Never acquire new runtime inputs.
#![forbid(unsafe_code)]
use anyhow::{Result, ensure};
use bndroid_tools::rootfs;
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    Bionic {
        #[arg(long)]
        runtime: PathBuf,
        #[arg(long)]
        probe: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    Art {
        #[arg(long)]
        runtime: PathBuf,
        #[arg(long)]
        dex: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value = "java")]
        mode: String,
    },
    Policy {
        image: PathBuf,
        cache: PathBuf,
    },
}
fn output(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.extension().is_some_and(|s| s == "tar"),
        "expected a .tar output"
    );
    Ok(std::path::absolute(path)?)
}
fn main() -> Result<()> {
    match Cli::parse().action {
        Action::Bionic {
            runtime,
            probe,
            output: path,
        } => rootfs::bionic(&runtime, &probe, &output(&path)?),
        Action::Art {
            runtime,
            dex,
            output: path,
            mode,
        } => rootfs::art(&runtime, &std::path::absolute(dex)?, &output(&path)?, &mode),
        Action::Policy { image, cache } => {
            let (path, variant) = rootfs::cache_launch(&image, &cache)?;
            println!("{variant} {}", path.display());
            Ok(())
        }
    }
}
