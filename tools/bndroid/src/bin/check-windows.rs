#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use std::{
    env,
    io::{self, Read},
};
fn main() -> Result<()> {
    let mut arguments = env::args().skip(1);
    let pid = arguments.next().context("missing PID")?.parse::<u64>()?;
    let bars = arguments.next().context("missing bars")?.parse::<u8>()?;
    ensure!(
        bars <= 1 && arguments.next().is_none(),
        "invalid window options"
    );
    let mut log = String::new();
    io::stdin().read_to_string(&mut log)?;
    bndroid_tools::windows::verify(&log, pid, bars == 1)
}
