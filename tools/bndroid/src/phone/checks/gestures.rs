use super::{Check, Device, HOME, NOTES, device, ms, tree, ui, wait_focus};
use anyhow::{Context, Result, ensure};

impl<D: Device> Check<'_, D> {
    fn back(&mut self, owner: &str) -> Result<()> {
        ui::swipe(self.device, owner, [1, 766, 446, 785, 350])?;
        ms(850);
        Ok(())
    }
    fn query(&mut self, value: &str) -> Result<()> {
        ui::input(self.device, HOME, value)?;
        ms(600);
        let nodes = tree(self.device)?;
        ui::named(&nodes, HOME, self.notes_title())?;
        ui::exactly(&nodes, HOME, "search", |n| n.text == value && n.focused)?;
        Ok(())
    }
    fn search_app(&mut self, expected: &str) -> Result<()> {
        println!("正在核对桌面搜索与侧滑返回。");
        self.tap(self.words(["App Library", "应用库", "アプリ一覧", "앱 보관함"]))?;
        self.home_screen("library")?;
        self.row(self.search())?;
        self.query("bndroid")?;
        self.home_screen("search")?;
        self.open_notes()?;
        self.draft(expected)?;
        self.report.check("library-search");
        // If the IME consumed Back, repeat at the actual display edge.
        self.back(NOTES)?;
        if device::current(self.device)?.is_some_and(|f| f.0 == NOTES) {
            self.back(NOTES)?
        }
        wait_focus(self.device, HOME, 20)?;
        self.report.check("edge-back");
        self.swipe([375, 577, 351, 1080, 350])?;
        wait_focus(self.device, HOME, 20)?;
        self.query("suishouji")?;
        self.home_screen("quick-search")?;
        self.tap(self.words(["Clear search", "清除搜索", "検索をクリア", "검색어 지우기"]))?;
        ensure!(
            tree(self.device)?
                .iter()
                .any(|n| n.pkg == HOME && n.text == self.search()),
            "搜索框未清空。"
        );
        ui::input(self.device, HOME, "worldclock")?;
        ms(500);
        let world = self.words(["World Clock", "世界时钟", "世界時計", "세계 시계"]);
        self.home_screen("search-action")?;
        self.tap(world)?;
        self.selected(world)?;
        self.home_screen("world-from-search")?;
        ui::go_home(self.device)?;
        ms(700);
        self.report.check("search-local-tools");
        self.report.check("swipe-search-clear");
        Ok(())
    }
    fn wallpaper(&mut self) -> Result<()> {
        println!("正在核对语言切换和壁纸。");
        self.tap(self.language())?;
        self.home_screen("languages")?;
        let (other, name) = if self.locale == "ko-KR" {
            ("日本語", "言語")
        } else {
            ("한국어", "언어")
        };
        self.row(other)?;
        self.tap(name)?;
        self.row(self.words(["English", "简体中文", "日本語", "한국어"]))?;
        let wall = self.words(["Wallpaper", "壁纸", "壁紙", "배경화면"]);
        let coast = self.words(["Cove", "海湾", "入り江", "해변"]);
        self.tap(wall)?;
        self.home_screen("wallpapers")?;
        self.tap(coast)?;
        ms(1200);
        self.home_screen("coast")?;
        self.tap(wall)?;
        self.selected(coast)?;
        self.back(HOME)?;
        self.open_notes()?;
        self.checks(&["home-language", "wallpaper"]);
        Ok(())
    }
    fn overview(&mut self, expected: &str) -> Result<()> {
        println!("正在核对底部上滑和最近任务。");
        // A pause and low terminal velocity distinguish overview from home.
        // This static motion sequence runs in one shell to avoid USB latency.
        ui::check_focus(self.device, NOTES)?;
        self.device.text(
            &[
                "shell",
                concat!(
                    "input motionevent DOWN 360 1592 && input motionevent MOVE 360 1480 && ",
                    "input motionevent MOVE 360 1280 && input motionevent MOVE 360 1090 && ",
                    "input motionevent MOVE 360 950 && input motionevent MOVE 360 889 && ",
                    "input motionevent MOVE 360 882 && input motionevent MOVE 360 881 && ",
                    "sleep 0.75 && input motionevent MOVE 360 880 && input motionevent UP 360 880"
                ),
            ],
            12,
        )?;
        ms(1350);
        let (pkg, entry) = device::current(self.device)?.context("无法确认最近任务窗口。")?;
        ensure!(
            matches!(
                pkg.as_str(),
                "com.google.android.apps.nexuslauncher"
                    | "com.android.launcher3"
                    | "com.android.systemui"
            ) && entry.contains("Recents"),
            "未能确认底部上滑已进入 Android 最近任务。"
        );
        let nodes = tree(self.device)?;
        let card = ui::exactly(&nodes, &pkg, self.notes_title(), |n| {
            n.desc == self.notes_title()
                && matches!(n.id.rsplit('/').next(), Some("snapshot" | "task_thumbnail"))
        })?;
        self.report.screen(self.device, "overview", &pkg)?;
        ui::press(self.device, card)?;
        wait_focus(self.device, NOTES, 20)?;
        self.draft(expected)?;
        self.report
            .screen(self.device, "overview-restored", NOTES)?;
        self.checks(&["gesture-overview", "resumed-from-overview"]);
        Ok(())
    }
    pub(super) fn gestures(&mut self, expected: &str) -> Result<()> {
        self.search_app(expected)?;
        self.wallpaper()?;
        self.overview(expected)?;
        self.save_and_find(expected)?;
        ui::swipe(self.device, NOTES, [360, 1594, 363, 482, 170])?;
        wait_focus(self.device, HOME, 20)?;
        self.home_screen("gesture-home")?;
        self.report.check("gesture-home");
        ui::activity(self.device, HOME, "org.bndroid.preview.HomeActivity")?;
        self.device.text(&["shell", "input motionevent DOWN 360 1480 && input motionevent MOVE 358 1300 && input motionevent MOVE 360 915 && sleep 0.45 && input motionevent UP 360 915"], 10)?;
        ms(620);
        let title = self.words([
            "Recently Opened",
            "最近打开",
            "最近開いたアプリ",
            "최근에 연 앱",
        ]);
        ui::exactly(&tree(self.device)?, HOME, title, |n| n.text == title)?;
        self.home_screen("recent-apps")?;
        self.back(HOME)?;
        self.report.check("recent-apps");
        Ok(())
    }
}
