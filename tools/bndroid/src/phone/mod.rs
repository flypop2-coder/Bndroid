//! Explicit Android SDK compatibility route. All data belongs to the
//! current run. Only local capture records and user-confirmed exports persist.
mod checks;
mod console;
mod content;
mod device;
mod export;
mod files;
mod flow;
pub(crate) mod image;
mod install;
mod maps;
mod media;
mod prepare;
mod report;
mod samples;
#[cfg(test)]
mod tests;
mod ui;

use crate::avd::{Sdk, Session};
use anyhow::{Context, Result, ensure};
use console::Console;
use device::{Device, HOME, NOTES};
use prepare::Prepared;
use report::Report;
use serde::Deserialize;
use serde_json::json;
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM},
    flag,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    apk: Option<PathBuf>,
    app_file: Vec<String>,
    installs: Vec<PathBuf>,
    locale: Option<String>,
    capture: bool,
    entry: Option<String>,
    settle: Option<f64>,
    online: bool,
    flow: Option<PathBuf>,
    exercise: bool,
    notifications: bool,
    photos: Vec<PathBuf>,
    files: Vec<PathBuf>,
    keyboard: bool,
    tour: bool,
    phone: bool,
    maps: bool,
    wide: bool,
    reader: bool,
    open_file: Option<PathBuf>,
    view: Option<String>,
    search: Option<String>,
    share_text: Option<String>,
    share_file: Vec<PathBuf>,
    mime: Option<String>,
    share_out: Option<PathBuf>,
    camera: bool,
    poster: Option<PathBuf>,
    camera_demo: bool,
    hardware: bool,
    video: bool,
    postcards: bool,
}

// Signal handlers stay installed across successive menu choices. Outside a
// device session, restore default signal behaviour (including at the prompt).
static IDLE: OnceLock<Arc<AtomicBool>> = OnceLock::new();
struct Interrupt {
    stop: Arc<AtomicBool>,
    handlers: Vec<signal_hook::SigId>,
}
impl Interrupt {
    fn listen() -> Result<Self> {
        let signals = [SIGINT, SIGHUP, SIGTERM];
        if IDLE.get().is_none() {
            let idle = Arc::new(AtomicBool::new(true));
            for sig in signals {
                flag::register_conditional_default(sig, idle.clone())?;
            }
            ensure!(IDLE.set(idle).is_ok(), "请一次只启动一个会话。");
        }
        let mut guard = Self {
            stop: Arc::new(AtomicBool::new(false)),
            handlers: vec![],
        };
        for sig in signals {
            guard
                .handlers
                .push(flag::register(sig, guard.stop.clone())?);
        }
        IDLE.get().unwrap().store(false, Ordering::SeqCst);
        Ok(guard)
    }
}
impl Drop for Interrupt {
    fn drop(&mut self) {
        IDLE.get().unwrap().store(true, Ordering::SeqCst);
        for id in self.handlers.drain(..) {
            signal_hook::low_level::unregister(id);
        }
    }
}

impl Prepared {
    fn configure(&mut self, d: &mut impl Device, r: &mut Report) -> Result<()> {
        for name in ["temporary-avd", "api36", "locale", "gesture-navigation"] {
            r.check(name);
        }
        if !self.avd.online {
            r.check("radios-off")
        }
        if self.avd.camera {
            device::lenses(d)?;
            r.check("virtual-cameras")
        }
        self.catalog.add(d, &self.builtins, &self.extra)?;
        r.check("installed");
        if !self.app_data.is_empty() && !self.map_exercise() {
            self.seed_files(d, r)?;
        }
        if self.extra.iter().any(|a| !a.expansions.is_empty()) {
            r.check("verified-expansions")
        }
        for item in &self.files {
            item.push(d)?
        }
        if !self.files.is_empty() {
            r.check("file-copies")
        }
        if self.opts.keyboard {
            device::keyboard(d)?;
            r.check("bndroid-keyboard")
        }
        device::select_home(d)?;
        r.check("bndroid-home");
        if self.opts.capture {
            let seconds = if !self.start && self.request.is_none() {
                self.opts.settle.unwrap_or(1.5)
            } else {
                1.5
            };
            thread::sleep(Duration::from_secs_f64(seconds));
            device::wait_focus(d, HOME, 20)?;
            r.screen(d, "home", HOME)?;
            if self.start || self.request.is_some() {
                // Suppress the first-use Android navigation tutorial only in
                // a headless session. No app permission is changed here.
                d.shell(&[
                    "settings",
                    "put",
                    "secure",
                    "immersive_mode_confirmations",
                    "confirmed",
                ])?;
            }
        }
        if self.opts.wide {
            device::orientation(d, true)?;
            r.check("landscape-preference")
        }
        if let Some(export) = &self.export {
            export.enable(d)?
        }
        Ok(())
    }
    fn content(
        &mut self,
        d: &mut impl Device,
        r: &mut Report,
        mut req: content::Request,
    ) -> Result<()> {
        let target = if self.start {
            &self.extra[0].identity.package
        } else {
            NOTES
        };
        println!("正在传递内容  {target}");
        let text = req.text.take();
        let picture = req.picture;
        r.data["target"] = json!(target);
        r.data["entry"] = req.facts.take();
        self.budget.dispatch(d, req)?;
        r.check("delivered-request");
        if self.opts.capture {
            device::wait_focus(d, target, 20)?;
            thread::sleep(Duration::from_secs_f64(self.opts.settle.unwrap_or(2.)));
            r.data["component"] = json!(device::wait_focus(d, target, 20)?);
            if target == NOTES {
                flow::verify_notes(d, r, text.as_deref(), picture)?;
            }
            r.screen(d, "opened", target)?;
            r.check("app-foreground");
            if self.opts.video {
                media::video(d, r)?;
            }
            if self.opts.reader {
                media::pdf(d, r)?;
            }
        }
        Ok(())
    }
    fn map_exercise(&self) -> bool {
        self.opts.maps
            || self
                .exercise
                .as_ref()
                .is_some_and(|p| p.app == crate::exercise::App::MapDownload)
    }
    fn seed_files(&self, d: &mut impl Device, r: &mut Report) -> Result<()> {
        files::push_data(d, &self.extra[0].identity.package, &self.app_data)?;
        r.data["seed"] = crate::app_files::receipt(&self.app_data);
        r.check("app-file-copies");
        Ok(())
    }
    fn application(&self, d: &mut impl Device, r: &mut Report) -> Result<()> {
        let app = &self.extra[0];
        let target = &app.identity.package;
        let mut launch = || -> Result<()> {
            let entry = device::resolve(d, target, self.entry.as_deref())?;
            if self.opts.camera_demo && self.opts.capture {
                checks::hardware::camera_access(d, target, &entry)?;
            }
            if let Some(flow) = &self.flow {
                flow.identity(app, Some(&entry))?;
            }
            if let Some(plan) = &self.exercise {
                plan.check_launcher(&entry)?;
                if self.opts.notifications {
                    ensure!(
                        plan.sdk && plan.app == crate::exercise::App::Stopwatch,
                        "通知操作与目标不符。"
                    );
                    let result = d.shell(&[
                        "pm",
                        "grant",
                        "--user",
                        "0",
                        target,
                        "android.permission.POST_NOTIFICATIONS",
                    ])?;
                    ensure!(result.trim().is_empty(), "未能在临时系统里启用通知。");
                    r.check("notifications-ready");
                }
            }
            r.data["component"] = json!(entry);
            println!("正在打开  {target}/{entry}");
            device::start(d, target, &entry)
        };
        if let Err(err) = launch() {
            if self.opts.capture || self.entry.is_some() {
                return Err(err);
            }
            eprintln!("未能自动打开入口。仍可从应用库启动可用的应用。\n{err:#}");
            return Ok(());
        }
        if self.map_exercise() {
            checks::permission::decline_location(d, r, target, "location-declined")?;
            if !self.app_data.is_empty() {
                let entry = device::resolve(d, target, self.entry.as_deref())?;
                checks::maps::prepare(d, target)?;
                self.seed_files(d, r)?;
                device::start(d, target, &entry)?;
                checks::permission::decline_location(d, r, target, "location-declined-again")?;
                checks::maps::open(d, target)?;
            }
        }
        if self.opts.capture {
            device::wait_focus(d, target, 20)?;
            thread::sleep(Duration::from_secs_f64(self.opts.settle.unwrap_or(3.)));
            device::wait_focus(d, target, 20)?;
            r.screen(d, "activity", target)?;
            r.check("app-foreground");
            if self.map_exercise() && !self.app_data.is_empty() {
                checks::maps::zoom(d, r, target)?;
                r.data["exercise"] = json!("OfflineMap");
                return Ok(());
            }
            if let Some(plan) = &self.exercise {
                let mut steps = plan.steps.clone();
                let mut index = 0;
                while let Some(step) = steps.get(index).copied() {
                    index += 1;
                    use crate::exercise::Action;
                    ui::check_focus(d, target)?;
                    println!("应用操作  {}", step.name);
                    match step.action {
                        Action::Tap(x, y) => ui::tap(d, (x, y))?,
                        Action::Type(word) => ui::input(d, target, word)?,
                        Action::Wait => (),
                    }
                    thread::sleep(Duration::from_millis(step.settle_ms));
                    r.screen(d, step.name, target)?;
                    if plan.board_shot() == Some(step.name) {
                        let mut resolved =
                            crate::exercise::Plan::for_release(target, &app.install_sha256, true)?;
                        let board = r.dir()?.join(format!("{}.png", step.name));
                        let deadline = std::time::Instant::now() + Duration::from_secs(60);
                        while !resolved.grid_actions(&board)? {
                            ensure!(std::time::Instant::now() < deadline, "未检测到完整棋盘。");
                            ui::ms(850);
                            r.screen(d, step.name, target)?;
                        }
                        steps = resolved.steps;
                    }
                }
                plan.verify_screens(r.dir()?)?;
                r.check("app-interaction");
                r.data["exercise"] = json!(plan.app);
            }
            if let Some(flow) = &self.flow {
                flow.play(d, r)?
            }
            if self.opts.hardware {
                checks::hardware::capture(d, r)?;
            } else if self.opts.camera_demo {
                checks::hardware::optics(d, r, true)?;
            }
            if self.opts.postcards {
                media::postcards(r)?;
            }
        }
        Ok(())
    }
    fn interact(&mut self, d: &mut Session, sdk: &Sdk, r: &mut Report) -> Result<()> {
        self.configure(d, r)?;
        if let Some(request) = self.request.take() {
            self.content(d, r, request)?;
        } else if self.start {
            self.application(d, r)?;
        } else if self.opts.capture {
            let bill = if self.opts.phone {
                Some((
                    self.extra.last().context("缺少分账应用。")?,
                    self.extra.len() > 4,
                ))
            } else {
                None
            };
            return checks::launcher(
                d,
                r,
                &self.avd.locale,
                self.opts.keyboard,
                self.opts.wide,
                self.opts.tour,
                bill,
            );
        }
        if self.opts.capture {
            return checks::returned(d, r);
        }
        println!(
            "已启动。顶部下拉打开通知，边缘内滑返回，底部上滑回桌面，上滑停住看后台。关掉本次模拟器窗口或按 Ctrl+C 结束。"
        );
        Console {
            sdk,
            locale: &self.avd.locale,
            catalog: &mut self.catalog,
            budget: &mut self.budget,
        }
        .run(d, self.export.take())
    }
}

pub fn run(options: Options) -> Result<()> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let sdk = Sdk::discover()?;
    let guard = Interrupt::listen()?;
    let work = tempfile::Builder::new().prefix("bndroid-apks-").tempdir()?;
    let mut prepared = Prepared::new(&sdk, options, &repo, work.path())?;
    let mut report = prepared.report(&repo)?;
    println!("正在启动一次性 Android 设备。");
    let outcome =
        Session::open(sdk.clone(), &prepared.avd, guard.stop.clone()).and_then(|mut session| {
            let result = prepared.interact(&mut session, &sdk, &mut report);
            if result.is_err() && report.folder.is_some() {
                report.failure(&mut session);
                if (prepared.opts.hardware || prepared.opts.camera_demo)
                    && let Ok(crashes) = session.shell(&["logcat", "-b", "crash", "-d", "-t", "60"])
                {
                    for row in crashes
                        .lines()
                        .filter(|line| line.contains("AndroidRuntime"))
                        .take(45)
                    {
                        eprintln!("{row}");
                    }
                }
            }
            result
        });
    report.finish(outcome.is_ok())?;
    work.close()?;
    println!("Android SDK 临时设备已清理。");
    if guard.stop.load(Ordering::SeqCst) && report.folder.is_none() {
        return Ok(());
    }
    outcome?;
    if let Some(dir) = &report.folder {
        let count = report.data["screens"].as_object().map_or(0, |v| v.len());
        println!("已核对 {count} 张画面。实际完成的操作见本机记录。");
        if prepared.opts.postcards {
            println!(
                "POSTCARDS_OK runtime=sdk expansions=2 frames=3 evidence={}",
                dir.display()
            )
        }
    }
    Ok(())
}
