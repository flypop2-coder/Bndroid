//! UI journeys for disposable Android SDK devices only. Ordinary external
//! APKs stop at permission prompts. Pinned negative tests can decline
//! a known request and must never accept one.
mod appearance;
pub mod camera;
mod gestures;
pub mod hardware;
pub mod maps;
mod notes;
pub mod permission;
mod shortcuts;

use super::{
    device::{self, Device, HOME, NOTES, wait_focus},
    report::Report,
    ui::{self, ms, tree},
};
use crate::packages::Package;
use anyhow::{Result, ensure};

pub fn returned(d: &mut impl Device, r: &mut Report) -> Result<()> {
    ui::go_home(d)?;
    ms(800);
    r.screen(d, "returned", HOME)?;
    r.check("returned-home");
    Ok(())
}

struct Check<'a, D> {
    device: &'a mut D,
    report: &'a mut Report,
    locale: &'a str,
}
impl<D: Device> Check<'_, D> {
    fn words<T>(&self, values: [T; 4]) -> T {
        let [en, zh, ja, ko] = values;
        match self.locale {
            "zh-CN" => zh,
            "ja-JP" => ja,
            "ko-KR" => ko,
            _ => en,
        }
    }
    fn notes_title(&self) -> &'static str {
        self.words(["Notes", "随手记", "メモ", "메모"])
    }
    fn search(&self) -> &'static str {
        self.words(["Search apps", "搜索应用", "アプリを検索", "앱 검색"])
    }
    fn language(&self) -> &'static str {
        self.words(["Language", "语言", "言語", "언어"])
    }
    fn control(&mut self, title: &str) -> Result<ui::Node> {
        Ok(ui::named(&tree(self.device)?, HOME, title)?.clone())
    }
    fn selected(&mut self, title: &str) -> Result<()> {
        ensure!(self.control(title)?.selected, "未能确认选中状态  {title}。");
        Ok(())
    }
    fn tap(&mut self, title: &str) -> Result<()> {
        let node = self.control(title)?;
        ui::press(self.device, &node)?;
        ms(550);
        Ok(())
    }
    fn row(&mut self, title: &str) -> Result<()> {
        let nodes = tree(self.device)?;
        let node = ui::exactly(&nodes, HOME, title, |n| n.text == title)?;
        ui::press(self.device, node)?;
        ms(500);
        Ok(())
    }
    fn swipe(&mut self, xy: [u32; 5]) -> Result<()> {
        ui::swipe(self.device, HOME, xy)?;
        ms(650);
        Ok(())
    }
    fn home_screen(&mut self, name: &str) -> Result<()> {
        self.report.screen(self.device, name, HOME)
    }
    fn pull_notices(&mut self) -> Result<()> {
        let label = self.words([
            "Notification Center",
            "通知中心",
            "通知センター",
            "알림 센터",
        ]);
        let (x, y) = self.control(label)?.center()?;
        self.swipe([x, y, x + 10, 1150, 421])?;
        ui::exactly(&tree(self.device)?, HOME, label, |n| n.text == label)?;
        Ok(())
    }
    fn open_notes(&mut self) -> Result<()> {
        self.tap(self.notes_title())?;
        wait_focus(self.device, NOTES, 20)?;
        Ok(())
    }
    fn draft(&mut self, expected: &str) -> Result<()> {
        ensure!(
            ui::locate(self.device, NOTES, "body", false)?.text == expected,
            "随手记草稿与预期不符。"
        );
        Ok(())
    }
    fn checks(&mut self, names: &[&str]) {
        for name in names {
            self.report.check(name)
        }
    }
}
pub fn launcher(
    d: &mut impl Device,
    r: &mut Report,
    locale: &str,
    keyboard: bool,
    wide: bool,
    tour: bool,
    bill: Option<(&Package, bool)>,
) -> Result<()> {
    let mut check = Check {
        device: d,
        report: r,
        locale,
    };
    let draft = check.notes(keyboard, wide)?;
    if tour {
        check.appearance()?;
        check.gestures(draft)?;
        if let Some((bill, pages)) = bill {
            check.shortcuts(draft, bill, pages)?;
        }
    }
    Ok(())
}
