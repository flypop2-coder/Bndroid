//! Own a single disposable AVD. The client can submit operations only on
//! this instance and cannot supply a device selector, port or emulator path.
mod config;
mod process;
mod protocol;
mod sdk;
mod setup;
mod transport;
pub use sdk::Sdk;

use anyhow::{Context, Result, ensure};
use config::Options;
use process::{Cancel, Emulator};
use serde_json::json;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::Duration,
};
use tempfile::TempDir;
use transport::{Connection, Job};

struct Session {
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
    fn interact(
        &mut self,
        opts: &Options,
        incoming: Receiver<Job>,
        out: &mut impl Write,
    ) -> Result<()> {
        setup::boot(&mut self.connection(), opts)?;
        protocol::send(out, json!({"ready":true}), &[], &[])?;
        while !self.cancel.stopped() {
            if let Some(status) = self.emulator.poll()? {
                ensure!(status.success(), "Android 模拟器异常退出。");
                break;
            }
            match incoming.recv_timeout(Duration::from_millis(150)) {
                Ok(job) => protocol::respond(out, self.connection().submit(job)?)?,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        Ok(())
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
pub fn serve() -> Result<()> {
    let opts = protocol::read::<Options>(&mut io::stdin().lock())?.context("缺少临时设备配置。")?;
    let cancel = Cancel::default();
    let incoming = protocol::incoming(cancel.clone());
    let mut session = Session::start(Sdk::discover()?, &opts, cancel.clone())?;
    let result = session.interact(&opts, incoming, &mut io::stdout().lock());
    if result.is_err() && session.emulator.poll()?.is_some_and(|v| !v.success()) {
        let _ = log_tail(session.disk.path());
    }
    if cancel.stopped() {
        return Ok(());
    }
    result
}
