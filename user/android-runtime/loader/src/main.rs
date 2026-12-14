//! Standalone driver for the same declaration writer used by the host build.
#![forbid(unsafe_code)]
use std::{env, fs, io, path::PathBuf};
fn main() -> io::Result<()> {
    let output = PathBuf::from(env::args_os().nth(1).expect("output class file"));
    fs::write(output, bndroid_stage_loader::class_bytes())
}
