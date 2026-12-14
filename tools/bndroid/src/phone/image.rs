//! Only accept the two guest resolutions and complete RGB/RGBA PNGs.
//! File framing is checked before allocation. Poster geometry has a larger
//! budget and is independent from the screenshot contract.
use super::files::{self, MIB};
use crate::packages;
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct Pixels {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}
impl Pixels {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = fs::read(path)?;
        Self::decode(&bytes)
    }
    pub fn color(&self, x: usize, y: usize) -> [u8; 3] {
        let i = 3 * (y * self.width + x);
        self.rgb[i..i + 3].try_into().unwrap()
    }
    pub fn decode(data: &[u8]) -> Result<Self> {
        ensure!(data.len() <= 8 * MIB as usize, "Android 截图过大。");
        let (w, h) = envelope(data, true)?;
        ensure!(
            matches!((w, h), (720, 1600) | (1600, 720)),
            "临时设备的分辨率不符。"
        );
        let mut reader = png::Decoder::new(data).read_info()?;
        let mut bytes = vec![0; reader.output_buffer_size()];
        let output = reader.next_frame(&mut bytes)?;
        ensure!(
            (output.width, output.height) == (w, h) && output.buffer_size() == bytes.len(),
            "Android 截图不完整。"
        );
        let rgb = match output.color_type {
            png::ColorType::Rgb => bytes,
            png::ColorType::Rgba => bytes
                .chunks_exact(4)
                .flat_map(|chunk| [chunk[0], chunk[1], chunk[2]])
                .collect(),
            _ => bail!("无效的 Android 截图色彩。"),
        };
        ensure!(rgb.len() == 3 * 720 * 1600, "Android 截图无法解码。");
        Ok(Self {
            width: w as usize,
            height: h as usize,
            rgb,
        })
    }
}
pub fn delta(a: [u8; 3], b: [u8; 3]) -> u8 {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| x.abs_diff(y))
        .max()
        .unwrap()
}

fn envelope(data: &[u8], screenshot: bool) -> Result<(u32, u32)> {
    ensure!(data.starts_with(b"\x89PNG\r\n\x1a\n"), "需要 PNG 图像。");
    let mut size = None;
    let mut pixels = false;
    let mut pos = 8;
    while pos + 12 <= data.len() {
        let len = u32::from_be_bytes(data[pos..pos + 4].try_into()?) as usize;
        let end = pos + 8 + len;
        ensure!(
            end + 4 <= data.len()
                && crc32fast::hash(&data[pos + 4..end])
                    == u32::from_be_bytes(data[end..end + 4].try_into()?),
            "PNG 数据不完整。"
        );
        match &data[pos + 4..pos + 8] {
            b"IHDR" => {
                ensure!(pos == 8 && len == 13, "无效的 PNG 头。");
                let fields = &data[pos + 8..end];
                if screenshot {
                    ensure!(
                        fields[8] == 8 && matches!(fields[9], 2 | 6) && fields[10..] == [0; 3],
                        "临时设备的截图格式不符。"
                    );
                }
                size = Some((
                    u32::from_be_bytes(fields[..4].try_into()?),
                    u32::from_be_bytes(fields[4..8].try_into()?),
                ))
            }
            b"IDAT" => pixels |= len > 0,
            b"IEND" => {
                ensure!(
                    end + 4 == data.len() && len == 0 && pixels,
                    "图像尾部不完整。"
                );
                return size.context("缺失 PNG 图像信息。");
            }
            b"acTL" if screenshot => bail!("截图必须为单帧图像。"),
            _ => {}
        }
        pos = end + 4;
    }
    bail!("PNG 文件不完整。")
}

pub fn jpeg(data: &[u8]) -> Result<(u32, u32)> {
    ensure!(
        data.starts_with(b"\xff\xd8") && data.ends_with(b"\xff\xd9"),
        "请选择完整的 JPEG 图片。"
    );
    let mut pos = 2;
    let mut shape = None;
    while pos + 4 <= data.len() && data[pos] == 255 {
        pos += 1;
        let marker = data[pos];
        if marker == 255 {
            continue;
        }
        let size = usize::from(u16::from_be_bytes(data[pos + 1..pos + 3].try_into()?));
        ensure!(
            size >= 2 && pos + 1 + size <= data.len() - 2 && marker != 0xd9,
            "JPEG 数据有误。"
        );
        if matches!(marker, 0xc0..=0xc2) {
            ensure!(
                shape.is_none() && size >= 11 && size == 8 + 3 * usize::from(data[pos + 8]),
                "JPEG 帧头有误。"
            );
            let dimension =
                |i: usize| u32::from(u16::from_be_bytes([data[pos + i], data[pos + i + 1]]));
            shape = Some((dimension(6), dimension(4)));
        }
        if marker == 0xda && size >= 8 && pos + 1 + size < data.len() - 2 {
            return shape.context("缺少 JPEG 尺寸。");
        }
        pos += 1 + size
    }
    bail!("JPEG 缺少像素数据。")
}
pub fn poster(root: &Path, path: &Path) -> Result<PathBuf> {
    let source = files::local(path)?;
    let ty = files::mime(&source, None)?;
    let file = match ty.as_str() {
        "image/jpeg" => "poster.jpg",
        "image/png" => "poster.png",
        _ => bail!("请使用 PNG 或 JPEG 海报。"),
    };
    let shot = packages::capture(&source, &root.join(file), 8 * MIB)?;
    let data = fs::read(&shot.path)?;
    let (w, h) = if ty == "image/png" {
        envelope(&data, false)?
    } else {
        jpeg(&data)?
    };
    ensure!(
        (1..=4096).contains(&w) && (1..=4096).contains(&h) && w * h <= 12_000_000,
        "海报最长边为 4096 像素，面积不超过 1200 万像素。"
    );
    Ok(shot.path)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn make(w: u32, h: u32) -> Vec<u8> {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, w, h);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&vec![193; 3 * (w * h) as usize])
            .unwrap();
        data
    }
    #[test]
    fn only_valid_screenshot_dimensions_and_complete_payload() {
        let mut data = make(720, 1600);
        assert_eq!(Pixels::decode(&data).unwrap().color(222, 134), [193; 3]);
        assert!(Pixels::decode(&make(10, 20)).is_err());
        data[42] ^= 1;
        assert!(Pixels::decode(&data).is_err());
        data[42] ^= 1;
        data.push(0);
        assert!(Pixels::decode(&data).is_err());
        data.truncate(33);
        assert!(Pixels::decode(&data).is_err());
    }
    #[test]
    fn staged_camera_wall_is_bounded() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("input.png");
        fs::write(&path, make(2048, 1)).unwrap();
        let copy = poster(folder.path(), &path).unwrap();
        fs::write(path, b"changed").unwrap();
        assert_eq!(
            envelope(&fs::read(copy).unwrap(), false).unwrap(),
            (2048, 1)
        );
        assert!(jpeg(b"\xff\xd8\xff\xd9").is_err())
    }
}
