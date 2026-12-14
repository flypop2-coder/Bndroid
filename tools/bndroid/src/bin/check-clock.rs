#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use bndroid_tools::stopwatch;
use std::{
    env,
    io::{self, Read},
};

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let first = args.next().context("missing clock input")?;
    if first == "digits" {
        let mut bytes = Vec::new();
        io::stdin()
            .take(2 * stopwatch::SIZE as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            args.next().is_none() && bytes.len() == 2 * stopwatch::SIZE,
            "invalid Clock crops"
        );
        let (a, b) = bytes.split_at(stopwatch::SIZE);
        ensure!(stopwatch::same(a, b), "stopwatch readings differ");
        return Ok(());
    }
    let pid = first.parse()?;
    let touches = args.next().context("missing touches")?.parse()?;
    let frames = args.next().context("missing frames")?.parse()?;
    ensure!(args.next().is_none(), "extra clock options");
    let mut log = String::new();
    io::stdin().read_to_string(&mut log)?;
    stopwatch::verify(&log, pid, touches, frames)
}
