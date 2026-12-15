//! Inherit the already open SDK disk on stdin. All reads are positional,
//! so the caller keeps its open-file identity and cursor throughout.
#![forbid(unsafe_code)]
use anyhow::Result;
use bndroid_tools::sdk_image::Image;
use clap::{Parser, Subcommand};
use std::{fs::File, io, os::fd::AsFd, path::PathBuf};

#[derive(Parser)]
struct Options {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Print a verified set of logical byte ranges as JSON.
    List,
    /// Extract one verified partition into a new regular file.
    Extract { name: String, destination: PathBuf },
}
fn main() -> Result<()> {
    let options = Options::parse();
    let file = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    let disk = Image::parse(file)?;
    match options.action {
        Action::List => serde_json::to_writer(io::stdout().lock(), disk.partitions())?,
        Action::Extract { name, destination } => disk.extract(&name, &destination)?,
    }
    Ok(())
}
