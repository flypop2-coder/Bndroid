//! Capture evidence. The report contains identities, hashes and dimensions,
//! never commands, input strings, staging names, or raw Android diagnostics.
use super::{
    device::{self, Device, HOME, NOTES},
    image::Pixels,
};
use crate::digest;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

fn now() -> Result<String> {
    Ok(OffsetDateTime::now_utc().format(&Rfc3339)?)
}

pub struct Report {
    pub data: Value,
    pub folder: Option<PathBuf>,
    order: Vec<String>,
}
impl Report {
    pub fn new(
        repo: &Path,
        capture: bool,
        locale: &str,
        online: bool,
        apps: Vec<Value>,
        imports: Vec<Value>,
    ) -> Result<Self> {
        let data = json!({"runtime":"android-sdk","sdk":36,"abi":"arm64-v8a","hardware":"emulator","temporary":true,
            "locale":locale,"online":online,"started":now()?,"apps":apps,"imports":imports,"checks":["verified-apks"],"screens":{},"status":"failed"});
        let folder = if capture {
            let root = repo.join(".bndroid/android-sdk");
            fs::create_dir_all(&root)?;
            let folder = tempfile::Builder::new()
                .prefix("run.")
                .tempdir_in(root)?
                .keep();
            println!("本次 SDK 截图记录  {}", folder.display());
            Some(folder)
        } else {
            None
        };
        Ok(Self {
            data,
            folder,
            order: vec![],
        })
    }
    pub fn check(&mut self, name: &str) {
        self.data["checks"]
            .as_array_mut()
            .unwrap()
            .push(json!(name))
    }
    pub fn dir(&self) -> Result<&Path> {
        self.folder.as_deref().context("未启用截图。")
    }
    pub fn picture(&self, name: &str) -> Result<Pixels> {
        Pixels::load(&self.dir()?.join(format!("{name}.png")))
    }
    pub fn screen(&mut self, device: &mut impl Device, name: &str, owner: &str) -> Result<()> {
        for attempt in 0..3 {
            let mut before = if owner.is_empty() {
                None
            } else {
                device::current(device)?
            };
            if !owner.is_empty() && before.as_ref().is_none_or(|f| f.0 != owner) {
                ensure!(name != "stopped", "窗口已变化。");
                before = Some((owner.to_owned(), device::wait_focus(device, owner, 7)?));
            }
            let raw = device.raw(&["exec-out", "screencap", "-p"], 20, &[], None)?;
            let frame = Pixels::decode(&raw)?;
            if owner.is_empty() || before == device::current(device)? {
                let focus = before.map(|(package, activity)| format!("{package}/{activity}"));
                fs::write(self.dir()?.join(format!("{name}.png")), &raw)?;
                if !self.data["screens"][name].is_object() {
                    self.order.push(name.into())
                }
                self.data["screens"][name] = json!({"width":frame.width,"height":frame.height,"sha256":digest(&raw),"focus":focus});
                return Ok(());
            }
            ensure!(name != "stopped" && attempt != 2, "截图时前台活动已变化。");
            thread::sleep(Duration::from_millis(320));
        }
        bail!("截图未完成。")
    }
    pub fn failure(&mut self, device: &mut impl Device) {
        let after = self.data["checks"]
            .as_array()
            .and_then(|list| list.last())
            .cloned()
            .unwrap_or_else(|| json!("startup"));
        self.data["failure"] = json!({"kind":"verification","after":after});
        if let Ok(Some((pkg, activity))) = device::current(device)
            && (device::permission_dialog(&pkg)
                || matches!(pkg.as_str(), HOME | NOTES)
                || self.data["target"] == pkg)
        {
            self.data["failure"]["focus"] = json!(format!("{pkg}/{activity}"));
            if device::permission_dialog(&pkg) {
                self.data["failure"]["kind"] = json!("permission-dialog");
                self.data["failure"]["hint"] =
                    json!("Android 正在等待权限选择。请去掉 --capture，在模拟器窗口中自行选择。");
            }
            let _ = self.screen(device, "stopped", &pkg);
        }
    }
    pub fn finish(&mut self, ok: bool) -> Result<()> {
        let Some(dir) = &self.folder else {
            return Ok(());
        };
        self.data["finished"] = json!(now()?);
        if ok {
            self.data["status"] = json!("ok")
        }
        self.data["order"] = json!(self.order);
        fs::write(
            dir.join("session.json"),
            serde_json::to_vec_pretty(&self.data)?,
        )?;
        fs::write(dir.join("index.html"), self.page()?)?;
        println!("本机记录  file://{}/index.html", dir.display());
        Ok(())
    }
    fn page(&self) -> Result<String> {
        use std::fmt::Write;
        let locale = self.data["locale"].as_str().context("缺少语言。")?;
        let i = match locale {
            "zh-CN" => 1,
            "ja-JP" => 2,
            "ko-KR" => 3,
            _ => 0,
        };
        let success = self.data["status"] == "ok";
        let status = if success {
            ["Complete", "已完成", "完了", "완료"]
        } else {
            ["Incomplete", "未通过", "未完了", "미완료"]
        }[i];
        let subtitle = [
            "Temporary device",
            "一次性设备",
            "一時デバイス",
            "임시 기기",
        ][i];
        let apps = [
            "Installed apps",
            "本次安装",
            "インストールしたアプリ",
            "설치한 앱",
        ][i];
        let records = ["Session record", "完整记录", "セッション記録", "세션 기록"][i];
        let target = self.data["target"].as_str().unwrap_or(HOME);
        let mut html = format!(
            r#"<!doctype html><html lang="{locale}"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Bndroid · Android SDK</title><style>{}</style>
<body><header><span>Bndroid  /  Android SDK 36</span><a href="session.json">{records} ↗</a></header>
<main><small>{subtitle}  ·  {locale}  ·  {status}</small><h1>{}</h1>"#,
            include_str!("report.css"),
            escape(target)
        );
        if let Some(failure) = self.data.get("failure") {
            let hint = failure["hint"].as_str().unwrap_or_default();
            let last = failure["after"].as_str().unwrap_or("startup");
            write!(html, "<aside>{}  {}</aside>", escape(last), escape(hint))?;
        }
        html.push_str("<p>");
        for check in self.data["checks"].as_array().context("无效的验收记录。")? {
            write!(
                html,
                "<span>{}</span> ",
                escape(check.as_str().unwrap_or_default())
            )?;
        }
        html.push_str("</p><section>");
        for name in &self.order {
            let key = escape(name);
            let info = &self.data["screens"][name];
            let class = if info["width"] == 1600 {
                "wide"
            } else {
                "phone"
            };
            write!(
                html,
                r#"<figure class="{class}"><a href="{key}.png"><img loading="lazy" src="{key}.png" alt="{key}"></a><figcaption>{key}</figcaption></figure>"#
            )?;
        }
        write!(html, "</section><h2>{apps}</h2>")?;
        for app in self.data["apps"].as_array().context("无效的安装记录。")? {
            write!(
                html,
                "<article>{}  ·  {}<code>{}</code></article>",
                escape(app["package"].as_str().unwrap_or("")),
                escape(app["version"].as_str().unwrap_or("")),
                escape(app["install_sha256"].as_str().unwrap_or(""))
            )?;
        }
        html.push_str("</main></body></html>");
        Ok(html)
    }
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escaped_text_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut report = Report::new(dir.path(), true, "ko-KR", false, vec![], vec![]).unwrap();
        report.data["target"] = json!("<unsafe>");
        report.order = vec!["home".into(), "activity".into(), "returned".into()];
        report.data["screens"] = json!({"activity":{"width":1600}});
        report.finish(false).unwrap();
        let html = report.page().unwrap();
        assert!(html.contains("&lt;unsafe&gt;") && !html.contains("<unsafe>"));
        assert!(html.find("home.png") < html.find("activity.png"));
        assert!(html.contains("class=\"wide\""));
        assert!(!html.contains(dir.path().to_str().unwrap()));
    }
}
