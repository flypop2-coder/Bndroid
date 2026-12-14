//! Own a single disposable AVD. The client can submit operations only on
//! this instance and cannot supply a device selector, port or emulator path.
mod config;
mod process;
mod sdk;
mod setup;
mod transport;
pub use sdk::Sdk;

use anyhow::{Result, ensure};
pub use config::Options;
use process::{Cancel, Emulator};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};
use tempfile::TempDir;
use transport::{Connection, Job};

pub(crate) struct Session {
    // Declaration order is drop order. Reap the emulator before deleting its
    // backing storage, including if Android boot or the client fails.
    emulator: Emulator,
    disk: TempDir,
    sdk: Sdk,
    name: String,
    serial: String,
    cancel: Cancel,
}
impl Session {
    pub(crate) fn open(
        sdk: Sdk,
        options: &Options,
        stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Self> {
        let mut device = Self::start(sdk, options, Cancel::from(stopped))?;
        if let Err(err) = setup::boot(&mut device.connection(), options) {
            if device
                .emulator
                .poll()?
                .is_some_and(|status| !status.success())
            {
                let _ = log_tail(device.disk.path());
            }
            return Err(err);
        }
        Ok(device)
    }
    pub(crate) fn alive(&mut self) -> Result<bool> {
        self.cancel.check()?;
        if let Some(status) = self.emulator.poll()? {
            ensure!(status.success(), "Android 模拟器异常退出。");
            return Ok(false);
        }
        Ok(true)
    }
    pub(crate) fn execute(
        &mut self,
        args: Vec<String>,
        timeout: u64,
        data: &[u8],
        source: Option<std::path::PathBuf>,
    ) -> Result<std::process::Output> {
        let job = Job {
            request: transport::Request {
                args,
                timeout,
                bytes: data.len(),
                source,
            },
            payload: data.to_vec(),
        };
        match self.connection().submit(job)? {
            transport::Reply::Done(result) => Ok(result),
            transport::Reply::Expired => anyhow::bail!("临时设备命令没有按时完成。"),
        }
    }
    fn start(sdk: Sdk, options: &Options, cancel: Cancel) -> Result<Self> {
        let name = config::device_name()?;
        let disk = tempfile::Builder::new()
            .prefix("bndroid-android-")
            .tempdir()?;
        let root = disk.path();
        options.configure(root, &name, &sdk.image)?;
        let port = config::free_port()?;
        let mut command = sdk.command(true, root);
        command.args(options.arguments(&name, port)?);
        cancel.check()?;
        let emulator = Emulator::launch(command, &root.join("emulator.log"))?;
        Ok(Self {
            emulator,
            disk,
            sdk,
            name,
            serial: format!("emulator-{port}"),
            cancel,
        })
    }
    fn connection(&mut self) -> Connection<'_> {
        Connection {
            sdk: &self.sdk,
            root: self.disk.path(),
            serial: &self.serial,
            name: &self.name,
            emulator: &mut self.emulator,
            cancel: &self.cancel,
        }
    }
}
fn log_tail(root: &Path) -> Result<()> {
    let mut log = File::open(root.join("emulator.log"))?;
    let offset = log.metadata()?.len().saturating_sub(8192);
    log.seek(SeekFrom::Start(offset))?;
    let mut data = Vec::new();
    log.take(8192).read_to_end(&mut data)?;
    let text = String::from_utf8_lossy(&data);
    let lines = text.lines().rev().take(8).collect::<Vec<_>>();
    for row in lines.into_iter().rev() {
        eprintln!(
            "{}",
            row.chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect::<String>()
        )
    }
    Ok(())
}
