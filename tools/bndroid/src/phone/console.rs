//! Commands entered by a user at the foreground terminal only. A paste
//! from Finder is a path list, never a shell command. The device window
//! remains usable when stdin closes or a new launch cannot be resolved.
use super::{
    content::{Budget, Input},
    device::{self, NOTES},
    export::Destination,
    install::Catalog,
};
use crate::{
    avd::{Sdk, Session},
    finder::{paths, single},
};
use anyhow::{Context, Result, bail, ensure};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::getpgrp,
    termios::{isatty, tcgetpgrp},
};
use std::{
    io,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

fn help(locale: &str) {
    println!(
        "{}",
        match locale {
            "en-US" => "Drop trusted APKs to install. Close the emulator window to finish.",
            "ja-JP" =>
                "信頼する APK をドロップしてインストールします。終了するにはウインドウを閉じてください。",
            "ko-KR" => "신뢰하는 APK를 놓아 설치하세요. 종료하려면 창을 닫으세요.",
            _ => "拖入可信的 APK 或分包并按回车，安装后打开第一个。关闭模拟器窗口即可退出。",
        }
    );
    println!(
        "  apps   open 1   home   wide   tall   help\n  file 1 PATH   share 0 PATH …   send 0 TEXT   search 1 TEXT   view 1 URI"
    );
}
enum Action {
    Help,
    Apps,
    Home,
    Rotate(bool),
    Open(usize),
    Deliver(usize, Input),
    Install(Vec<PathBuf>),
}
fn parse(line: &str) -> Result<Action> {
    let raw = line.trim();
    Ok(match raw {
        "" | "?" | "help" => Action::Help,
        "apps" => Action::Apps,
        "home" => Action::Home,
        "wide" | "tall" => Action::Rotate(raw == "wide"),
        _ => {
            let (verb, rest) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
            if matches!(verb, "open" | "file" | "share" | "send" | "search" | "view") {
                let rest = rest.trim_start();
                let (number, value) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                ensure!(
                    (1..=2).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit()),
                    "请用 apps 查看已安装的应用编号。"
                );
                let number = number.parse::<usize>()?;
                let value = value.trim_start();
                if verb == "open" {
                    ensure!(value.is_empty(), "open 只接受一个应用编号。");
                    return Ok(Action::Open(number));
                }
                ensure!(!value.is_empty(), "请输入要传递的内容。");
                Action::Deliver(
                    number,
                    match verb {
                        "file" => Input::File(single(value)?.context("缺少路径。")?.into()),
                        "share" => {
                            Input::Share(paths(value)?.into_iter().map(PathBuf::from).collect())
                        }
                        "send" => Input::Text(value.into()),
                        "search" => Input::Search(value.into()),
                        "view" => Input::View(value.into()),
                        _ => unreachable!(),
                    },
                )
            } else {
                Action::Install(paths(raw)?.into_iter().map(PathBuf::from).collect())
            }
        }
    })
}
pub struct Console<'a> {
    pub sdk: &'a Sdk,
    pub locale: &'a str,
    pub catalog: &'a mut Catalog,
    pub budget: &'a mut Budget,
}
impl Console<'_> {
    fn target(&self, number: usize) -> Result<(&str, &str)> {
        if number == 0 {
            return Ok((NOTES, "org.bndroid.notes.NoteActivity"));
        }
        let app = self
            .catalog
            .apps
            .get(number - 1)
            .context("请用 apps 查看已安装的应用编号。")?;
        Ok((&app.name, &app.entry))
    }
    fn open(&self, device: &mut Session, number: usize) -> Result<()> {
        let (name, entry) = self.target(number)?;
        let resolved = device::resolve(device, name, Some(entry))?;
        device::start(device, name, &resolved)?;
        println!("✓  {name}");
        Ok(())
    }
    fn handle(&mut self, device: &mut Session, raw: &str) -> Result<()> {
        match parse(raw)? {
            Action::Help => help(self.locale),
            Action::Apps => {
                println!(" 0  {NOTES}");
                for (i, app) in self.catalog.apps.iter().enumerate() {
                    println!("{:2}  {}  ·  {}", i + 1, app.name, app.version)
                }
                help(self.locale)
            }
            Action::Home => device::home(device)?,
            Action::Rotate(wide) => device::orientation(device, wide)?,
            Action::Open(number) => self.open(device, number)?,
            Action::Deliver(number, input) => {
                let (name, _) = self.target(number)?;
                let name = name.to_owned();
                let work = tempfile::tempdir()?;
                let request = self.budget.prepare(&name, None, input, None, work.path())?;
                self.budget.dispatch(device, request)?;
                println!("✓  {name}")
            }
            Action::Install(paths) => {
                let work = tempfile::tempdir()?;
                let batch = self
                    .catalog
                    .stage(self.sdk, work.path(), &paths, self.locale)?;
                let index = self.catalog.apps.len() + 1;
                self.catalog.add(device, &[], &batch)?;
                self.open(device, index)?
            }
        }
        Ok(())
    }
    pub fn run(&mut self, device: &mut Session, mut export: Option<Destination>) -> Result<()> {
        let mut terminal = is_terminal();
        if terminal {
            help(self.locale)
        }
        let mut failures = 0;
        let mut next = Instant::now();
        while device.alive()? {
            if terminal {
                match line() {
                    Ok(Some(buffer)) => {
                        if let Err(e) = self.handle(device, &buffer) {
                            eprintln!("{e:#}")
                        }
                    }
                    Ok(None) => {}
                    Err(_) => terminal = false,
                }
            } else {
                thread::sleep(Duration::from_millis(400))
            }
            if let Some(target) = &mut export
                && Instant::now() >= next
            {
                match target.poll(device) {
                    Ok(true) => export = None,
                    Ok(false) => failures = 0,
                    Err(_) => {
                        failures += 1;
                        if failures == 3 {
                            eprintln!(
                                "导出暂时不可用。请检查可用空间和目录权限，本次临时设备将继续运行。"
                            )
                        }
                    }
                }
                next = Instant::now() + Duration::from_secs(if failures >= 3 { 5 } else { 1 });
            }
        }
        Ok(())
    }
}
fn is_terminal() -> bool {
    let stdin = io::stdin();
    isatty(&stdin) && tcgetpgrp(&stdin) == Ok(getpgrp())
}
fn line() -> Result<Option<String>> {
    let stdin = io::stdin();
    let mut fds = [PollFd::new(&stdin, PollFlags::IN)];
    if poll(
        &mut fds,
        Some(&Timespec {
            tv_sec: 0,
            tv_nsec: 400_000_000,
        }),
    )? == 0
    {
        return Ok(None);
    }
    if !is_terminal() {
        bail!("终端不在前台。")
    }
    let mut raw = [0u8; 16384];
    let count = rustix::io::read(&stdin, &mut raw[..])?;
    ensure!(count != 0 && count < raw.len(), "终端已关闭或命令过长。");
    Ok(Some(std::str::from_utf8(&raw[..count])?.into()))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_inputs_preserve_text_and_paths() {
        let Action::Deliver(0, Input::Text(text)) =
            parse("send 0 Japanese  text  $(noop)").unwrap()
        else {
            panic!()
        };
        assert_eq!(text, "Japanese  text  $(noop)");
        let Action::Deliver(3, Input::Share(paths)) =
            parse("share 3 '/my file.txt' 另一个.md").unwrap()
        else {
            panic!()
        };
        assert_eq!(
            paths,
            vec![PathBuf::from("/my file.txt"), "另一个.md".into()]
        );
        for invalid in [
            "open 1 extra",
            "open 1000000",
            "file -1 path",
            "send 2",
            "file 1 first second",
        ] {
            assert!(parse(invalid).is_err())
        }
        assert!(matches!(parse("wide").unwrap(), Action::Rotate(true)));
        assert!(matches!(parse("home").unwrap(), Action::Home));
    }
}
