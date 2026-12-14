//! Read one bounded, well-formed Android accessibility tree at a time.
//! Identity checks and screen bounds live here for all UI drivers.
use super::{
    device::{self, Device},
    files::MIB,
};
use anyhow::{Context, Result, bail, ensure};
use quick_xml::{Reader, XmlVersion, events::Event};
use regex_lite::Regex;
use std::{sync::LazyLock, thread, time::Duration};

pub fn check_focus(device: &mut impl Device, owner: &str) -> Result<()> {
    ensure!(
        device::current(device)?.is_some_and(|f| f.0 == owner),
        "控件所属应用已离开前台，取消输入。"
    );
    Ok(())
}
#[derive(Default, Clone)]
pub struct Node {
    pub pkg: String,
    pub id: String,
    pub text: String,
    pub desc: String,
    pub class: String,
    pub enabled: bool,
    pub clickable: bool,
    pub checkable: bool,
    pub checked: Option<bool>,
    pub upright: bool,
    pub long_clickable: bool,
    pub focused: bool,
    pub selected: bool,
    bounds: String,
    wide: bool,
}
impl Node {
    pub fn center(&self) -> Result<(u32, u32)> {
        static RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]$").unwrap());
        let v = RE.captures(&self.bounds).context("目标控件不可见。")?;
        let (x, y, r, b) = (
            v[1].parse::<u32>()?,
            v[2].parse::<u32>()?,
            v[3].parse::<u32>()?,
            v[4].parse::<u32>()?,
        );
        let (w, h) = if self.wide { (1600, 720) } else { (720, 1600) };
        ensure!(x < r && y < b && r <= w && b <= h, "目标控件不在屏幕内。");
        Ok(((x + r) / 2, (y + b) / 2))
    }
}
pub(super) fn parse(bytes: &[u8]) -> Result<Vec<Node>> {
    ensure!(bytes.len() <= 3 * MIB as usize, "Android 窗口结构过大。");
    let mut reader = Reader::from_reader(bytes);
    let mut result = Vec::new();
    let mut wide = false;
    let mut upright = true;
    let mut root = false;
    let mut depth = 0usize;
    loop {
        let event = reader.read_event()?;
        match &event {
            Event::Empty(element) | Event::Start(element) => {
                let open = matches!(&event, Event::Start(_));
                if depth == 0 {
                    ensure!(
                        !root && open && element.name().as_ref() == b"hierarchy",
                        "Android 窗口结构不完整。"
                    );
                    root = true;
                    if let Some(rotation) = element.try_get_attribute("rotation")? {
                        upright = rotation.value.as_ref() == b"0";
                        wide = match rotation.value.as_ref() {
                            b"0" | b"2" => false,
                            b"1" | b"3" => true,
                            _ => bail!("未知窗口方向。"),
                        };
                    }
                } else if element.name().as_ref() == b"node" {
                    let mut node = Node {
                        wide,
                        upright,
                        ..Default::default()
                    };
                    for attr in element.attributes() {
                        let attr = attr?;
                        let value = || {
                            attr.normalized_value(XmlVersion::Implicit1_0)
                                .map(|s| s.into_owned())
                        };
                        match attr.key.as_ref() {
                            b"package" => node.pkg = value()?,
                            b"resource-id" => node.id = value()?,
                            b"text" => node.text = value()?,
                            b"content-desc" => node.desc = value()?,
                            b"class" => node.class = value()?,
                            b"clickable" => node.clickable = attr.value.as_ref() == b"true",
                            b"checkable" => node.checkable = attr.value.as_ref() == b"true",
                            b"checked" => {
                                node.checked = match attr.value.as_ref() {
                                    b"true" => Some(true),
                                    b"false" => Some(false),
                                    _ => None,
                                }
                            }
                            b"long-clickable" => {
                                node.long_clickable = attr.value.as_ref() == b"true"
                            }
                            b"focused" => node.focused = attr.value.as_ref() == b"true",
                            b"selected" => node.selected = attr.value.as_ref() == b"true",
                            b"bounds" => node.bounds = value()?,
                            b"enabled" => node.enabled = attr.value.as_ref() == b"true",
                            _ => {}
                        }
                    }
                    ensure!(result.len() < 16384, "窗口控件过多。");
                    result.push(node);
                }
                if open {
                    depth += 1;
                }
                ensure!(depth <= 512, "窗口层级过深。");
            }
            Event::End(_) => depth = depth.checked_sub(1).context("多余的结束标签。")?,
            Event::DocType(_) => bail!("窗口结构包含无效声明。"),
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(root && depth == 0, "Android 窗口结构不完整。");
    Ok(result)
}

pub fn exactly<'a>(
    nodes: &'a [Node],
    owner: &str,
    label: &str,
    filter: impl Fn(&Node) -> bool,
) -> Result<&'a Node> {
    let mut candidates = nodes.iter().filter(|n| n.pkg == owner && filter(n));
    let result = candidates
        .next()
        .with_context(|| format!("未找到目标控件  {owner} · {label}。"))?;
    ensure!(
        candidates.next().is_none(),
        "发现多个同名目标控件  {owner} · {label}。"
    );
    Ok(result)
}
pub fn named<'a>(nodes: &'a [Node], owner: &str, label: &str) -> Result<&'a Node> {
    exactly(nodes, owner, label, |n| n.desc == label && n.enabled)
}
pub fn resource<'a>(nodes: &'a [Node], owner: &str, id: &str, active: bool) -> Result<&'a Node> {
    let full = format!("{owner}:id/{id}");
    exactly(nodes, owner, id, |n| n.id == full && (!active || n.enabled))
}
pub fn locate(device: &mut impl Device, owner: &str, id: &str, active: bool) -> Result<Node> {
    Ok(resource(&tree(device)?, owner, id, active)?.clone())
}
pub fn tree(device: &mut impl Device) -> Result<Vec<Node>> {
    for attempt in 0..3 {
        let nonce = getrandom::u64().map_err(|_| anyhow::anyhow!("无法创建临时文件。"))?;
        let path = format!("/data/local/tmp/bndroid-window-{nonce}.xml");
        let data = device
            .shell_timeout(&["uiautomator", "dump", &path], 22)
            .and_then(|reply| {
                ensure!(reply.contains(&path), "未能读回窗口记录。");
                device.raw(&["exec-out", "cat", &path], 12, &[], None)
            });
        let _ = device.shell(&["rm", "-f", &path]);
        match data {
            Ok(bytes) => return parse(&bytes),
            Err(_) if attempt < 2 => thread::sleep(Duration::from_millis(600 + 500 * attempt)),
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

pub fn ms(n: u64) {
    thread::sleep(Duration::from_millis(n))
}
pub fn activity(d: &mut impl Device, owner: &str, entry: &str) -> Result<()> {
    ensure!(
        device::current(d)?.is_some_and(|(pkg, component)| pkg == owner && component == entry),
        "目标窗口已变化，停止操作。"
    );
    Ok(())
}
pub fn tap(d: &mut impl Device, (x, y): (u32, u32)) -> Result<()> {
    d.shell(&["input", "tap", &x.to_string(), &y.to_string()])?;
    Ok(())
}
pub fn press(d: &mut impl Device, node: &Node) -> Result<()> {
    check_focus(d, &node.pkg)?;
    tap(d, node.center()?)
}
pub fn field(d: &mut impl Device, owner: &str, id: &str) -> Result<()> {
    let node = locate(d, owner, id, true)?;
    press(d, &node)
}
pub fn input(d: &mut impl Device, owner: &str, text: &str) -> Result<()> {
    check_focus(d, owner)?;
    d.shell(&["input", "text", &text.replace(' ', "%s")])?;
    Ok(())
}
pub fn swipe(d: &mut impl Device, owner: &str, [x, y, a, b, t]: [u32; 5]) -> Result<()> {
    check_focus(d, owner)?;
    d.shell(&[
        "input",
        "swipe",
        &x.to_string(),
        &y.to_string(),
        &a.to_string(),
        &b.to_string(),
        &t.to_string(),
    ])?;
    Ok(())
}
pub fn go_home(d: &mut impl Device) -> Result<()> {
    device::home(d)?;
    device::wait_focus(d, device::HOME, 20)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn unique(bytes: &[u8], owner: &str, id: &str, active: bool) -> Result<Node> {
        Ok(resource(&parse(bytes)?, owner, id, active)?.clone())
    }
    const NODE: &str = r#"<node package="org.test" resource-id="org.test:id/key" text="Tokyo&#10;水 &amp; 雲" enabled="true" bounds="[100,30][120,72]"/>"#;
    #[test]
    fn unique_visible_control_in_one_window() {
        let tree = format!(r#"<hierarchy rotation="0">{NODE}</hierarchy>"#);
        let found = unique(tree.as_bytes(), "org.test", "key", true).unwrap();
        assert_eq!(found.center().unwrap(), (110, 51));
        assert_eq!(found.text, "Tokyo\n水 & 雲");
        for bad in [
            tree.replace(NODE, &format!("{NODE}{NODE}")),
            tree.replace("true", "false"),
            tree.replace("org.test", "other.test"),
            tree.replace("</hierarchy>", ""),
            format!("<!DOCTYPE anything>{tree}"),
        ] {
            assert!(unique(bad.as_bytes(), "org.test", "key", true).is_err())
        }
        let rotated = tree.replace("120,72", "1100,400");
        assert!(
            unique(rotated.as_bytes(), "org.test", "key", true)
                .unwrap()
                .center()
                .is_err()
        );
        assert_eq!(
            unique(
                rotated
                    .replace("rotation=\"0\"", "rotation=\"1\"")
                    .as_bytes(),
                "org.test",
                "key",
                true
            )
            .unwrap()
            .center()
            .unwrap(),
            (600, 215)
        );
    }
}
