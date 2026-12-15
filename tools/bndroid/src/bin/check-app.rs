//! Pinned, offline UI plans and screenshot verification for the QEMU adapter.
#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use bndroid_tools::exercise::Plan;
use std::{
    env,
    io::{self, Read},
    path::PathBuf,
};

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let package = args.next().context("missing package")?;
    let digest = args.next().context("missing digest")?;
    let entry = args.next().context("missing entry")?;
    let mut plan = Plan::for_release(&package, &digest, false)?;
    plan.check_launcher(&entry)?;
    if let Some(folder) = args.next() {
        if folder == "--grid" {
            let shot = PathBuf::from(args.next().context("missing screenshot")?);
            ensure!(args.next().is_none(), "extra grid options");
            if !plan.grid_actions(&shot)? {
                println!("null");
                return Ok(());
            }
            println!("{}", serde_json::to_string(&plan)?);
            return Ok(());
        }
        let dir = PathBuf::from(folder);
        if let Some(key) = plan.board_shot() {
            ensure!(
                plan.grid_actions(&dir.join(format!("{key}.png")))?,
                "未取得完整棋盘。"
            );
        }
        ensure!(args.next().is_none(), "extra arguments");
        let mut log = String::new();
        io::stdin()
            .take(32 * 1024 * 1024 + 1)
            .read_to_string(&mut log)?;
        ensure!(log.len() <= 32 * 1024 * 1024, "log too large");
        plan.verify_input(&log)?;
        plan.verify_screens(&dir)?;
    }
    println!("{}", serde_json::to_string(&plan)?);
    Ok(())
}
