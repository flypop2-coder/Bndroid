//! Bounds both streams of a host command and reaps the child on all exits.
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{Read, Seek},
    path::Path,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const MAX_STDOUT: u64 = 32 * 1024 * 1024;
const MAX_STDERR: u64 = 1024 * 1024;

fn read(mut stream: File, max: u64) -> Result<Vec<u8>> {
    stream.rewind()?;
    let mut data = Vec::new();
    stream.take(max + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= max, "工具输出超过单次读取上限。");
    Ok(data)
}

struct Tool(Child);
impl Drop for Tool {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

/// ADB can write both streams concurrently or start a daemon which inherits
/// descriptors. Anonymous files avoid a pipe deadlock or a wait for daemon EOF.
pub(crate) fn run(
    command: Command,
    root: &Path,
    stdin: Stdio,
    budget: Duration,
    check: impl FnMut() -> Result<()>,
) -> Result<Option<Output>> {
    run_bounded(command, root, stdin, budget, MAX_STDOUT, check)
}

pub(crate) fn run_bounded(
    mut command: Command,
    root: &Path,
    stdin: Stdio,
    budget: Duration,
    max: u64,
    mut check: impl FnMut() -> Result<()>,
) -> Result<Option<Output>> {
    check()?;
    let stdout = tempfile::tempfile_in(root)?;
    let stderr = tempfile::tempfile_in(root)?;
    let mut tool = Tool(
        command
            .stdin(stdin)
            .stdout(stdout.try_clone()?)
            .stderr(stderr.try_clone()?)
            .spawn()
            .context("无法启动本机 Android SDK 工具。")?,
    );
    let until = Instant::now() + budget;
    loop {
        check()?;
        if let Some(status) = tool.0.try_wait()? {
            return Ok(Some(Output {
                status,
                stdout: read(stdout, max)?,
                stderr: read(stderr, MAX_STDERR)?,
            }));
        }
        if Instant::now() >= until {
            return Ok(None);
        }
        ensure!(
            stdout.metadata()?.len() <= max && stderr.metadata()?.len() <= MAX_STDERR,
            "工具输出超过单次读取上限。"
        );
        thread::sleep(Duration::from_millis(8));
    }
}
