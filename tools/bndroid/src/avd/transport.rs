//! The only host interface to the SDK's device bridge. Port selection alone
//! is insufficient. Check the ephemeral console identity on every operation.
use super::{
    Sdk,
    process::{self, Cancel, Emulator},
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Duration,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub args: Vec<String>,
    pub timeout: u64,
    #[serde(default)]
    pub bytes: usize,
    pub source: Option<PathBuf>,
}

pub(super) struct Job {
    pub request: Request,
    pub payload: Vec<u8>,
}
impl Job {
    fn input(&self, root: &Path) -> Result<Stdio> {
        let r = &self.request;
        ensure!(
            self.payload.len() == r.bytes && r.bytes <= 8 * 1024 * 1024,
            "无效的输入长度。"
        );
        if r.source.is_none() && self.payload.is_empty() {
            return Ok(Stdio::null());
        }
        let mut args = r.args.iter().map(String::as_str);
        ensure!(
            args.by_ref()
                .take(7)
                .eq(["shell", "-T", "content", "write", "--user", "0", "--uri"])
                && args
                    .next()
                    .is_some_and(|uri| uri.starts_with("content://org.bndroid.transfer.outbox/"))
                && args.next().is_none(),
            "只能将输入流提供给本次文件传递。"
        );
        if let Some(path) = &r.source {
            ensure!(
                self.payload.is_empty()
                    && path.is_absolute()
                    && fs::symlink_metadata(path)?.is_file(),
                "只能指定一个文件来源。"
            );
            let file = File::open(path)?;
            let meta = file.metadata()?;
            ensure!(
                meta.is_file() && (1..=1024 * 1024 * 1024).contains(&meta.len()),
                "传入文件不能为空或超过 1 GiB。"
            );
            return Ok(file.into());
        }
        let mut file = tempfile::tempfile_in(root)?;
        file.write_all(&self.payload)?;
        file.rewind()?;
        Ok(file.into())
    }
}
pub(super) enum Reply {
    Expired,
    Done(Output),
}
impl Reply {
    pub fn text(&self) -> Option<String> {
        match self {
            Self::Done(v) if v.status.success() => {
                Some(String::from_utf8_lossy(&v.stdout).trim().to_owned())
            }
            _ => None,
        }
    }
}

pub(super) struct Connection<'a> {
    pub sdk: &'a Sdk,
    pub root: &'a Path,
    pub serial: &'a str,
    pub name: &'a str,
    pub emulator: &'a mut Emulator,
    pub cancel: &'a Cancel,
}
fn confirm(name: &str, reply: &Reply) -> Result<bool> {
    let Some(result) = reply.text() else {
        return Ok(false);
    };
    ensure!(
        result.lines().next() == Some(name),
        "模拟器端口不属于本次临时设备，已停止操作。"
    );
    Ok(true)
}
fn console(args: &[String]) -> bool {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    matches!(
        args.as_slice(),
        ["emu", "sensor", ..]
            | ["emu", "geo", "fix", "139.6503", "35.6762"]
            | ["emu", "gsm", "call" | "cancel" | "accept", "5550108"]
            | ["emu", "gsm", "list"]
    )
}
fn validate(args: &[String], timeout: u64) -> Result<()> {
    ensure!((1..=360).contains(&timeout), "设备命令超时参数无效。");
    let action = args.first().context("设备操作缺少参数。")?;
    ensure!(
        matches!(
            action.as_str(),
            "shell" | "exec-out" | "install" | "install-multiple" | "push"
        ) || console(args),
        "不支持的设备操作。"
    );
    ensure!(
        args.len() <= 256 && !args.iter().any(|arg| arg.contains('\0')),
        "无效的设备操作。"
    );
    Ok(())
}
impl Connection<'_> {
    fn command(&self) -> Command {
        let mut cmd = self.sdk.command(false, self.root);
        cmd.args(["-s", self.serial]);
        cmd
    }
    fn execute(&mut self, cmd: Command, stdin: Stdio, seconds: u64) -> Result<Reply> {
        Ok(
            match process::run(
                cmd,
                self.root,
                stdin,
                Duration::from_secs(seconds),
                self.cancel,
                self.emulator,
            )? {
                Some(output) => Reply::Done(output),
                None => Reply::Expired,
            },
        )
    }
    fn checked(&mut self, cmd: Command, input: Stdio, timeout: u64) -> Result<Reply> {
        let mut identify = self.command();
        identify.args(["emu", "avd", "name"]);
        let result = self.execute(identify, Stdio::null(), 5)?;
        if !confirm(self.name, &result)? {
            return Ok(result);
        }
        self.execute(cmd, input, timeout)
    }
    pub fn submit(&mut self, job: Job) -> Result<Reply> {
        let r = &job.request;
        validate(&r.args, r.timeout)?;
        let mut cmd = self.command();
        cmd.args(&r.args);
        self.checked(cmd, job.input(self.root)?, r.timeout)
    }
    pub fn query(&mut self, shell: &str) -> Result<Option<String>> {
        let mut cmd = self.command();
        cmd.args(["shell", shell]);
        Ok(self.checked(cmd, Stdio::null(), 8)?.text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::process::ExitStatusExt, process::ExitStatus};
    fn reply(name: &str, ok: bool) -> Reply {
        Reply::Done(Output {
            stdout: name.as_bytes().to_vec(),
            stderr: vec![],
            status: ExitStatus::from_raw(if ok { 0 } else { 256 }),
        })
    }
    #[test]
    fn match_first_line_of_each_live_console() {
        assert!(confirm("Bndroid1", &reply("Bndroid1\r\nOK\r\n", true)).unwrap());
        for text in ["", "personal_avd\nOK\n", "other\nBndroid1", "Bndroid11"] {
            assert!(confirm("Bndroid1", &reply(text, true)).is_err())
        }
        assert!(!confirm("Bndroid1", &reply("Bndroid1", false)).unwrap());
        assert!(!confirm("Bndroid1", &Reply::Expired).unwrap());
    }
    #[test]
    fn cannot_retarget_device_or_inherit_input() {
        for args in [
            vec!["-s", "personal", "shell"],
            vec!["-d", "push"],
            vec!["emu", "kill"],
            vec!["emu", "gsm", "call", "001234"],
            vec!["emu", "geo", "fix", "1", "2"],
            vec!["kill-server"],
            vec!["shell", "bad\0"],
        ] {
            assert!(validate(&args.into_iter().map(str::to_owned).collect::<Vec<_>>(), 20).is_err())
        }
        let tmp = tempfile::tempdir().unwrap();
        let mut job = Job {
            request: Request {
                args: vec!["shell".into(), "id".into()],
                bytes: 1,
                source: None,
                timeout: 8,
            },
            payload: vec![1],
        };
        assert!(job.input(tmp.path()).is_err());
        job.request.args = [
            "shell",
            "-T",
            "content",
            "write",
            "--user",
            "0",
            "--uri",
            "content://org.bndroid.transfer.outbox/config/slot",
        ]
        .map(String::from)
        .to_vec();
        assert!(job.input(tmp.path()).is_ok());
        job.request.source = Some(tmp.path().join("missing"));
        assert!(job.input(tmp.path()).is_err());
    }
}
