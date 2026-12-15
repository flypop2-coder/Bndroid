//! Stage and authenticate all host input before starting Android.
use super::{
    Options,
    content::{Budget, Input, Request},
    device::{self, NOTES},
    export::Destination,
    files::{self, Import},
    flow::Flow,
    image,
    install::{self, Catalog},
    report::Report,
    samples,
};
use crate::{
    apps,
    avd::{self, Sdk},
    packages::Package,
};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{mem, path::Path};

pub(super) struct Prepared {
    pub opts: Options,
    pub avd: avd::Options,
    pub catalog: Catalog,
    pub budget: Budget,
    pub files: Vec<Import>,
    pub app_data: Vec<crate::app_files::Data>,
    pub extra: Vec<Package>,
    pub builtins: Vec<Package>,
    pub start: bool,
    pub entry: Option<String>,
    pub flow: Option<Flow>,
    pub exercise: Option<crate::exercise::Plan>,
    pub request: Option<Request>,
    pub export: Option<Destination>,
}

impl Options {
    fn validate(&self) -> Result<()> {
        let demo = [
            self.phone,
            self.maps,
            self.reader,
            self.camera_demo,
            self.hardware,
            self.video,
            self.postcards,
        ]
        .into_iter()
        .filter(|v| *v)
        .count();
        let content = [
            self.open_file.is_some(),
            self.share_text.is_some(),
            !self.share_file.is_empty(),
            self.search.is_some(),
            self.view.is_some(),
        ]
        .into_iter()
        .filter(|v| *v)
        .count();
        ensure!(
            self.locale.as_deref().is_none_or(crate::valid_locale),
            "不支持此语言。"
        );
        ensure!(
            self.settle
                .is_none_or(|v| self.capture && (0.0..=60.).contains(&v)),
            "等待时间须在 0 到 60 秒之间。"
        );
        ensure!(demo <= 1 && content <= 1, "请选择一种启动方式。");
        ensure!(
            self.app_file.is_empty()
                || (self.apk.is_some()
                    && !self.online
                    && self.installs.is_empty()
                    && self.share_out.is_none()
                    && demo == 0
                    && content == 0
                    && !self.tour
                    && self.flow.is_none()),
            "应用数据仅可导入单应用离线会话。"
        );
        ensure!(
            !self.tour || self.capture && !self.wide && self.apk.is_none() && content == 0,
            "桌面验收需要竖屏与独立的截图会话。"
        );
        ensure!(
            self.share_out.is_none() || !self.capture,
            "导出需要手动确认。"
        );
        ensure!(
            self.entry.is_none() || self.apk.is_some(),
            "请先指定主应用。"
        );
        ensure!(
            self.flow.is_none() || self.capture && self.apk.is_some() && content == 0,
            "操作脚本需要 --apk 和 --capture。"
        );
        ensure!(
            self.photos.is_empty() || self.files.is_empty(),
            "请分别使用 --photo 或 --picker-file。"
        );
        ensure!(
            self.mime.is_none() || self.view.is_some() || self.open_file.is_some(),
            "--mime-type 需要 --view 或 --open-file。"
        );
        if demo != 0 {
            ensure!(
                self.apk.is_none()
                    && !self.online
                    && !self.wide
                    && content == 0
                    && self.installs.is_empty()
                    && self.photos.is_empty()
                    && self.files.is_empty()
                    && self.settle.is_none()
                    && (!self.tour || self.phone)
                    && (self.camera_demo
                        || (!self.camera && self.poster.is_none() && self.share_out.is_none())),
                "演示仅使用指定的本地输入。"
            );
        }
        Ok(())
    }
    fn input(&mut self) -> Option<Input> {
        self.open_file
            .take()
            .map(Input::File)
            .or_else(|| self.share_text.take().map(Input::Text))
            .or_else(|| self.view.take().map(Input::View))
            .or_else(|| self.search.take().map(Input::Search))
            .or_else(|| {
                (!self.share_file.is_empty()).then(|| Input::Share(mem::take(&mut self.share_file)))
            })
    }
}

impl Prepared {
    pub fn new(sdk: &Sdk, mut opts: Options, repo: &Path, root: &Path) -> Result<Self> {
        opts.validate()?;
        if opts.maps {
            super::maps::inputs(&mut opts, repo)?;
        }
        let locale = opts.locale.take().unwrap_or_else(|| "zh-CN".to_owned());
        println!("Bndroid  ·  Android SDK 兼容模式  ·  Android 16  ·  {locale}");
        println!(
            "使用独立临时模拟器，关闭窗口即清除应用和数据。{}",
            if opts.online {
                "应用可使用模拟器网络。"
            } else {
                "安装前将关闭 Wi-Fi 和移动网络。"
            }
        );
        if opts.capture {
            println!("截图和运行记录会保留在本机，请仅使用可信应用和可公开的示例数据。")
        }
        let export = opts
            .share_out
            .as_deref()
            .map(Destination::open)
            .transpose()?;
        if export.is_some() {
            println!("可从设备端确认保存一个不超过 6 MiB 的文件。")
        }
        opts.keyboard |= opts.phone || opts.postcards;
        let camera =
            opts.hardware || opts.phone || opts.camera_demo || opts.camera || opts.poster.is_some();
        if camera {
            println!("使用虚拟场景后置镜头和模拟前置镜头，不采集 Mac 摄像头或麦克风。")
        }
        let poster = opts
            .poster
            .as_deref()
            .map(|p| image::poster(root, p))
            .transpose()?;
        if poster.is_some() {
            println!("获相机权限的应用可见指定海报。")
        }
        let avd = avd::Options {
            locale,
            online: opts.online,
            headless: opts.capture,
            camera,
            poster,
        };
        let catalog = Catalog::default();
        let pins = if opts.phone {
            samples::optional(repo)?
        } else if opts.video {
            vec![&samples::VIDEO]
        } else if opts.reader {
            vec![&samples::READER]
        } else {
            vec![]
        };
        let mut paths = Vec::new();
        if let Some(path) = &opts.apk {
            paths.push(path.clone())
        }
        paths.append(&mut opts.installs);
        for pin in &pins {
            let path = pin.path(repo);
            ensure!(path.is_file(), "请将演示 APK 保存在 {}", path.display());
            paths.push(path)
        }
        if opts.postcards {
            println!("正在本机生成明信片 XAPK。点击图片或下方选项可以切换风景。");
            paths.push(samples::postcard(sdk, repo, root)?)
        }
        if opts.hardware || opts.phone || opts.camera_demo {
            apps::build(&sdk.root, root, apps::App::Device)?;
            paths.push(root.join("device.apk"));
            if opts.hardware || opts.camera_demo {
                opts.entry = Some(
                    if opts.camera_demo {
                        "org.bndroid.device.CameraActivity"
                    } else {
                        "org.bndroid.device.DeviceActivity"
                    }
                    .to_owned(),
                );
            }
        }
        if opts.phone {
            paths.push(apps::bill(&sdk.root, root, false)?)
        }
        let extra = catalog.stage(sdk, root, &paths, &avd.locale)?;
        if opts.maps {
            let app = &extra[0];
            let plan = crate::exercise::Plan::for_release(
                &app.identity.package,
                &app.install_sha256,
                true,
            )?;
            ensure!(
                app.parts.is_empty()
                    && app.expansions.is_empty()
                    && plan.app == crate::exercise::App::MapDownload,
                "离线地图应用与预期版本不符。"
            );
            opts.entry = Some(plan.launcher.into());
        }
        if opts.phone || opts.camera_demo || opts.hardware {
            let device = extra.get(pins.len()).context("缺少随身工具。")?;
            ensure!(
                device.identity.package == "org.bndroid.device"
                    && device.signers.as_slice() == [samples::LOCAL_SIGNER]
                    && device.parts.is_empty()
                    && device.expansions.is_empty(),
                "随身工具身份不符。"
            );
        }
        let app_data = if opts.app_file.is_empty() {
            Vec::new()
        } else {
            crate::app_files::stage(&opts.app_file, root)?
        };
        if opts.maps {
            super::checks::maps::validate(&app_data)?;
        }
        for (pin, app) in pins.iter().zip(&extra) {
            pin.verify(app)?;
        }
        if opts.phone {
            samples::check_bill(extra.last().context("未能构建分账应用。")?)?
        }
        let start = opts.hardware
            || opts.camera_demo
            || opts.apk.is_some()
            || opts.video
            || opts.reader
            || opts.postcards;
        let target = if start {
            &extra.first().context("缺少主应用。")?.identity.package
        } else {
            NOTES
        };
        let entry = opts
            .entry
            .as_deref()
            .map(|e| device::component(e, target))
            .transpose()?;
        ensure!(!opts.notifications || opts.exercise, "此模式不支持通知。");
        let exercise = if opts.exercise {
            ensure!(
                opts.apk.is_some()
                    && !opts.online
                    && opts.capture
                    && !opts.wide
                    && avd.locale == "en-US"
                    && opts.flow.is_none()
                    && extra.len() == 1
                    && extra[0].parts.is_empty()
                    && extra[0].expansions.is_empty(),
                "应用操作仅支持独立的英文竖屏离线会话。"
            );
            let app = &extra[0];
            let plan = crate::exercise::Plan::for_release(
                &app.identity.package,
                &app.install_sha256,
                true,
            )?;
            ensure!(
                opts.notifications == (plan.app == crate::exercise::App::Stopwatch),
                "只有指定版本的秒表操作需要同时指定 --notifications，仅在临时模拟器内有效。"
            );
            if !app_data.is_empty() {
                ensure!(
                    plan.app == crate::exercise::App::MapDownload,
                    "只有离线地图操作支持导入自带数据。"
                );
                super::checks::maps::validate(&app_data)?;
                opts.settle = Some(opts.settle.unwrap_or(0.).max(3.));
            }
            if plan.app == crate::exercise::App::Markor {
                opts.settle = Some(opts.settle.unwrap_or(0.).max(8.));
            }
            if let Some(name) = &entry {
                plan.check_launcher(name)?;
            }
            Some(plan)
        } else {
            None
        };
        let flow = if opts.postcards {
            samples::check_postcard(&extra[0])?;
            opts.capture
                .then(|| Flow::postcard(&extra[0].install_sha256, &avd.locale))
        } else if let Some(path) = &opts.flow {
            Some(Flow::load(path, root, &extra[0], entry.as_deref())?)
        } else {
            None
        };
        let files = if opts.phone {
            samples::media(
                repo,
                root,
                pins.iter().any(|p| p.package == samples::READER.package),
            )?
        } else {
            if !opts.photos.is_empty() || !opts.files.is_empty() {
                println!(
                    "你选择的文件会复制到临时 Android 共享存储。应用可以按系统权限访问副本及元数据。"
                )
            }
            if !opts.photos.is_empty() {
                files::imports(root, &opts.photos, true)?
            } else {
                files::imports(root, &opts.files, false)?
            }
        };
        if opts.reader {
            opts.open_file = Some(samples::document(repo));
            println!("点右侧翻到第二页，点左侧返回。点页面中央显示阅读工具。");
        }
        if opts.video {
            println!("正在本地生成一分钟的 H.264 短片。单击画面显示控件，左右拖动调整进度。");
            opts.open_file = Some(samples::video(root)?);
        }
        let budget = Budget::default();
        let request = if let Some(input) = opts.input() {
            println!("将向指定应用发送启动内容。应用、截图或日志可能保留副本。");
            let req =
                budget.prepare(target, entry.as_deref(), input, opts.mime.as_deref(), root)?;
            if opts.reader {
                samples::check_document(req.facts["sha256"].as_str().context("缺少 PDF 摘要。")?)?;
            }
            Some(req)
        } else {
            None
        };
        println!("正在构建 Bndroid 桌面和随手记。");
        let builtins = install::builtins(sdk, root, &extra, !opts.capture || request.is_some())?;
        Ok(Self {
            opts,
            avd,
            catalog,
            budget,
            files,
            app_data,
            extra,
            builtins,
            start,
            entry,
            flow,
            exercise,
            request,
            export,
        })
    }
    pub fn report(&self, repo: &Path) -> Result<Report> {
        let apps = self
            .builtins
            .iter()
            .chain(&self.extra)
            .map(install::receipt)
            .collect();
        let imports = self.files.iter().map(Import::receipt).collect();
        let mut report = Report::new(
            repo,
            self.opts.capture,
            &self.avd.locale,
            self.opts.online,
            apps,
            imports,
        )?;
        if self.opts.phone {
            report.check("local-phone-demo")
        }
        if self.start {
            report.data["target"] = json!(self.extra[0].identity.package)
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_mixed_requests_before_staging() {
        for options in [
            json!({"capture":true,"share_out":"."}),
            json!({"apk":"file","reader":true}),
            json!({"camera_demo":true,"phone":true}),
            json!({"postcards":true,"online":true}),
            json!({"share_text":"a","share_file":["b"]}),
            json!({"tour":true,"wide":true,"capture":true}),
            json!({"locale":"unsupported"}),
            json!({"flow":"file"}),
            json!({"entry":".Any"}),
            json!({"settle":61,"capture":true}),
            json!({"video":true,"poster":"file"}),
        ] {
            assert!(
                serde_json::from_value::<Options>(options)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
        assert!(serde_json::from_value::<Options>(json!({"adb":"/x"})).is_err());
    }
}
