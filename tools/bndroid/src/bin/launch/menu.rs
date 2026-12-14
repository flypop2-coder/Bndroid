//! Interactive menu lives entirely in the host. File drops are parsed as
//! data, never interpolated into a shell or executed.
use super::options::Options;
use anyhow::{Context, Result, ensure};
use std::{
    io::{self, Write},
    path::Path,
};

const MODES: [&str; 35] = [
    "paint",
    "notes",
    "counter",
    "apk",
    "suite",
    "check",
    "inspect",
    "clock",
    "history",
    "opencalc",
    "bill",
    "address",
    "contacts",
    "directory",
    "notes",
    "apk",
    "relay",
    "contact-card",
    "notes",
    "apk",
    "desktop",
    "gestures",
    "language",
    "notes",
    "pair",
    "picker",
    "notifications",
    "textpad",
    "album",
    "android",
    "phone",
    "reader",
    "camera",
    "video",
    "postcards",
];
const LANGUAGES: [&str; 4] = ["en-US", "zh-CN", "ja-JP", "ko-KR"];
const PHONE: [&str; 4] = [
    "Drop APKs to launch the first, or press Enter for Home",
    "可拖入多个 APK，打开第一个。直接回车进入桌面",
    "複数の APK を追加して先頭を開く、または Enter でホームへ",
    "APK를 여러 개 놓으면 첫 번째 앱이 열립니다. Enter로 홈 열기",
];
const DESTINATION: [&str; 4] = [
    "Drop an existing export folder or press Enter to cancel",
    "拖入已有导出目录，直接回车取消",
    "保存先フォルダをドロップ、空欄で中止",
    "저장할 폴더를 드래그하거나 Enter로 취소",
];
const DOCUMENT: [&str; 4] = [
    "File, Enter for sample or cancel",
    "拖入文件，直接回车使用示例或取消",
    "ファイル、空欄で例を開くか中止",
    "파일, 빈칸으로 예시 열기 또는 취소",
];
fn paths(line: &str) -> Result<Vec<String>> {
    let raw = line.trim();
    if raw.is_empty() {
        return Ok(vec![]);
    }
    if Path::new(raw).exists() {
        return Ok(vec![raw.to_owned()]);
    }
    let parts = shlex::split(raw).context("拖入的路径引号不匹配。")?;
    ensure!(
        !parts.is_empty() && parts.iter().all(|s| !s.is_empty()),
        "请拖入有效的文件或目录。"
    );
    Ok(parts)
}
fn single(line: &str) -> Result<Option<String>> {
    let mut selection = paths(line)?;
    ensure!(selection.len() <= 1, "请一次只拖入一个文件或目录。");
    Ok(selection.pop())
}
fn read(label: &str) -> Result<String> {
    print!("{label} › ");
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        return Ok(String::new());
    }
    Ok(line.trim().to_string())
}

#[derive(Default)]
pub(super) struct Menu {
    locale: Option<usize>,
}

impl Menu {
    fn language(&self) -> usize {
        self.locale.unwrap_or(1)
    }
    fn labels(&self) -> impl Iterator<Item = &'static str> {
        let index = self.language();
        include_str!("labels.tsv")
            .lines()
            .map(move |row| row.split('\t').nth(index).expect("menu language"))
    }
    fn display(&self) {
        println!(
            "\nBndroid  ·  Android 16  ·  {}\n",
            LANGUAGES[self.language()]
        );
        for (i, title) in self.labels().enumerate() {
            let prefix = if i == 9
                && self.language() == 1
                && !super::root()
                    .join(".bndroid/demos/OpenCalc.v3.2.1.apk")
                    .is_file()
            {
                "（需要本地 APK）"
            } else {
                ""
            };
            println!(" {:2}  {title}{prefix}", i + 1);
        }
        println!("  ?  使用说明 (中文)     0  Exit / 退出 / 終了 / 종료\n");
    }
    fn choose(
        &mut self,
        index: usize,
        mut input: impl FnMut(&str) -> Result<String>,
    ) -> Result<Option<Options>> {
        let name = MODES[index - 1];
        let language = self.language();
        let mut opts = Options {
            locale: self.locale.map(|i| LANGUAGES[i].into()),
            ..Default::default()
        };
        match index {
            23 => {
                println!("  1  English    2  简体中文    3  日本語    4  한국어");
                if let Ok(value @ 1..=4) = input("")?.parse::<usize>() {
                    self.locale = Some(value - 1);
                }
                return Ok(None);
            }
            30 => {
                opts.android = true;
                opts.locale = Some(LANGUAGES[language].into());
                let mut selection = paths(&input(PHONE[language])?)?.into_iter();
                opts.apk = selection.next();
                if selection.len() > 0 {
                    opts.install = Some(selection.collect())
                }
            }
            5 | 6 | 9 => {
                opts.locale = None;
                opts.suite = index == 5;
                opts.check = index == 6;
                opts.history = index == 9;
            }
            4 | 7 | 16 | 20 => {
                let Some(path) = single(&input("APK / APKS / XAPK / APKM")?)? else {
                    return Ok(None);
                };
                if index == 7 {
                    opts.inspect = Some(path)
                } else {
                    opts.apk = Some(path)
                }
            }
            24 => {
                let Some(dir) = single(&input(DESTINATION[language])?)? else {
                    return Ok(None);
                };
                opts.share_out = Some(dir);
                opts.demo = Some(name.into());
            }
            31 | 33..=35 => {
                opts.locale = Some(LANGUAGES[language].into());
                opts.bndroid_keyboard = matches!(index, 33 | 34);
                opts.demo = Some(name.into());
            }
            _ => opts.demo = Some(name.into()),
        }
        if matches!(index, 15 | 16) {
            opts.profile = Some("default".into())
        }
        if matches!(index, 19 | 20) {
            opts.open_file = single(&input(DOCUMENT[language])?)?;
            if opts.open_file.is_none() {
                if index == 20 {
                    return Ok(None);
                }
                opts.open_file = Some(
                    super::root()
                        .join("fixtures/art-runtime/notes/example.txt")
                        .to_string_lossy()
                        .into_owned(),
                )
            }
        }
        Ok(Some(opts))
    }
    pub fn run(mut self) -> Result<()> {
        loop {
            self.display();
            match read("")?.as_str() {
                "0" | "q" | "Q" | "" => return Ok(()),
                "?" | "？" => super::guide(),
                value => {
                    let Ok(index @ 1..=35) = value.parse::<usize>() else {
                        eprintln!("0 – 35");
                        continue;
                    };
                    let outcome = self.choose(index, read).and_then(|selected| {
                        if let Some(opts) = selected {
                            super::execute(opts.plan(true)?, true)?;
                        }
                        Ok(())
                    });
                    if let Err(error) = outcome {
                        eprintln!("\n{error:#}")
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_persists_for_all_choices() {
        let mut menu = Menu::default();
        for (language, locale) in LANGUAGES.into_iter().enumerate() {
            assert!(
                menu.choose(23, |_| Ok((language + 1).to_string()))
                    .unwrap()
                    .is_none()
            );
            let rows: Vec<_> = menu.labels().collect();
            assert_eq!(rows.len(), 35);
            assert!(rows.iter().all(|s| !s.is_empty()));
            assert!(
                rows[20].contains(["Phone desktop", "手机桌面", "ホーム画面", "홈 화면"][language])
            );
            for index in (1..=35).filter(|&v| v != 23) {
                let selected = menu
                    .choose(index, |_| Ok("'/tmp/双 语.apk'".into()))
                    .unwrap()
                    .unwrap();
                let plan = selected
                    .plan(true)
                    .unwrap_or_else(|e| panic!("{index}: {e}"));
                if matches!(index, 5 | 6 | 9) {
                    assert!(!plan.args.contains_key("locale"))
                } else {
                    assert_eq!(plan.args["locale"], locale)
                }
                if index == 31 {
                    assert_eq!(plan.args["phone"], true)
                }
            }
        }
    }
    #[test]
    fn archives_and_exports_are_explicit() {
        let mut menu = Menu::default();
        assert!(
            menu.choose(2, |_| unreachable!())
                .unwrap()
                .unwrap()
                .profile
                .is_none()
        );
        for index in [15, 16] {
            let opts = menu
                .choose(index, |_| Ok("/tmp/one.apk".into()))
                .unwrap()
                .unwrap();
            assert_eq!(opts.profile.as_deref(), Some("default"));
            assert_eq!(
                opts.plan(true).unwrap().args["name"],
                if index == 15 { "notes" } else { "apk" }
            );
        }
        menu.choose(23, |_| Ok("4".into())).unwrap();
        assert!(menu.choose(24, |_| Ok(String::new())).unwrap().is_none());
        let plan = menu
            .choose(24, |_| Ok("'/tmp/내 파일'".into()))
            .unwrap()
            .unwrap()
            .plan(true)
            .unwrap();
        assert_eq!(plan.args["locale"], "ko-KR");
        assert_eq!(plan.args["share_out"], "/tmp/내 파일");
    }

    #[test]
    fn finder_data_is_never_executed() {
        assert_eq!(
            paths(r#"a\ b.apk '/more apps/c.apks' 日本.apk"#).unwrap(),
            ["a b.apk", "/more apps/c.apks", "日本.apk"]
        );
        assert_eq!(
            single(r#"'$(pwd);&.apk'"#).unwrap().unwrap(),
            "$(pwd);&.apk"
        );
        assert!(single("a b").is_err());
        assert!(paths("a'").is_err());
        assert!(paths("    ").unwrap().is_empty());
        let temp = tempfile::tempdir().unwrap();
        let f = temp.path().join("quote' and space.apk");
        std::fs::write(&f, b"apk").unwrap();
        assert_eq!(
            single(f.to_str().unwrap()).unwrap().unwrap(),
            f.to_str().unwrap()
        );
    }
}
