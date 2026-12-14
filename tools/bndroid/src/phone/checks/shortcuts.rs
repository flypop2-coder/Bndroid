use super::super::flow::Flow;
use super::{
    Check, Device, HOME, NOTES, Package, device, ms, notes::HISTORY, tree, ui, wait_focus,
};
use anyhow::{Context, Result, ensure};

fn chooser(pkg: &str) -> bool {
    matches!(
        pkg,
        "com.google.android.documentsui" | "com.android.documentsui"
    )
}

impl<D: Device> Check<'_, D> {
    fn long_press(&mut self, label: &str, pkg: &str) -> Result<Vec<ui::Node>> {
        let icon = self.control(label)?;
        ensure!(icon.long_clickable, "应用快捷菜单不可用。");
        let (x, y) = icon.center()?;
        ui::activity(self.device, HOME, "org.bndroid.preview.HomeActivity")?;
        self.swipe([x, y, x, y, 780])?;
        ms(200);
        let nodes = tree(self.device)?;
        ensure!(
            nodes.iter().any(|n| n.pkg == HOME && n.text == pkg),
            "长按菜单中的包名不匹配。"
        );
        Ok(nodes)
    }
    fn back_editor(&mut self, draft: &str) -> Result<()> {
        const EDITOR: &str = "org.bndroid.notes.NoteActivity";
        for _ in 0..3 {
            let (pkg, entry) = device::current(self.device)?.context("未能确认操作窗口。")?;
            if pkg == NOTES && entry == EDITOR {
                break;
            }
            ensure!(
                pkg == NOTES || chooser(&pkg),
                "操作窗口已变化，不能返回随手记。"
            );
            self.device.shell(&["input", "keyevent", "KEYCODE_BACK"])?;
            ms(800);
        }
        ui::activity(self.device, NOTES, EDITOR)?;
        self.draft(draft)?;
        ui::go_home(self.device)
    }
    fn actions(&mut self, expected: &str) -> Result<()> {
        println!("正在核对应用快捷操作和未保存的草稿。");
        let [history, files] = self.words([
            ["History", "Import files"],
            ["查找版本", "导入文件"],
            ["履歴検索", "ファイルを読み込む"],
            ["기록 검색", "파일 가져오기"],
        ]);
        self.open_notes()?;
        self.draft(expected)?;
        ui::check_focus(self.device, NOTES)?;
        self.device
            .shell(&["input", "keyevent", "KEYCODE_MOVE_END"])?;
        ui::input(self.device, NOTES, "9")?;
        let draft = format!("{expected}9");
        self.draft(&draft)?;
        ui::go_home(self.device)?;
        for title in [history, files] {
            let menu = self.long_press(self.notes_title(), NOTES)?;
            ui::named(&menu, HOME, history)?;
            ui::named(&menu, HOME, files)?;
            if title == history {
                self.home_screen("shortcuts")?;
            }
            self.tap(title)?;
            if title == history {
                wait_focus(self.device, NOTES, 20)?;
                ms(800);
                ui::locate(self.device, NOTES, "search_query", false)?;
                ui::activity(self.device, NOTES, HISTORY)?;
                self.report.screen(self.device, "shortcut-history", NOTES)?;
            } else {
                ms(1000);
                let (pkg, _) = device::current(self.device)?.context("未能读取系统文件选择器。")?;
                ensure!(chooser(&pkg), "快捷操作未启动系统文件选择器。");
                self.report.screen(self.device, "shortcut-files", &pkg)?;
            }
            self.back_editor(&draft)?;
        }
        self.checks(&[
            "shortcut-history",
            "shortcut-files",
            "shortcut-draft-restored",
        ]);
        Ok(())
    }
    fn pages(&mut self, title: &str) -> Result<()> {
        for (forward, name) in [(true, "second-page"), (false, "first-page"), (true, "")] {
            let (start, end) = if forward { (604, 105) } else { (105, 604) };
            self.swipe([start, 877, end, 877, 380])?;
            let visible = tree(self.device)?
                .iter()
                .any(|n| n.pkg == HOME && n.desc == title);
            ensure!(visible == forward, "桌面分页未显示预期的快捷方式。");
            if !name.is_empty() {
                self.home_screen(name)?
            }
        }
        self.report.check("home-pages");
        Ok(())
    }
    pub(super) fn shortcuts(&mut self, expected: &str, bill: &Package, pages: bool) -> Result<()> {
        let package = &bill.identity.package;
        let flow = Flow::bill(&bill.install_sha256, self.locale);
        flow.identity(bill, None)?;
        self.actions(expected)?;
        println!("正在核对桌面长按、移除、上滑搜索和重新添加。");
        let [title, remove, add] = self.words([
            ["Split", "Remove from Home", "Add to Home"],
            ["一起算", "从桌面移除", "添加到桌面"],
            ["割り勘", "ホームから削除", "ホームに追加"],
            ["정산", "홈에서 삭제", "홈에 추가"],
        ]);
        wait_focus(self.device, HOME, 20)?;
        if pages {
            self.pages(title)?;
        }
        self.long_press(title, package)?;
        self.home_screen("actions")?;
        self.tap(remove)?;
        ensure!(
            !tree(self.device)?
                .iter()
                .any(|n| n.pkg == HOME && n.desc == title),
            "移除的应用仍在桌面上。"
        );
        self.swipe([365, 886, 360, 520, 310])?;
        self.row(self.search())?;
        ui::input(self.device, HOME, package)?;
        ms(650);
        self.long_press(title, package)?;
        self.home_screen("add-app")?;
        self.tap(add)?;
        let nodes = tree(self.device)?;
        let icon = ui::named(&nodes, HOME, title)?;
        let (x, y) = icon.center()?;
        let mut left = None;
        for n in &nodes {
            if n.pkg == HOME && n.class == "android.widget.Button" && !n.desc.is_empty() {
                let (nx, ny) = n.center()?;
                if ny == y {
                    left = Some(nx.min(left.unwrap_or(nx)))
                }
            }
        }
        ensure!(left == Some(x), "重新添加的应用未在首位。");
        self.home_screen("pinned")?;
        self.checks(&[
            "long-press",
            "remove-shortcut",
            "swipe-library",
            "pin-first",
        ]);
        ui::press(self.device, icon)?;
        wait_focus(self.device, package, 20)?;
        ms(700);
        self.report.screen(self.device, "split-app", package)?;
        flow.play(self.device, self.report)?;
        self.report.check("split-bill-restored");
        ui::go_home(self.device)?;
        self.home_screen("phone-home")
    }
}
