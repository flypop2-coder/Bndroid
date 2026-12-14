//! Prepare one immutable input request. No filename, content, URI or
//! search term enters the receipt. Only opaque slots reach the adb command.
use super::{
    device::{self, Device, NOTES},
    files::{self, MIB},
};
use crate::{
    digest,
    packages::{self, Snapshot},
};
use anyhow::{Context, Result, bail, ensure};
use regex_lite::Regex;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

pub const PROVIDER: &str = "content://org.bndroid.transfer.outbox";
pub const MAX_FILE: u64 = 1024 * MIB;
const MAX_TOTAL: u64 = 2 * MAX_FILE;
const MAX_REQUESTS: u16 = 64;
pub enum Input {
    File(PathBuf),
    Share(Vec<PathBuf>),
    Text(String),
    View(String),
    Search(String),
}
pub struct Budget {
    count: u16,
    remaining: u64,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            count: MAX_REQUESTS,
            remaining: MAX_TOTAL,
        }
    }
}

struct Part {
    slot: String,
    config: Vec<u8>,
    file: Option<Snapshot>,
}
pub struct Request {
    parts: Vec<Part>,
    size: u64,
    units: u16,
    pub facts: Value,
    pub text: Option<String>,
    pub picture: bool,
}
fn slot() -> Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("无法创建传递标识。"))?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}
fn link(value: &str) -> Result<()> {
    let (scheme, body) = value.split_once(':').context("请使用完整的应用链接。")?;
    ensure!(
        !body.is_empty()
            && scheme.starts_with(|c: char| c.is_ascii_lowercase())
            && scheme
                .bytes()
                .all(|v| v.is_ascii_lowercase() || v.is_ascii_digit() || b"+-.".contains(&v))
            && !matches!(
                scheme,
                "file" | "content" | "intent" | "javascript" | "data" | "android.resource"
            )
            && !body
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || c == '\\'),
        "不支持此链接格式。请用 --open-file 指定文件。"
    );
    for (i, _) in value.match_indices('%') {
        ensure!(
            value
                .as_bytes()
                .get(i + 1..i + 3)
                .is_some_and(|b| b.iter().all(u8::is_ascii_hexdigit)),
            "链接中存在无效的转义字符。"
        )
    }
    if let Some(rest) = body.strip_prefix("//") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        ensure!(
            !authority.is_empty() && !authority.contains('@'),
            "不支持此链接地址。"
        );
        let suffix = if let Some(ip) = authority.strip_prefix('[') {
            let (ip, tail) = ip.split_once(']').context("无效的 IPv6 地址。")?;
            ip.parse::<std::net::Ipv6Addr>()
                .context("无效的 IPv6 地址。")?;
            tail
        } else {
            let host = authority.split(':').next().unwrap();
            ensure!(
                !host.is_empty() && !host.contains(['[', ']']),
                "无效的应用链接主机。"
            );
            &authority[host.len()..]
        };
        if !suffix.is_empty() {
            ensure!(
                suffix
                    .strip_prefix(':')
                    .and_then(|p| p.parse::<u16>().ok())
                    .is_some_and(|p| p > 0),
                "无效的应用链接端口。"
            )
        }
    } else {
        ensure!(
            !matches!(scheme, "http" | "https"),
            "请使用完整的应用链接。"
        );
    }
    Ok(())
}
fn note(value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty() && !value.contains('\0') && value.encode_utf16().count() <= 2000,
        "随手记只支持非空 UTF-8 纯文本，最多 2000 个 UTF-16 单元。"
    );
    Ok(())
}
fn common_mime(types: &[String]) -> String {
    let first = &types[0];
    if types.iter().all(|t| t == first) {
        return first.to_owned();
    }
    let mut prefix = first.split('/').next().unwrap().to_string();
    prefix.push('/');
    if types.iter().all(|t| t.starts_with(&prefix)) {
        format!("{prefix}*")
    } else {
        "*/*".to_owned()
    }
}
fn part(config: Value, file: Option<Snapshot>) -> Result<Part> {
    let data = serde_json::to_vec(&config)?;
    ensure!(data.len() <= 65536, "文件信息过长。");
    Ok(Part {
        slot: slot()?,
        config: data,
        file,
    })
}
impl Budget {
    pub fn prepare(
        &self,
        target: &str,
        activity: Option<&str>,
        input: Input,
        mime: Option<&str>,
        root: &Path,
    ) -> Result<Request> {
        ensure!(packages::valid_package(target), "缺少目标应用。");
        let mut base = json!({"package":target});
        if let Some(activity) = activity {
            base["activity"] = json!(device::component(activity, target)?)
        }
        if let Some(m) = mime {
            ensure!(files::valid_mime(m), "请指定具体的小写 MIME 类型。")
        }
        match input {
            Input::File(path) => self.attach(base, &[path], false, mime, root),
            Input::Share(paths) => self.attach(base, &paths, true, mime, root),
            input => {
                ensure!(
                    self.count > 0,
                    "本次会话最多允许 {MAX_REQUESTS} 个请求或文件。"
                );
                let (kind, value) = match input {
                    Input::Text(text) => ("send", text),
                    Input::Search(text) => ("search", text),
                    Input::View(url) => {
                        link(&url)?;
                        ("view", url)
                    }
                    _ => unreachable!(),
                };
                ensure!(
                    mime.is_none() || kind == "view",
                    "--mime-type 需要 --view 或 --open-file。"
                );
                ensure!(
                    !value.trim().is_empty() && !value.contains('\0'),
                    "启动内容不能为空或包含空字符。"
                );
                let record = format!("{kind}\0{}\0{value}", mime.unwrap_or(""));
                ensure!(
                    record.len() <= 8192,
                    "启动内容过长，含类型在内最多 8192 个 UTF-8 字节。"
                );
                let text = if target == NOTES {
                    ensure!(kind == "send", "随手记只支持纯文本和图片。");
                    note(&value)?;
                    Some(value.clone())
                } else {
                    None
                };
                base["kind"] = json!(kind);
                base["value"] = json!(value);
                if let Some(m) = mime {
                    base["mime"] = json!(m)
                }
                Ok(Request {
                    parts: vec![part(base, None)?],
                    size: 0,
                    units: 1,
                    text,
                    picture: false,
                    facts: json!({"kind":kind,"sha256":digest(record.as_bytes())}),
                })
            }
        }
    }

    fn attach(
        &self,
        mut base: Value,
        paths: &[PathBuf],
        sharing: bool,
        explicit: Option<&str>,
        root: &Path,
    ) -> Result<Request> {
        ensure!(
            (1..=8).contains(&paths.len()) && usize::from(self.count) >= paths.len(),
            "每次 1 到 8 个文件，本次会话最多 64 个请求或文件。"
        );
        ensure!(
            !sharing || explicit.is_none(),
            "分享附件使用各自的文件格式。"
        );
        let notes = base["package"] == NOTES;
        let mut parts = vec![];
        let mut labels = vec![];
        let mut hashes = vec![];
        let mut seen = BTreeSet::new();
        let mut types = vec![];
        let mut size = 0;
        let mut picture = false;
        for (i, path) in paths.iter().enumerate() {
            let source = files::local(path)?;
            ensure!(seen.insert(source.clone()), "不能重复分享同一个文件。");
            let name = files::name(&source)?;
            let mime = files::mime(&source, explicit)?;
            let is_text = mime == "text/plain";
            let limit = if notes {
                if is_text {
                    8192
                } else {
                    ensure!(
                        sharing
                            && !picture
                            && matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/webp"),
                        "随手记支持纯文本，以及最多一张 PNG、JPEG 或 WebP 图片。"
                    );
                    picture = true;
                    6 * MIB
                }
            } else {
                MAX_FILE
            };
            let file = packages::capture(
                &source,
                &root.join(format!("content-{i}.bin")),
                limit.min(self.remaining - size),
            )
            .context("文件须非空，普通应用每个附件最多 1 GiB，所有请求合计最多 2 GiB。")?;
            size += file.size;
            if notes {
                let bytes = fs::read(&file.path)?;
                if is_text {
                    let raw = std::str::from_utf8(&bytes).context("请将笔记保存为 UTF-8。")?;
                    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
                    note(text)?;
                    labels.push(text.to_owned())
                } else {
                    ensure!(
                        files::image_format(&bytes) == Some(&mime),
                        "图片与扩展名不符。"
                    )
                }
            }
            let mut config = base.clone();
            config["kind"] = json!("file");
            config["name"] = json!(name);
            config["mime"] = json!(mime);
            config["size"] = json!(file.size);
            hashes.push(json!({"size":file.size,"sha256":file.sha256,"mime":mime,"name_sha256":digest(name.as_bytes())}));
            types.push(mime);
            parts.push(part(config, Some(file))?)
        }
        let text = if labels.is_empty() {
            None
        } else {
            let text = labels.join("\n");
            note(&text)?;
            Some(text)
        };
        let facts = if sharing {
            let mime = common_mime(&types);
            base["kind"] = json!("attachments");
            base["mime"] = json!(mime);
            base["slots"] = json!(parts.iter().map(|p| &p.slot).collect::<Vec<_>>());
            parts.push(part(base, None)?);
            json!({"kind":if paths.len()==1{"send-file"}else{"send-multiple"},"mime":mime,"size":size,"items":hashes})
        } else {
            let mut facts = hashes.remove(0);
            facts["kind"] = json!("file");
            facts
        };
        Ok(Request {
            parts,
            size,
            units: paths.len() as u16,
            facts,
            text,
            picture: notes && picture,
        })
    }
    pub fn dispatch(&mut self, device: &mut impl Device, request: Request) -> Result<()> {
        self.reserve(&request)?;
        for part in &request.parts {
            if let Some(file) = &part.file {
                write(
                    device,
                    &part.slot,
                    "input",
                    &[],
                    Some(&file.path),
                    &file.sha256,
                )?;
            }
            write(
                device,
                &part.slot,
                "config",
                &part.config,
                None,
                &digest(&part.config),
            )?;
        }
        let slot = &request.parts.last().context("请求为空。")?.slot;
        device::incoming(device, slot)?;
        for _ in 0..10 {
            match receipt(device, "status", Some(slot))?.as_str() {
                "opened" => return Ok(()),
                "pending" => thread::sleep(Duration::from_millis(180)),
                _ => break,
            }
        }
        bail!("目标应用没有接受这类内容，请检查文件格式或应用入口。")
    }
    fn reserve(&mut self, request: &Request) -> Result<()> {
        // A rejected request can already have occupied guest storage.
        ensure!(
            self.count >= request.units && self.remaining >= request.size,
            "已超出本次临时磁盘预算。"
        );
        self.count -= request.units;
        self.remaining -= request.size;
        Ok(())
    }
}

fn write(
    device: &mut impl Device,
    slot: &str,
    kind: &str,
    bytes: &[u8],
    file: Option<&Path>,
    expected: &str,
) -> Result<()> {
    let target = format!("{PROVIDER}/{kind}/{slot}");
    let response = device.raw(
        &[
            "shell", "-T", "content", "write", "--user", "0", "--uri", &target,
        ],
        if file.is_some() { 360 } else { 40 },
        bytes,
        file,
    )?;
    ensure!(
        response.iter().all(u8::is_ascii_whitespace),
        "临时设备无法接收文件。"
    );
    for attempt in 0..3 {
        match receipt(device, kind, Some(slot)) {
            Ok(actual) => {
                ensure!(actual == expected, "临时设备输入完整性检查失败。");
                return Ok(());
            }
            Err(_) if attempt < 2 => thread::sleep(Duration::from_millis(300)),
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}
pub fn receipt(device: &mut impl Device, method: &str, value: Option<&str>) -> Result<String> {
    let mut args = vec![
        "content", "call", "--user", "0", "--uri", PROVIDER, "--method", method,
    ];
    if let Some(value) = value {
        args.extend(["--arg", value]);
    }
    let reply = device.shell_timeout(&args, if method == "input" { 120 } else { 15 })?;
    static FORMAT: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"^Result: Bundle\[\{receipt=([a-z0-9-]{1,90})\}\]$").unwrap()
    });
    Ok(FORMAT
        .captures(&reply)
        .context("未取得本次设备的文件传递回执。")?[1]
        .to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn immutable_slots_shared_in_order_and_hash_only_report() {
        let work = tempfile::tempdir().unwrap();
        let dir = work.path();
        let a = dir.join("first.txt");
        let b = dir.join("日本語.txt");
        fs::write(&a, "One").unwrap();
        fs::write(&b, "\u{feff}東京").unwrap();
        let mut budget = Budget::default();
        let request = budget
            .prepare(NOTES, None, Input::Share(vec![a.clone(), b]), None, dir)
            .unwrap();
        assert_eq!(request.parts.len(), 3);
        let content: Value = serde_json::from_slice(&request.parts[2].config).unwrap();
        assert!(content["slots"][0] != content["slots"][1]);
        assert_eq!(content["slots"][0], request.parts[0].slot);
        assert_eq!(request.facts["kind"], "send-multiple");
        assert_eq!(request.text.as_deref(), Some("One\n東京"));
        fs::write(a, "Changed").unwrap();
        assert_eq!(
            fs::read(request.parts[0].file.as_ref().unwrap().path.clone()).unwrap(),
            b"One"
        );
        let report = request.facts.to_string();
        for text in ["first.txt", "日本語", "One", "東京", &request.parts[0].slot] {
            assert!(!report.contains(text));
        }
        budget.reserve(&request).unwrap();
        assert_eq!(budget.count, 62);
        assert_eq!(budget.remaining, MAX_TOTAL - request.size);
        budget.count = 1;
        assert!(budget.reserve(&request).is_err());
    }
    #[test]
    fn valid_single_request_and_bad_links() {
        let tmp = tempfile::tempdir().unwrap();
        let budget = Budget::default();
        let message = budget
            .prepare(NOTES, None, Input::Text("日本語".into()), None, tmp.path())
            .unwrap();
        assert_eq!(message.facts["sha256"], digest("send\0\0日本語".as_bytes()));
        for url in [
            "file:/x",
            "content://org.example/n",
            "https:///a",
            "app://user@host",
            "foo:%g1",
            "https://host:0/",
            "intent:open",
            "data:text",
            "http://exa mple.test/",
            "app://[::1]:123456/x",
        ] {
            assert!(link(url).is_err(), "{url}")
        }
        for url in [
            "https://example.test:8443/q?x=1",
            "test-app:custom",
            "mailto:sample@example.test",
            "local://[::1]:80/file",
        ] {
            link(url).unwrap();
        }
        assert_eq!(
            common_mime(&["image/jpeg".into(), "image/png".into()]),
            "image/*"
        );
        assert_eq!(
            common_mime(&["image/webp".into(), "text/plain".into()]),
            "*/*"
        );
        assert!(note(&"🌊".repeat(1001)).is_err());
    }
}
