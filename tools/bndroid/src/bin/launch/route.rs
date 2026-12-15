//! Reduce typed options to a small set of scenario calls. Every submitted
//! value must be consumed by its route. Do not forward unused flags.
use super::options::Options;
use anyhow::{Result, bail, ensure};
use serde::Serialize;
use serde_json::{Map, Value, json};

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Route {
    Menu,
    Guide,
    Review,
    Guest,
    Android,
    Postcards,
    DeviceTree,
    DeviceCheck,
    DeviceKit,
}

#[derive(Debug, Serialize)]
pub(super) struct Plan {
    pub route: Route,
    pub args: Map<String, Value>,
}

impl Plan {
    fn only(&self, names: &[&str]) -> Result<()> {
        if let Some(key) = self.args.keys().find(|s| !names.contains(&s.as_str())) {
            bail!("该模式不支持 --{}", key.replace('_', "-"))
        }
        Ok(())
    }
    fn rename(&mut self, from: &str, to: &str) {
        if let Some(v) = self.args.remove(from) {
            self.args.insert(to.into(), v);
        }
    }
    fn take_flag(&mut self, name: &str) -> bool {
        self.args.remove(name).is_some()
    }
    fn set(&mut self, name: &str, value: Value) {
        self.args.insert(name.to_owned(), value);
    }
}
const FIXED: &[&str] = &["demo", "android", "locale", "capture", "bndroid_keyboard"];
const SDK: &[&str] = &[
    "android",
    "demo",
    "apk",
    "app_file",
    "install",
    "locale",
    "settle",
    "component",
    "capture",
    "flow",
    "exercise",
    "notifications",
    "online",
    "photo",
    "picker_file",
    "bndroid_keyboard",
    "check_home",
    "open_file",
    "mime_type",
    "view",
    "search",
    "share_text",
    "share_file",
    "share_out",
    "landscape",
    "camera",
    "camera_poster",
];

impl Options {
    pub fn plan(&self, interactive: bool) -> Result<Plan> {
        if let Some(delay) = self.settle {
            ensure!(
                (0.0..=60.0).contains(&delay) && self.capture,
                "--settle 需要 --capture，等待时间为 0 到 60 秒。"
            );
        }
        let Value::Object(mut args) = serde_json::to_value(self)? else {
            unreachable!()
        };
        args.retain(|_, v| !matches!(v, Value::Bool(false) | Value::Null));
        let mut plan = Plan {
            route: Route::Guest,
            args,
        };
        if let Some(ref sources) = self.app_file {
            plan.only(&[
                "android",
                "apk",
                "app_file",
                "exercise",
                "locale",
                "capture",
                "settle",
                "component",
            ])?;
            ensure!(self.apk.is_some(), "--app-file 需要 --apk。");
            ensure!(
                !self.exercise || self.android,
                "自研内核请使用 --app-file 和 --capture 直接运行离线数据。"
            );
            bndroid_tools::app_files::names(sources)?;
        }
        if self.exercise {
            plan.only(&[
                "android",
                "apk",
                "capture",
                "exercise",
                "app_file",
                "notifications",
                "component",
                "locale",
                "settle",
            ])?;
            ensure!(
                self.apk.is_some()
                    && self.capture
                    && self.locale.as_deref().is_none_or(|v| v == "en-US"),
                "--exercise 需要 --apk 和 --capture，操作脚本固定使用 en-US。"
            );
            plan.set("locale", json!("en-US"));
        }
        if self.device_tree.is_some() {
            plan.only(&["device_tree"])?;
            plan.route = Route::DeviceTree;
            return Ok(plan);
        }
        if self.device_check || self.device_kit {
            let (route, option) = if self.device_check {
                (Route::DeviceCheck, "device_check")
            } else {
                (Route::DeviceKit, "device_kit")
            };
            plan.only(&[option])?;
            plan.route = route;
            return Ok(plan);
        }
        if self.guide {
            plan.route = Route::Guide;
            plan.only(&["guide", "locale"])?;
            return Ok(plan);
        }
        if self.review.is_some() {
            plan.route = Route::Review;
            plan.only(&["review"])?;
            ensure!(
                self.review
                    .as_ref()
                    .is_some_and(|r| (3..=8).contains(&r.len())),
                "请选择三至八个运行目录。"
            );
            return Ok(plan);
        }
        if self.demo.as_deref() == Some("postcards") {
            plan.route = Route::Postcards;
            plan.only(if self.android {
                FIXED
            } else {
                &["demo", "locale", "capture"]
            })?;
            plan.take_flag("demo");
            plan.take_flag("bndroid_keyboard");
            if self.android {
                plan.route = Route::Android;
                plan.take_flag("android");
                plan.set("postcards", json!(true));
            }
            return Ok(plan);
        }
        if self.android
            || matches!(
                self.demo.as_deref(),
                Some("phone" | "camera" | "hardware" | "video" | "android" | "maps")
            )
        {
            return self.android_plan(plan);
        }
        if plan.args.is_empty() {
            plan.route = Route::Menu;
            return Ok(plan);
        }
        ensure!(self.share_file.is_none(), "--share-file 需要 --android。");
        self.guest_plan(plan, interactive)
    }

    fn android_plan(&self, mut plan: Plan) -> Result<Plan> {
        let demo = self.demo.as_deref();
        match demo {
            Some("phone") => {
                plan.only(&[FIXED, &["check_home"]].concat())?;
                ensure!(
                    !self.check_home || self.capture,
                    "--check-home 需要 --capture。"
                );
                plan.set("phone", json!(true));
            }
            Some(name @ ("hardware" | "maps")) => {
                plan.only(FIXED)?;
                plan.set(name, json!(true));
            }
            Some("camera") => {
                plan.only(&[FIXED, &["camera", "camera_poster", "share_out"]].concat())?;
                plan.set("camera_demo", json!(true));
            }
            Some("reader" | "video") => {
                plan.only(FIXED)?;
                plan.set(
                    if demo == Some("video") {
                        "video"
                    } else {
                        "reader"
                    },
                    json!(true),
                );
            }
            None | Some("android") => {
                plan.only(SDK)?;
                ensure!(
                    !self.notifications || self.exercise,
                    "--android 只在预设的秒表操作中支持 --notifications。"
                );
                let content = self.open_file.is_some()
                    || self.view.is_some()
                    || self.share_text.is_some()
                    || self.search.is_some()
                    || self.share_file.is_some();
                ensure!(
                    self.share_file
                        .as_ref()
                        .is_none_or(|files| (1..=8).contains(&files.len())),
                    "分享一次最多 8 个文件。"
                );
                ensure!(
                    !self.check_home || self.apk.is_none() && self.capture && !self.landscape,
                    "桌面验收需要 --android --check-home --capture 和竖屏。若要同时安装应用，请用 --install。"
                );
                ensure!(
                    self.component.is_none() || self.apk.is_some(),
                    "指定应用入口时需要同时使用 --apk。"
                );
                ensure!(
                    self.flow.is_none() || self.capture && self.apk.is_some(),
                    "--flow 需要 --apk 和 --capture。"
                );
                ensure!(
                    !content || !self.check_home && self.flow.is_none(),
                    "指定打开内容的启动方式不能与 --flow 或 --check-home 同时使用。"
                );
                ensure!(
                    self.mime_type.is_none() || self.open_file.is_some() || self.view.is_some(),
                    "--mime-type 需要 --view 或 --open-file。"
                );
                ensure!(
                    self.view.is_none() && self.search.is_none() || self.apk.is_some(),
                    "--view 和 --search 需要指定 --apk。"
                );
                ensure!(
                    self.photo.is_none() || self.picker_file.is_none(),
                    "请分别使用 --photo 或 --picker-file。"
                );
            }
            Some(_) => bail!("--android 与自研内核演示分开运行。"),
        }
        ensure!(
            !self.capture || self.share_out.is_none(),
            "--share-out 需要手动确认，请省略 --capture。"
        );
        plan.route = Route::Android;
        plan.take_flag("android");
        plan.take_flag("demo");
        for (from, to) in [
            ("install", "installs"),
            ("component", "entry"),
            ("photo", "photos"),
            ("picker_file", "files"),
            ("bndroid_keyboard", "keyboard"),
            ("check_home", "tour"),
            ("mime_type", "mime"),
            ("landscape", "wide"),
            ("camera_poster", "poster"),
        ] {
            plan.rename(from, to);
        }
        Ok(plan)
    }

    fn guest_plan(&self, mut plan: Plan, interactive: bool) -> Result<Plan> {
        ensure!(
            !self.camera
                && self.camera_poster.is_none()
                && !self.online
                && !self.landscape
                && !self.bndroid_keyboard
                && self.install.is_none(),
            "该选项需要 --android。"
        );
        let app = self.apk.is_some();
        let demo = self.demo.as_deref();
        let notes = demo == Some("notes");
        let name = if plan.take_flag("suite") {
            plan.only(&[
                "with_clock",
                "with_opencalc",
                "with_bill",
                "with_address",
                "with_contacts",
            ])?;
            "suite"
        } else if plan.take_flag("check") || self.history {
            plan.only(&["history"])?;
            if plan.take_flag("history") {
                "history"
            } else {
                "check"
            }
        } else if self.inspect.is_some() {
            plan.only(&["inspect", "locale"])?;
            plan.rename("inspect", "apk");
            "inspect"
        } else {
            ensure!(
                !self.with_opencalc
                    && !self.with_clock
                    && !self.with_address
                    && !self.with_bill
                    && !self.with_contacts,
                "追加应用验收选项需要 --suite。"
            );
            ensure!(app || demo.is_some(), "请选择 --apk 或 --demo。");
            ensure!(self.component.is_none() || app, "--component 需要 --apk。");
            ensure!(
                !self.documents && self.save_to.is_none() && self.edit_copy.is_none()
                    || app
                    || matches!(demo, Some("textpad" | "edit")),
                "文档编辑需要 --apk、--demo textpad 或 --demo edit。"
            );
            ensure!(
                !self.notifications || notes || app || demo == Some("notifications"),
                "--notifications 需要 --apk 或 --demo notes。"
            );
            ensure!(
                self.picker_file.is_none() || notes || app,
                "--picker-file 需要 --apk 或 --demo notes。"
            );
            ensure!(
                self.send_to_notes.is_none()
                    || self.pair_notes && self.open_file.is_some() && self.capture,
                "--send-to-notes 需要 --pair-notes、--open-file 和 --capture。"
            );
            ensure!(
                app || (self.photo.is_none()
                    && !self.pair_notes
                    && self.pair_with.is_none()
                    && !self.temporary_contacts
                    && self.view.is_none()
                    && self.tcp.is_none()),
                "此选项需要 --apk。"
            );
            ensure!(
                self.search.is_none() || app || matches!(demo, Some("directory" | "contacts")),
                "--search 需要 --apk、--demo directory 或 --demo contacts。"
            );
            ensure!(
                app || notes
                    || self.share_text.is_none()
                        && self.open_file.is_none()
                        && self.share_action.is_none()
                        && self.share_out.is_none(),
                "此选项需要 --apk 或 --demo notes。"
            );
            ensure!(
                !self.temporary_media || app && self.open_file.is_some(),
                "--temporary-media 需要 --apk 和 --open-file。"
            );
            ensure!(
                self.mime_type.is_none() || self.view.is_some() || self.open_file.is_some(),
                "--mime-type 需要 --view 或 --open-file。"
            );
            ensure!(
                self.vcard.is_none() || app || demo == Some("contacts"),
                "--vcard 需要 --apk 或 --demo contacts。"
            );
            ensure!(
                app && self.capture || !self.check_home && self.flow.is_none(),
                "--check-home 或 --flow 需要 --apk 和 --capture。"
            );
            ensure!(
                self.settle.is_none() || app || demo == Some("album"),
                "--settle 需要 --apk 或 --demo album。"
            );
            plan.take_flag("demo");
            plan.rename("picker_file", "picker_files");
            plan.rename("photo", "photos");
            if app { "apk" } else { demo.unwrap() }
        };
        plan.set("name", json!(name));
        if interactive {
            plan.set("interactive", json!(true));
        }
        Ok(plan)
    }
}
