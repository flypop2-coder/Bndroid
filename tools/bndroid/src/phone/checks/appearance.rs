use super::{Check, Device, HOME, ms, tree, ui};
use anyhow::{Result, ensure};

impl<D: Device> Check<'_, D> {
    pub(super) fn appearance(&mut self) -> Result<()> {
        let [brightness, edit, clear, light, close, dark, center] = self.words([
            [
                "Home brightness",
                "Customize",
                "Clear",
                "Light",
                "Close",
                "Dark icons",
                "Control Center",
            ],
            [
                "桌面亮度",
                "自定",
                "透明",
                "浅色",
                "关闭",
                "深色图标",
                "控制中心",
            ],
            [
                "ホームの明るさ",
                "カスタマイズ",
                "クリア",
                "ライト",
                "閉じる",
                "ダークアイコン",
                "コントロールセンター",
            ],
            [
                "홈 밝기",
                "사용자화",
                "투명",
                "라이트",
                "닫기",
                "다크 아이콘",
                "제어 센터",
            ],
        ]);
        println!("正在核对右上角下拉、亮度、图标模式和自定面板。");
        let (x, y) = self.control(center)?.center()?;
        self.swipe([x, y, x.saturating_sub(24), 928, 391])?;
        let (x, y) = self.control(brightness)?.center()?;
        self.home_screen("control-center")?;
        self.swipe([x, y + 14, x, y + 38, 391])?;
        self.home_screen("dimmed")?;
        self.swipe([x, y, x, y.saturating_sub(196), 391])?;
        let records = &self.report.data["screens"];
        ensure!(
            records["dimmed"]["sha256"] != records["control-center"]["sha256"],
            "改变桌面亮度后未观察到显示变化。"
        );
        self.tap(dark)?;
        self.selected(dark)?;
        self.swipe([367, 1415, 345, 601, 391])?;
        self.control(center)?;
        self.home_screen("dark-icons")?;
        for mode in [clear, light] {
            self.tap(center)?;
            self.tap(edit)?;
            self.tap(mode)?;
            self.selected(mode)?;
            if mode == clear {
                self.home_screen("customize")?;
            }
            self.tap(close)?;
            self.control(center)?;
            if mode == clear {
                self.home_screen("clear-icons")?;
            }
        }
        self.checks(&["home-control-pull", "home-dimming", "icon-appearance"]);
        let [timer, begin, pause, resume, cancel, world, convert] = self.words([
            [
                "Timer",
                "Start",
                "Pause",
                "Resume",
                "Cancel",
                "World Clock",
                "Convert",
            ],
            ["计时器", "开始", "暂停", "继续", "取消", "世界时钟", "换算"],
            [
                "タイマー",
                "開始",
                "一時停止",
                "再開",
                "キャンセル",
                "世界時計",
                "単位換算",
            ],
            [
                "타이머",
                "시작",
                "일시 정지",
                "계속",
                "취소",
                "세계 시계",
                "단위 변환",
            ],
        ]);
        println!("正在核对桌面倒计时、世界时钟与换算结果。");
        self.tap(center)?;
        self.tap(timer)?;
        self.control(begin)?;
        self.home_screen("timer")?;
        self.tap(begin)?;
        self.tap(close)?;
        self.pull_notices()?;
        self.home_screen("notification-timer")?;
        let clock = ui::exactly(&tree(self.device)?, HOME, "countdown", |n| {
            n.text.starts_with(timer) && n.text.contains(':')
        })?
        .clone();
        ui::press(self.device, &clock)?;
        ms(550);
        self.report.check("home-live-timer");
        self.tap(pause)?;
        self.control(resume)?;
        self.home_screen("timer-paused")?;
        self.tap(cancel)?;
        self.control(begin)?;
        self.tap(world)?;
        self.selected(world)?;
        self.home_screen("world")?;
        self.tap(convert)?;
        self.tap("7")?;
        ensure!(
            tree(self.device)?
                .iter()
                .any(|n| n.pkg == HOME && n.desc.ends_with("  4.349598346 mi")),
            "7 公里未按预期换算为英里。"
        );
        self.home_screen("convert")?;
        self.tap(close)?;
        self.control(center)?;
        self.checks(&["home-countdown", "home-world", "home-convert"]);
        Ok(())
    }
}
