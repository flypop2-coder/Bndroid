//! Check actual MediaStore output, lens and foreground camera activity
//! on the disposable Android image. Never opt in to location tagging.
use super::super::{files::MIB, image};
use super::{Device, Report, device, ms};
use crate::digest;
use anyhow::{Result, bail, ensure};
use regex_lite::Regex;
use serde_json::json;
use std::{collections::BTreeMap, sync::LazyLock};

const IMAGES: &str = "content://media/external/images/media";
const FIELDS: &str = "_id:_size:mime_type:width:height:owner_package_name:is_pending";

pub(super) fn client<'a>(data: &'a str, owner: &str) -> Option<&'a str> {
    let marker = format!("Client Package Name: {owner},");
    let mut ids = data.lines().filter_map(|line| {
        let (id, client) = line.strip_prefix("(Camera ID: ")?.split_once(", ")?;
        client.contains(&marker).then_some(id)
    });
    let id = ids.next()?.parse::<u32>().ok()?;
    if ids.next().is_some() {
        return None;
    }
    device::facing(data).get(&id).copied()
}
pub(super) type Photos = BTreeMap<u64, (u64, u32, u32)>;
fn parse_photos(data: &str, owner: &str) -> Photos {
    static ROW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^Row: [0-9]+ _id=([0-9]+), _size=([0-9]+), mime_type=image/jpeg, width=([0-9]+), height=([0-9]+), ",
        r"owner_package_name=([a-zA-Z0-9._]+), is_pending=0$"
    )).unwrap()
    });
    data.lines()
        .filter_map(|line| {
            let row = ROW.captures(line)?;
            if &row[5] != owner {
                return None;
            }
            let (id, size, width, height) = (
                row[1].parse().ok()?,
                row[2].parse().ok()?,
                row[3].parse::<u32>().ok()?,
                row[4].parse().ok()?,
            );
            ((1..=8 * MIB).contains(&size) && width.min(height) >= 320)
                .then_some((id, (size, width, height)))
        })
        .collect()
}
pub(super) fn images(d: &mut impl Device, owner: &str) -> Result<Photos> {
    Ok(parse_photos(
        &d.shell(&[
            "content",
            "query",
            "--user",
            "0",
            "--uri",
            IMAGES,
            "--projection",
            FIELDS,
        ])?,
        owner,
    ))
}
pub(super) fn new_photo(
    d: &mut impl Device,
    r: &mut Report,
    owner: &str,
    previous: Photos,
    key: &str,
) -> Result<()> {
    for _ in 0..20 {
        let mut added = images(d, owner)?;
        added.retain(|id, _| !previous.contains_key(id));
        if let Some((id, (size, width, height))) = added.pop_first() {
            ensure!(added.is_empty(), "拍摄后媒体库中新增多张照片。");
            let bytes = d.raw(
                &[
                    "shell",
                    "-T",
                    "content",
                    "read",
                    "--user",
                    "0",
                    "--uri",
                    &format!("{IMAGES}/{id}"),
                ],
                20,
                &[],
                None,
            )?;
            let dims = image::jpeg(&bytes)?;
            ensure!(
                bytes.len() as u64 == size && (dims == (width, height) || dims == (height, width)),
                "相机输出的 JPEG 与媒体记录不符。"
            );
            r.data[key] =
                json!({"bytes":size,"width":width,"height":height,"sha256":digest(&bytes)});
            r.check("camera-media-jpeg");
            return Ok(());
        }
        ms(450);
    }
    bail!("拍摄后未在媒体库找到新照片。")
}
#[cfg(test)]
mod tests {
    use super::*;
    fn active(data: &str) -> Option<&str> {
        client(data, "org.bndroid.device")
    }
    fn photos(data: &str) -> Photos {
        parse_photos(data, "org.bndroid.device")
    }
    #[test]
    fn active_client_requires_one_matching_static_lens() {
        let dump = "== Camera HAL device device@1.0/internal/10 (v3.6) static information: ==\n Facing: Back\n Facing: Front\n== Camera HAL device device@1.0/internal/1 (v3.6) static information: ==\n Facing: Front\n";
        let client =
            "(Camera ID: 10, PID: 1110, Client Package Name: org.bndroid.device, user=0)\n";
        assert_eq!(active(&format!("{client}{dump}")), Some("Back"));
        for wrong in [
            client.replace("10,", "4,"),
            client.replace("device", "camera3"),
            client.repeat(2),
            String::new(),
        ] {
            assert!(active(&format!("{wrong}{dump}")).is_none())
        }
    }
    #[test]
    fn completed_jpegs_only() {
        let row = "Row: 0 _id=291, _size=95003, mime_type=image/jpeg, width=960, height=1280, owner_package_name=org.bndroid.device, is_pending=0";
        assert_eq!(photos(row).get(&291), Some(&(95003, 960, 1280)));
        for (old, new) in [
            ("jpeg", "png"),
            ("device", "app1"),
            ("95003", "9500300"),
            ("960", "0"),
            ("pending=0", "pending=1"),
        ] {
            assert!(photos(&row.replace(old, new)).is_empty())
        }
    }
}
