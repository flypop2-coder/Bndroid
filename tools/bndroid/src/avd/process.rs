//! A child handle remains exclusively owned until reaped. Cancellation of the
//! parent session must also stop the short-lived tool currently using it.
use anyhow::{Result, ensure};
use rustix::process::{Pid, Signal, kill_process};
use std::{
    fs::File,
    path::Path,
    process::{Child, Command, ExitStatus, Output, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub(super) struct Cancel(Arc<AtomicBool>);
impl From<Arc<AtomicBool>> for Cancel {
    fn from(flag: Arc<AtomicBool>) -> Self {
        Self(flag)
    }
}
impl Cancel {
    #[cfg(test)]
    pub fn stop(&self) {
        self.0.store(true, Ordering::Release)
    }
    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    pub fn check(&self) -> Result<()> {
        ensure!(!self.stopped(), "临时设备会话已关闭。");
        Ok(())
    }
}

pub(super) struct Emulator(Child);
impl Emulator {
    pub fn launch(mut cmd: Command, log: &Path) -> Result<Self> {
        let log = File::create_new(log)?;
        Ok(Self(
            cmd.stdin(Stdio::null())
                .stdout(log.try_clone()?)
                .stderr(log)
                .spawn()?,
        ))
    }
    pub fn poll(&mut self) -> Result<Option<ExitStatus>> {
        Ok(self.0.try_wait()?)
    }
    pub fn running(&mut self) -> Result<()> {
        ensure!(self.poll()?.is_none(), "本次临时模拟器已退出。");
        Ok(())
    }
    fn stop(&mut self, grace: Duration) {
        if !matches!(self.poll(), Ok(None)) {
            return;
        }
        // No signalling by name, port, process group or a PID from the caller.
        let pid = Pid::from_child(&self.0);
        if kill_process(pid, Signal::TERM).is_ok() {
            let until = Instant::now() + grace;
            while Instant::now() < until {
                if matches!(self.poll(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Drop for Emulator {
    fn drop(&mut self) {
        self.stop(Duration::from_secs(18))
    }
}

pub(super) fn run(
    command: Command,
    root: &Path,
    stdin: Stdio,
    budget: Duration,
    cancel: &Cancel,
    emulator: &mut Emulator,
) -> Result<Option<Output>> {
    crate::command::run(command, root, stdin, budget, || {
        cancel.check()?;
        emulator.running()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sleeping() -> Emulator {
        Emulator(Command::new("sleep").arg("30").spawn().unwrap())
    }
    #[test]
    fn scoped_termination_and_reaping() {
        let mut first = sleeping();
        let mut second = sleeping();
        first.stop(Duration::ZERO);
        assert!(first.poll().unwrap().is_some());
        first.stop(Duration::ZERO);
        assert!(second.poll().unwrap().is_none());
        second.stop(Duration::from_secs(1));
        assert!(second.poll().unwrap().is_some())
    }
    #[test]
    fn budget_and_cancellation_apply_before_dispatch() {
        let root = tempfile::tempdir().unwrap();
        let mut child = sleeping();
        let cancel = Cancel::default();
        let mut command = Command::new("sleep");
        command.arg("30");
        assert!(
            run(
                command,
                root.path(),
                Stdio::null(),
                Duration::from_millis(20),
                &cancel,
                &mut child
            )
            .unwrap()
            .is_none()
        );
        assert!(child.running().is_ok());
        cancel.stop();
        assert!(
            run(
                Command::new("true"),
                root.path(),
                Stdio::null(),
                Duration::from_secs(1),
                &cancel,
                &mut child
            )
            .is_err()
        );
    }
}
