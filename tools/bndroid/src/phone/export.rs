//! Publish one user-confirmed export from the Transfer app. A directory
//! descriptor pins the destination across window changes. Never overwrite.
use super::{
    content::{PROVIDER, receipt},
    device::Device,
    files::{self, MIB},
};
use crate::digest;
use anyhow::{Context, Result, ensure};
use rustix::fs::{AtFlags, Mode, OFlags, open, openat, unlinkat};
use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
};

pub struct Destination {
    directory: File,
    path: PathBuf,
    published: bool,
}
fn suffix(data: &[u8], text: bool) -> Result<&'static str> {
    if text {
        ensure!(
            !std::str::from_utf8(data)?.contains('\0'),
            "分享的文本包含无效字符。"
        );
        return Ok("txt");
    }
    Ok(if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if data.starts_with(b"\xff\xd8\xff") {
        "jpg"
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        "gif"
    } else if data.len() >= 20
        && data.starts_with(b"RIFF")
        && &data[8..12] == b"WEBP"
        && matches!(&data[12..16], b"VP8 " | b"VP8L" | b"VP8X")
        && u32::from_le_bytes(data[4..8].try_into()?) as usize == data.len() - 8
    {
        "webp"
    } else {
        "bin"
    })
}
impl Destination {
    pub fn open(directory: &Path) -> Result<Self> {
        ensure!(!directory.as_os_str().is_empty(), "请指定已有的导出目录。");
        let path = files::local(directory)?;
        let fd = open(
            &path,
            OFlags::DIRECTORY | OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .context("导出目录必须是可写的已有目录，不能是符号链接。")?;
        rustix::fs::accessat(
            &fd,
            ".",
            rustix::fs::Access::WRITE_OK | rustix::fs::Access::EXEC_OK,
            AtFlags::empty(),
        )?;
        Ok(Self {
            directory: File::from(fd),
            path,
            published: false,
        })
    }
    pub fn enable(&self, device: &mut impl Device) -> Result<()> {
        ensure!(
            receipt(device, "enable", None)? == "enabled"
                && receipt(device, "poll", None)? == "empty",
            "Android 导出目标没有正确初始化。"
        );
        println!("在 Android 内点分享，选择「存到 Mac」并确认。请等到显示保存成功再关闭模拟器。");
        Ok(())
    }
    pub fn poll(&mut self, device: &mut impl Device) -> Result<bool> {
        if self.published {
            return Ok(true);
        }
        let status = receipt(device, "poll", None)?;
        if status == "empty" {
            return Ok(false);
        }
        let (text, len, sha) = parse(&status)?;
        let data = device.raw(
            &[
                "shell",
                "-T",
                "content",
                "read",
                "--user",
                "0",
                "--uri",
                &format!("{PROVIDER}/copy"),
            ],
            40,
            &[],
            None,
        )?;
        ensure!(
            data.len() == len && digest(&data) == sha,
            "导出内容与确认时不同。"
        );
        let dest = self.publish(&data, text)?;
        self.published = true;
        println!("已保存 {} 字节  {}", len, dest.display());
        if receipt(device, "saved", Some(&status)).ok().as_deref() != Some("saved") {
            eprintln!("文件已保存，临时设备未能显示确认。请以终端路径为准。")
        }
        Ok(true)
    }
    fn publish(&self, data: &[u8], text: bool) -> Result<PathBuf> {
        let token = getrandom::u64().map_err(|_| anyhow::anyhow!("无法创建导出文件。"))?;
        let name = format!("Bndroid-{token:016x}.{}", suffix(data, text)?);
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut out = File::from(openat(
            &self.directory,
            &name,
            flags,
            Mode::RUSR | Mode::WUSR,
        )?);
        if let Err(e) = out.write_all(data).and_then(|_| out.sync_all()) {
            let _ = unlinkat(&self.directory, &name, AtFlags::empty());
            return Err(e.into());
        }
        Ok(self.path.join(name))
    }
}
fn parse(status: &str) -> Result<(bool, usize, &str)> {
    let mut fields = status.split('-');
    let kind = fields.next().unwrap_or_default();
    let len = fields.next().unwrap_or_default();
    let hash = fields.next().unwrap_or_default();
    ensure!(
        matches!(kind, "text" | "stream")
            && !len.starts_with('0')
            && len.bytes().all(|c| c.is_ascii_digit())
            && hash.len() == 64
            && hash
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            && fields.next().is_none(),
        "无效的设备导出请求。"
    );
    let n = len.parse::<usize>()?;
    ensure!(
        (1..=6 * MIB as usize).contains(&n),
        "导出文件须非空并且不超过 6 MiB。"
    );
    Ok((kind == "text", n, hash))
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    #[test]
    fn only_fresh_private_destination() {
        let dir = tempfile::tempdir().unwrap();
        let dest = Destination::open(dir.path()).unwrap();
        let one = dest.publish(b"A", true).unwrap();
        let two = dest.publish(b"two", false).unwrap();
        assert_eq!(one.extension().unwrap(), "txt");
        assert_eq!(two.extension().unwrap(), "bin");
        assert_eq!(one.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let link = dir.path().join("link");
        symlink(dir.path(), &link).unwrap();
        assert!(Destination::open(&link).is_err());
        assert!(dest.publish(b"bad\0", true).is_err());
        assert_eq!(std::fs::read(one).unwrap(), b"A");
    }
    #[test]
    fn verify_format_before_copy() {
        let hash = digest(b"abc");
        assert_eq!(
            parse(&format!("stream-3-{hash}")).unwrap(),
            (false, 3, hash.as_str())
        );
        for x in ["text-0", "stream-03", "stream-9999999", "bin-30"] {
            assert!(parse(&format!("{x}-{hash}")).is_err())
        }
        assert_eq!(suffix(b"\xff\xd8\xff", false).unwrap(), "jpg");
        assert_eq!(
            suffix(b"RIFF\x0c\0\0\0WEBPVP8X....", false).unwrap(),
            "webp"
        );
    }
}
