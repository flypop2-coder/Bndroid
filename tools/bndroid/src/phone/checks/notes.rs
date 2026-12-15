use super::{Check, Device, HOME, NOTES, device, ms, returned, tree, ui, wait_focus};
use anyhow::{Result, ensure};

pub(super) const HISTORY: &str = "org.bndroid.notes.VersionSearchActivity";
const SYSTEM: &str = "com.android.systemui";
const PERMISSIONS: &str = "com.google.android.permissioncontroller";
const DRAFT: &str = "Bndroid 16";
const MULTI: &str = "Bndroid 16 B1你好日本語한글";

// The keyboard is anchored to the bottom navigation inset. Keep these
// touch coordinates in sync with the native guest keyboard check.
fn key(x: u32, y: u32, wide: bool) -> (u32, u32) {
    if wide {
        (
            (800. + (f64::from(x) - 360.) * 1600. / 840.).round() as u32,
            (672. + (f64::from(y) - 1600.) * 0.6).round() as u32,
        )
    } else {
        (x, y - 48)
    }
}
fn prompt(nodes: &[ui::Node], owner: &str, title: &str) -> Result<(u32, u32)> {
    ensure!(device::permission_dialog(owner), "未识别的系统权限控制器。");
    let field = |id: &str| {
        let internal = format!("com.android.permissioncontroller:id/{id}");
        let vendor = format!("{owner}:id/{id}");
        ui::exactly(nodes, owner, id, |n| n.id == internal || n.id == vendor)
    };
    let dialog = field("permission_message")?;
    let accept = field("permission_allow_button")?;
    ensure!(
        dialog.text.contains(title) && accept.enabled,
        "未能确认权限请求来自内置随手记。"
    );
    accept.center()
}
// A shade swipe may expose an intermediate frame with only the
// quick settings header. Never choose a partial match or the first of
// duplicate receipts. The window tree is discarded after each sample.
fn system_receipt(nodes: &[ui::Node], expected: &str) -> Result<Option<(u32, u32)>> {
    let mut matching = nodes
        .iter()
        .filter(|n| n.pkg == SYSTEM && n.id == "android:id/text" && n.text == expected);
    let Some(row) = matching.next() else {
        return Ok(None);
    };
    ensure!(
        matching.next().is_none(),
        "系统通知栏出现多条相同的保存提醒。"
    );
    Ok(Some(row.center()?))
}

impl<D: Device> Check<'_, D> {
    fn multilingual(&mut self) -> Result<()> {
        ui::field(self.device, NOTES, "body")?;
        ms(900);
        self.report.screen(self.device, "keyboard", NOTES)?;
        let wide = self.report.data["screens"]["keyboard"]["width"] == 1600;
        for &(x, y, name) in KEYS {
            ui::check_focus(self.device, NOTES)?;
            ui::tap(self.device, key(x, y, wide))?;
            ms(180);
            if matches!(name, "candidates" | "kana" | "korean") {
                self.report.screen(self.device, name, NOTES)?;
            }
        }
        ms(550);
        self.report.screen(self.device, "multilingual", NOTES)?;
        self.draft(MULTI)?;
        println!("已核对英文、拼音、假名选词和韩文组合输入。");
        self.report.check("multilingual-edit");
        Ok(())
    }
    pub(super) fn notes(&mut self, keyboard: bool, wide: bool) -> Result<&'static str> {
        self.open_notes()?;
        ms(700);
        let body = ui::locate(self.device, NOTES, "body", true)?;
        if !body.focused {
            ui::press(self.device, &body)?
        }
        ui::input(self.device, NOTES, DRAFT)?;
        ms(550);
        self.draft(DRAFT)?;
        self.report.screen(self.device, "draft", NOTES)?;
        self.checks(&["launcher-tap", "typed"]);
        if wide {
            ensure!(
                self.report.data["screens"]["draft"]["width"] == 1600,
                "随手记未切换到横屏。"
            );
            self.report.check("landscape-editor")
        }
        let expected = if keyboard {
            self.multilingual()?;
            MULTI
        } else {
            DRAFT
        };
        returned(self.device, self.report)?;
        self.open_notes()?;
        self.draft(expected)?;
        self.report.screen(self.device, "resumed", NOTES)?;
        self.report.check("draft-restored");
        let bottom = if self.report.data["screens"]["resumed"]["width"] == 1600 {
            650
        } else {
            1320
        };
        ui::swipe(self.device, NOTES, [370, 2, 370, bottom, 480])?;
        ms(1250);
        ensure!(
            tree(self.device)?.iter().any(|n| n.pkg == SYSTEM),
            "未能确认下拉系统面板。"
        );
        self.report.screen(self.device, "shade", "")?;
        self.report.check("system-shade");
        self.device.shell(&["cmd", "statusbar", "collapse"])?;
        wait_focus(self.device, NOTES, 20)?;
        ui::go_home(self.device)?;
        Ok(expected)
    }
    fn receipt(&self, version: u32) -> String {
        self.words([
            format!("Version {version} saved"),
            format!("第 {version} 版已保存"),
            format!("バージョン {version} を保存しました"),
            format!("버전 {version} 저장됨"),
        ])
    }
    fn card(&self, version: u32) -> String {
        format!("{}, {}", self.notes_title(), self.receipt(version))
    }
    fn no_receipt(&mut self) -> Result<()> {
        let empty = self.words([
            "No Older Notifications",
            "没有更早的通知",
            "過去の通知はありません",
            "이전 알림 없음",
        ]);
        let nodes = tree(self.device)?;
        ui::exactly(&nodes, HOME, "notification center", |n| n.text == empty)?;
        ensure!(
            !nodes
                .iter()
                .any(|n| n.pkg == HOME && (1..=3).any(|i| n.desc == self.card(i))),
            "已清除的提醒仍在桌面。"
        );
        Ok(())
    }
    fn center_to_notes(&mut self) -> Result<()> {
        self.swipe([367, 947, 369, 371, 357])?;
        self.open_notes()
    }
    fn home_notifications(&mut self, expected: &str) -> Result<()> {
        println!("正在核对桌面通知中心的打开和清除操作。");
        ui::go_home(self.device)?;
        self.pull_notices()?;
        self.no_receipt()?;
        self.center_to_notes()?;
        self.draft(expected)?;
        self.report.check("home-notice-auto-cancel");
        for version in 2..=3 {
            ui::field(self.device, NOTES, "save")?;
            ms(880);
            ui::go_home(self.device)?;
            self.pull_notices()?;
            let card = self.card(version);
            if version == 2 {
                self.tap(&card)?;
                wait_focus(self.device, NOTES, 20)?;
                self.report.check("home-notice-open");
            } else {
                let (x, y) = self.control(&card)?.center()?;
                self.swipe([x + 80, y, 73, y, 320])?;
                self.no_receipt()?;
                self.home_screen("notification-empty")?;
                self.center_to_notes()?;
                // Query again after the sheet and its adapter have been
                // destroyed. A purely visual removal would now reappear.
                ui::go_home(self.device)?;
                self.pull_notices()?;
                self.no_receipt()?;
                self.center_to_notes()?;
                self.report.check("home-notice-dismiss");
            }
            self.draft(expected)?;
        }
        Ok(())
    }
    pub(super) fn save_and_find(&mut self, expected: &str) -> Result<()> {
        // The only permission requested here by the built-in editor is
        // POST_NOTIFICATIONS. This journey is never used on a user APK.
        println!("正在核对随手记的本地通知和历史记录。");
        ui::field(self.device, NOTES, "save")?;
        let activity = wait_focus(self.device, PERMISSIONS, 20)?;
        ensure!(
            activity.ends_with(".GrantPermissionsActivity"),
            "遇到未识别的 Android 权限界面。"
        );
        let accept = prompt(&tree(self.device)?, PERMISSIONS, self.notes_title())?;
        ui::activity(self.device, PERMISSIONS, &activity)?;
        ui::tap(self.device, accept)?;
        wait_focus(self.device, NOTES, 20)?;
        ui::field(self.device, NOTES, "find_versions")?;
        ms(900);
        let nodes = tree(self.device)?;
        ui::exactly(&nodes, NOTES, "EditText", |n| {
            n.class == "android.widget.EditText" && n.focused
        })?;
        ui::activity(self.device, NOTES, HISTORY)?;
        ui::input(self.device, NOTES, "bnd")?;
        ui::field(self.device, NOTES, "search_versions")?;
        ms(900);
        let nodes = tree(self.device)?;
        let version = ui::exactly(&nodes, NOTES, "TextView", |n| {
            n.class == "android.widget.TextView" && n.text == expected
        })?;
        ui::activity(self.device, NOTES, HISTORY)?;
        self.report.screen(self.device, "history", NOTES)?;
        ui::press(self.device, version)?;
        wait_focus(self.device, NOTES, 20)?;
        self.draft(expected)?;
        self.report.check("revision-search");
        ui::go_home(self.device)?;
        self.pull_notices()?;
        self.control(&self.card(1))?;
        self.home_screen("notification-center")?;
        self.report.check("home-notification-center");
        // The same active alert must be visible in both surfaces. Keep
        // the Home sheet open and pull the real OS edge directly, without
        // opening the destination Activity between the two observations.
        ui::swipe(self.device, HOME, [366, 3, 366, 1374, 420])?;
        ms(1200);
        let message = self.receipt(1);
        let mut point = None;
        for attempt in 0..3 {
            let nodes = tree(self.device)?;
            point = system_receipt(&nodes, &message)?;
            if point.is_some() {
                break;
            }
            if attempt == 2 {
                if nodes.iter().any(|n| n.pkg == SYSTEM) {
                    self.report
                        .screen(self.device, "notification-unmatched", "")?;
                }
                break;
            }
            ms(600);
        }
        let Some(point) = point else {
            anyhow::bail!("系统通知栏未显示与随手记版本一致的提醒。")
        };
        self.report.screen(self.device, "notification", "")?;
        ui::tap(self.device, point)?;
        wait_focus(self.device, NOTES, 20)?;
        self.draft(expected)?;
        self.checks(&["save-notification", "notification-open"]);
        self.home_notifications(expected)
    }
}
const KEYS: &[(u32, u32, &str)] = &[
    (353, 1538, ""),
    (61, 1430, ""),
    (430, 1430, ""),
    (55, 1538, ""),
    (115, 1214, ""),
    (657, 1430, ""),
    (45, 1214, "symbols"),
    (55, 1538, ""),
    (145, 1538, ""),
    (500, 1430, ""),
    (535, 1214, ""),
    (430, 1322, ""),
    (80, 1322, ""),
    (605, 1214, "candidates"),
    (96, 1086, ""),
    (450, 1110, ""),
    (500, 1430, ""),
    (535, 1214, ""),
    (430, 1322, ""),
    (605, 1214, ""),
    (500, 1430, ""),
    (360, 1322, ""),
    (605, 1214, "kana"),
    (580, 1086, ""),
    (630, 1110, "korean"),
    (360, 1322, ""),
    (570, 1322, ""),
    (150, 1322, ""),
    (255, 1214, ""),
    (570, 1430, ""),
    (290, 1322, ""),
    (669, 1538, "mixed"),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_receipt_ignores_unrelated_text_and_never_guesses() {
        let msg = "バージョン 1 を保存しました";
        let node = format!(
            r#"<node package="{SYSTEM}" resource-id="android:id/text" text="{msg}" bounds="[52,480][654,542]"/>"#
        );
        let screen = |s: &str| ui::parse(format!("<hierarchy>{s}</hierarchy>").as_bytes()).unwrap();
        assert_eq!(
            system_receipt(&screen(&node), msg).unwrap(),
            Some((353, 511))
        );
        for other in [
            node.replace(SYSTEM, NOTES),
            node.replace("1 を", "2 を"),
            node.replace(":id/text", ":id/title"),
        ] {
            assert_eq!(system_receipt(&screen(&other), msg).unwrap(), None);
        }
        assert!(system_receipt(&screen(&node.repeat(2)), msg).is_err());
        assert!(system_receipt(&screen(&node.replace("654", "7654")), msg).is_err());
    }

    #[test]
    fn grant_is_restricted_to_the_stock_editor_and_controller() {
        let xml = format!(
            r#"<hierarchy>
            <node package="{PERMISSIONS}" resource-id="com.android.permissioncontroller:id/permission_message" text="Allow Notes?"/>
            <node package="{PERMISSIONS}" resource-id="com.android.permissioncontroller:id/permission_allow_button" enabled="true" bounds="[0,0][50,100]"/></hierarchy>"#
        );
        let dialog = ui::parse(xml.as_bytes()).unwrap();
        assert_eq!(prompt(&dialog, PERMISSIONS, "Notes").unwrap(), (25, 50));
        assert!(prompt(&dialog, PERMISSIONS, "Other").is_err());
        assert!(prompt(&dialog, "another.package", "Notes").is_err());
        let no = ui::parse(xml.replace("true", "false").as_bytes()).unwrap();
        assert!(prompt(&no, PERMISSIONS, "Notes").is_err());
    }
    #[test]
    fn keyboard_coordinates_follow_navigation_insets() {
        assert_eq!(key(360, 1538, false), (360, 1490));
        assert_eq!(key(360, 1538, true), (800, 635));
        for &(x, y, _) in KEYS {
            let (a, b) = key(x, y, true);
            assert!(a < 1600 && b < 672);
        }
    }
}
