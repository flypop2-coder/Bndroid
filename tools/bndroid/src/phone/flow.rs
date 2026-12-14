//! Bounded accessibility checks. A flow is tied to one package, launcher
//! and installation digest. Match exactly one view before sending input.
use super::{
    device::{self, Device, NOTES},
    files,
    report::Report,
    ui::{field, input, locate},
};
use crate::{
    digest,
    packages::{self, Package},
};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::Path, thread, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flow {
    package: String,
    component: String,
    install_sha256: String,
    steps: Vec<Step>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    tap: Option<String>,
    #[serde(rename = "type")]
    input: Option<String>,
    text: Option<String>,
    expect: Option<Expected>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expected {
    id: String,
    text: String,
}
fn identifier(value: &str) -> bool {
    (1..=80).contains(&value.len())
        && value.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
impl Flow {
    pub fn load(path: &Path, work: &Path, app: &Package, component: Option<&str>) -> Result<Self> {
        let file = packages::capture(&files::local(path)?, &work.join("flow.json"), 16384)
            .context("请选择不超过 16 KiB 的 JSON 操作脚本。")?;
        let flow: Self =
            serde_json::from_slice(&fs::read(file.path)?).context("操作脚本格式无效。")?;
        flow.validate()?;
        flow.identity(app, component)?;
        Ok(flow)
    }
    pub fn postcard(install_sha256: &str, locale: &str) -> Self {
        let (first, last) = match locale {
            "zh-CN" => ("海湾入暮", "远山初雪"),
            "ja-JP" => ("夕暮れの入り江", "峰の向こう"),
            "ko-KR" => ("해 질 녘 바다", "능선 너머"),
            _ => ("The evening tide", "Beyond the ridge"),
        };
        let turn = |id: &str, title: &str| Step {
            tap: Some(id.into()),
            input: None,
            text: None,
            expect: Some(Expected {
                id: "title".into(),
                text: title.into(),
            }),
        };
        Self {
            package: "org.bndroid.expansion".into(),
            component: "org.bndroid.expansion.Postcards".into(),
            install_sha256: install_sha256.into(),
            steps: vec![turn("coast_button", first), turn("lake_button", last)],
        }
    }
    pub fn bill(install_sha256: &str, locale: &str) -> Self {
        let [unequal, saved, count, equal] = match locale {
            "zh-CN" => [
                "1 人付 ¥33.34，2 人付 ¥33.33",
                "已暂存",
                "2 人",
                "3 人平分，合计 ¥100.02",
            ],
            "ja-JP" => [
                "1 人が ¥33.34、2 人が ¥33.33",
                "保存済",
                "2 人",
                "3 人で均等 · 合計 ¥100.02",
            ],
            "ko-KR" => [
                "1명 ¥33.34, 2명 ¥33.33",
                "저장됨",
                "2명",
                "3명 균등 · 합계 ¥100.02",
            ],
            _ => [
                "1 × ¥33.34 + 2 × ¥33.33",
                "Saved",
                "2",
                "3 ways · Total ¥100.02",
            ],
        };
        let steps = [
            ("digit1", "amount", "¥1"),
            ("digit0", "amount", "¥10"),
            ("digit0", "result", "¥50.00"),
            ("more", "shares", unequal),
            ("dot", "amount", "¥100."),
            ("digit0", "amount", "¥100.0"),
            ("digit2", "result", "¥33.34"),
            ("save", "save", saved),
            ("clear", "amount", "¥0"),
            ("less", "count", count),
            ("restore", "shares", equal),
        ]
        .into_iter()
        .map(|(id, field, text)| Step {
            tap: Some(id.into()),
            input: None,
            text: None,
            expect: Some(Expected {
                id: field.into(),
                text: text.into(),
            }),
        })
        .collect();
        Self {
            package: "org.bndroid.bill".into(),
            component: "org.bndroid.bill.BillActivity".into(),
            install_sha256: install_sha256.into(),
            steps,
        }
    }
    pub fn identity(&self, app: &Package, entry: Option<&str>) -> Result<()> {
        let expected = entry
            .or_else(|| (!app.identity.launch.is_empty()).then_some(app.identity.launch.as_str()));
        ensure!(
            self.package == app.identity.package
                && self.install_sha256 == app.install_sha256
                && expected.is_none_or(
                    |e| device::component(e, &self.package).is_ok_and(|a| a == self.component)
                ),
            "操作脚本的包名、入口或安装摘要与本次 APK 不一致。"
        );
        Ok(())
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            packages::valid_package(&self.package)
                && device::component(&self.component, &self.package)? == self.component
                && self.install_sha256.len() == 64
                && self
                    .install_sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && (1..=16).contains(&self.steps.len())
                && self.steps.last().is_some_and(|s| s.expect.is_some()),
            "脚本需要包名、MAIN 入口、安装摘要和 1 到 16 步操作，最后一步须有文字核对。"
        );
        let mut total = 0;
        for step in &self.steps {
            match (&step.tap, &step.input, &step.text) {
                (Some(tap), None, None) if identifier(tap) => {}
                (None, Some(id), Some(text)) if identifier(id) && step.expect.is_some() => {
                    ensure!(
                        (1..=48).contains(&text.len())
                            && text.bytes().all(|c| c.is_ascii_alphanumeric() || c == b' '),
                        "输入步骤只接受 1 到 48 个英文字母、数字或空格。"
                    );
                    total += text.len()
                }
                _ => bail!("请为每一步指定一个控件名。"),
            }
            if let Some(expected) = &step.expect {
                ensure!(
                    identifier(&expected.id) && expected.text.chars().count() <= 256,
                    "预期文字或控件名无效。"
                )
            }
        }
        ensure!(total <= 96, "操作脚本不能超过 96 次按键。");
        Ok(())
    }
    fn summary(&self) -> Value {
        let mut steps = Vec::new();
        for step in &self.steps {
            let mut record = if let Some(text) = &step.text {
                json!({"type":step.input,"length":text.len(),"digest":digest(text.as_bytes())})
            } else {
                json!({"tap":step.tap})
            };
            if let Some(expected) = &step.expect {
                record["expect"] =
                    json!({"id":expected.id,"sha256":digest(expected.text.as_bytes())})
            }
            steps.push(record);
        }
        json!({"package":self.package,"component":self.component,"install_sha256":self.install_sha256,"steps":steps})
    }
    pub fn play(&self, device: &mut impl Device, report: &mut Report) -> Result<()> {
        for (n, step) in self.steps.iter().enumerate() {
            let index = n + 1;
            let action = step
                .tap
                .as_ref()
                .or(step.input.as_ref())
                .context("缺少操作。")?;
            field(device, &self.package, action)?;
            if let Some(text) = &step.text {
                thread::sleep(Duration::from_millis(420));
                input(device, &self.package, text)?;
            }
            thread::sleep(Duration::from_millis(450));
            if let Some(expected) = &step.expect {
                let node = locate(device, &self.package, &expected.id, false)?;
                ensure!(node.text == expected.text, "第 {index} 步文字与预期不符。");
            }
            report.screen(device, &format!("step-{index:02}"), &self.package)?;
            println!("已核对第 {index} / {} 步  {action}", self.steps.len());
        }
        report.data["flow_sha256"] = json!(digest(&serde_json::to_vec(&self.summary())?));
        report.data["steps"] = json!(self.steps.len());
        report.check("flow");
        Ok(())
    }
}
pub fn verify_notes(
    device: &mut impl Device,
    report: &mut Report,
    text: Option<&str>,
    image: bool,
) -> Result<()> {
    if let Some(value) = text {
        let node = locate(device, NOTES, "body", false)?;
        ensure!(node.text == value, "无法从随手记读回指定文字。");
        report.check("note-text-readback")
    }
    if image {
        locate(device, NOTES, "attachment", false)?.center()?;
        report.check("note-picture-preview")
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_identity_and_final_assertion() {
        let mut flow: Flow = serde_json::from_str(include_str!(
            "../../../../fixtures/art-runtime/opencalc.json"
        ))
        .unwrap();
        flow.validate().unwrap();
        let step = flow.steps.last_mut().unwrap();
        step.expect = None;
        assert!(flow.validate().is_err());
        assert!(serde_json::from_str::<Flow>(r#"{"package":"a.b","package":"a.b","steps":[],"component":"a.b.Home","install_sha256":"x"}"#).is_err());
    }
}
