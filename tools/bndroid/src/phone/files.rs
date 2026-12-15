//! Host input admission, MIME maps and shared Android media copies.
use super::device::Device;
use crate::packages::{self, Snapshot};
use anyhow::{Context, Result, bail, ensure};
use regex_lite::Regex;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub const MIB: u64 = 1024 * 1024;

pub fn path_str(p: &Path) -> Result<&str> {
    p.to_str().context("请选择 UTF-8 编码的路径。")
}
pub fn local(path: &Path) -> Result<PathBuf> {
    let p = match path.strip_prefix("~") {
        Ok(tail) => PathBuf::from(std::env::var_os("HOME").context("缺少主目录。")?).join(tail),
        Err(_) => std::path::absolute(path)?,
    };
    ensure!(!p.is_symlink(), "请直接指定源文件或目录，不支持符号链接。");
    Ok(p)
}
pub fn name(path: &Path) -> Result<&str> {
    let v = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("无法识别文件名。")?;
    ensure!((1..=255).contains(&v.len()) && !v.contains(['\\','/']) &&
        !v.chars().any(|c|c.is_control() || matches!(c,'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')),
        "请使用不含控制字符和反斜线的文件名。");
    Ok(v)
}

const TYPES: &[(&str, &str)] = &[
    ("txt", "text/plain"),
    ("log", "text/plain"),
    ("md", "text/markdown"),
    ("json", "application/json"),
    ("csv", "text/csv"),
    ("xml", "application/xml"),
    ("pdf", "application/pdf"),
    ("html", "text/html"),
    ("htm", "text/html"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("png", "image/png"),
    ("bmp", "image/bmp"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
    ("heic", "image/heic"),
    ("svg", "image/svg+xml"),
    ("mp3", "audio/mpeg"),
    ("wav", "audio/wav"),
    ("ogg", "audio/ogg"),
    ("mp4", "video/mp4"),
    ("webm", "video/webm"),
    ("vcf", "text/x-vcard"),
    ("zip", "application/zip"),
    ("epub", "application/epub+zip"),
    ("mkv", "video/x-matroska"),
    ("mov", "video/quicktime"),
    ("m4v", "video/mp4"),
    ("mpeg", "video/mpeg"),
    ("mpg", "video/mpeg"),
    ("ts", "video/mp2t"),
    ("avi", "video/x-msvideo"),
    ("m4a", "audio/mp4"),
    ("opus", "audio/ogg"),
    ("flac", "audio/flac"),
    ("aac", "audio/aac"),
    ("3gp", "video/3gpp"),
    ("srt", "application/x-subrip"),
    ("vtt", "text/vtt"),
    ("doc", "application/msword"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    ("odt", "application/vnd.oasis.opendocument.text"),
    ("ics", "text/calendar"),
    ("rtf", "application/rtf"),
    ("tar", "application/x-tar"),
    ("gz", "application/gzip"),
];
pub fn valid_mime(mime: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[a-z0-9][a-z0-9!#$&^_.+\-]{0,126}/[a-z0-9][a-z0-9!#$&^_.+\-]{0,126}$")
            .unwrap()
    });
    RE.is_match(mime)
}
pub fn mime(path: &Path, explicit: Option<&str>) -> Result<String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let found = explicit
        .or_else(|| TYPES.iter().find(|(k, _)| *k == ext).map(|t| t.1))
        .context("请用 --mime-type 指定文件类型。")?;
    ensure!(valid_mime(found), "请指定具体的小写 MIME 类型。");
    Ok(found.to_owned())
}
pub fn image_format(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        Some("image/png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF89a") || data.starts_with(b"GIF87a") {
        Some("image/gif")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}
pub struct Import {
    pub file: Snapshot,
    pub mime: String,
    pub dest: String,
}
impl Import {
    pub fn receipt(&self) -> Value {
        json!({"size":self.file.size,"mime":self.mime,"sha256":self.file.sha256})
    }
    pub fn push(&self, device: &mut impl Device) -> Result<()> {
        let directory = self
            .dest
            .rsplit_once('/')
            .context("Invalid device destination")?
            .0;
        device.shell(&["mkdir", "-p", directory])?;
        device.raw(
            &["push", path_str(&self.file.path)?, &self.dest],
            45,
            &[],
            None,
        )?;
        let sum = device.shell(&["sha256sum", &self.dest])?;
        ensure!(
            sum.split_whitespace().next() == Some(&self.file.sha256),
            "临时设备中的文件校验失败。"
        );
        device.shell_timeout(
            &[
                "am",
                "broadcast",
                "--user",
                "0",
                "-a",
                "android.intent.action.MEDIA_SCANNER_SCAN_FILE",
                "-d",
                &format!("file://{}", self.dest),
            ],
            30,
        )?;
        Ok(())
    }
}
pub(super) fn push_data(
    device: &mut impl Device,
    pkg: &str,
    files: &[crate::app_files::Data],
) -> Result<()> {
    ensure!(packages::valid_package(pkg), "无效的应用目录。");
    for data in files {
        ensure!(
            bndr_sm::android_files::relative(&data.name),
            "无效的离线文件路径。"
        );
        let dest = format!("/sdcard/Android/data/{pkg}/files/{}", data.name);
        let parent = dest.rsplit_once('/').context("缺少应用目录。")?.0;
        device
            .shell(&["mkdir", "-p", parent])
            .context("模拟器无法建立应用数据子目录。")?;
        device
            .raw(&["push", path_str(&data.file.path)?, &dest], 90, &[], None)
            .context("模拟器无法接收应用数据。")?;
        let sum = device
            .shell_timeout(&["sha256sum", &dest], 45)
            .context("无法读取导入的文件。")?;
        ensure!(
            sum.split_whitespace().next() == Some(data.file.sha256.as_str()),
            "模拟器里的应用数据校验失败。"
        );
    }
    Ok(())
}

pub fn imports(root: &Path, paths: &[PathBuf], photos: bool) -> Result<Vec<Import>> {
    ensure!(paths.len() <= 8, "文件选择器最多支持 8 个文件。");
    let mut seen = BTreeSet::new();
    let mut remaining = 16 * MIB;
    let mut staged = Vec::new();
    for (i, source) in paths.iter().enumerate() {
        let path = local(source)?;
        name(&path)?;
        ensure!(seen.insert(path.clone()), "请选择不同的文件。");
        let mime = mime(&path, None)?;
        let extension = TYPES
            .iter()
            .find(|(_, m)| *m == mime)
            .context("未知文件格式。")?
            .0;
        let (folder, stem) = if photos {
            ("Pictures", "Photo")
        } else {
            ("Download", "Item")
        };
        let basename = format!("{stem}_{:02}.{extension}", i + 1);
        let file = packages::capture(&path, &root.join(&basename), remaining.min(8 * MIB))
            .context("每个文件须非空且不超过 8 MiB，合计不超过 16 MiB。")?;
        if photos && image_format(&fs::read(&file.path)?) != Some(&mime) {
            bail!("--photo 需要 PNG、JPEG、GIF 或 WebP 图片。");
        }
        remaining -= file.size;
        staged.push(Import {
            file,
            mime,
            dest: format!("/sdcard/{folder}/Bndroid/{basename}"),
        })
    }
    Ok(staged)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn admitted_files_use_numbered_slots_and_keep_original() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let source = root.join("日本語.jpeg");
        fs::write(&source, b"\xff\xd8\xff\x01").unwrap();
        let data = imports(root, std::slice::from_ref(&source), true).unwrap();
        assert_eq!(data[0].dest, "/sdcard/Pictures/Bndroid/Photo_01.jpg");
        assert_ne!(data[0].file.path, source);
        assert!(source.exists());
        fs::write(&source, b"not jpeg").unwrap();
        assert!(imports(root, &[source], true).is_err());
        assert_eq!(
            mime(Path::new("book.ePub"), None).unwrap(),
            "application/epub+zip"
        );
        for bad in ["image/*", "Text/plain", "a/b/c", "text/plain\n", "/x", "a/"] {
            assert!(!valid_mime(bad))
        }
    }
}
