//! Optional local app pins. A sample is admitted only after its own
//! immutable snapshot was verified. Generic --apk does not use this catalog.
use super::files::{self, Import, MIB};
use crate::{
    apps,
    avd::Sdk,
    digest,
    packages::{self, Package},
};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub const LOCAL_SIGNER: &str = "e7412e1cc0ffbd21000ece5176d00837ce276e42e6b52bed99cb5e62857b77bf";
const PDF: &str = "e687ceae30324b279a36224936f07c8e238d130c8daa6801bab82435e21e548d";
const WALLS: [(&str, &str); 2] = [
    (
        "alpine",
        "90893c43770cb345afa6262c95ca98cd0666cc7330cbdb6cedc41b3ccc79e15a",
    ),
    (
        "coast",
        "7645a9487ede31ac0fd7383bebb11407a86fa4344498d965ae82ad0fcc169975",
    ),
];
const OBB: [&str; 2] = [
    "main.2.org.bndroid.expansion.obb",
    "patch.3.org.bndroid.expansion.obb",
];

pub struct Pin {
    pub file: &'static str,
    pub package: &'static str,
    hash: &'static str,
    signer: &'static str,
}
const CALC: Pin = Pin {
    file: "OpenCalc.v3.2.1.apk",
    package: "com.darkempire78.opencalculator",
    hash: "43b6befd1fecc686ba1611bbda18896cc26d966047e788be995def569a4510f3",
    signer: "21050fd6d36798d9758b6ca5202aeb50a5bbbdc756141d94e36f6c8c168c0959",
};
const EDITOR: Pin = Pin {
    file: "TextPad-v1.31.4.apk",
    package: "com.maxistar.textpad",
    hash: "9eefb40d1fd51e21c8bc1aab31e3e9c53a096437e1e12bfac9208d6ce4928448",
    signer: "93d4bac4b1ee73e5e6d089409975101649d358e0ec06b8489d96ff2ebd55286a",
};
const GALLERY: Pin = Pin {
    file: "gallery-52-foss-arm64-v8a-release.apk",
    package: "org.fossify.gallery",
    hash: "9fd3e3ba6843825728872cc9e7ca236450fb207c69fe7423b7aeb83dca42da67",
    signer: "affdb124d3f4720c2f98dbca9eacba0514fba4306e20a2786c861c3c0d6ff292",
};
pub const READER: Pin = Pin {
    file: "com.artifex.mupdf.mini.app_270.apk",
    package: "com.artifex.mupdf.mini.app",
    hash: "1a8a97cc9c8e8647b60d8c0f22eb3693d2d494a8982cc881e6fbef5b45830d6a",
    signer: "a886f9238d09334766adb32d161fe7ad42ae5786a34b8de6a48ea28ffa973b6e",
};
pub const VIDEO: Pin = Pin {
    file: "com.brouken.player_2174.apk",
    package: "com.brouken.player",
    hash: "89e459ee69f2350f5006fb514d7a7e7f2f9b4e590c3b03b1f4e66c0ffc16d1a2",
    signer: "0dd37a735ff75f06d09aa661baf79a8d12864f41aeb0311d817dbc85f1ded7f8",
};
impl Pin {
    pub fn path(&self, repo: &Path) -> PathBuf {
        repo.join(".bndroid/demos").join(self.file)
    }
    pub fn verify(&self, package: &Package) -> Result<()> {
        ensure!(
            package.identity.package == self.package
                && package.parts.is_empty()
                && package.expansions.is_empty()
                && package.signers.as_slice() == [self.signer]
                && package.install_sha256 == self.hash,
            "{} 与指定的演示版本或发布签名不符。可移出该文件或使用 --android。",
            self.file
        );
        Ok(())
    }
}
pub fn document(repo: &Path) -> PathBuf {
    repo.join("output/pdf/field-notes.pdf")
}
pub fn check_document(hash: &str) -> Result<()> {
    ensure!(hash == PDF, "阅读演示仅支持仓库内的两页示例 PDF。");
    Ok(())
}
pub fn optional(repo: &Path) -> Result<Vec<&'static Pin>> {
    let mut pins = vec![];
    for pin in [&CALC, &EDITOR, &GALLERY, &READER] {
        let path = pin.path(repo);
        ensure!(!path.is_symlink(), "演示文件不能是符号链接  {}", pin.file);
        if path.try_exists()? {
            pins.push(pin);
        }
    }
    Ok(pins)
}
fn wall(repo: &Path, stem: &str) -> PathBuf {
    repo.join("user/android-preview/assets")
        .join(format!("{stem}.webp"))
}
pub fn media(repo: &Path, root: &Path, reader: bool) -> Result<Vec<Import>> {
    let mut items = files::imports(root, &WALLS.map(|(name, _)| wall(repo, name)), true)?;
    for (item, (_, expected)) in items.iter().zip(WALLS) {
        ensure!(item.file.sha256 == expected, "示例图片内容不符。");
    }
    if reader {
        let file = packages::capture(&document(repo), &root.join("field-notes.pdf"), 8 * MIB)?;
        check_document(&file.sha256)?;
        items.push(Import {
            file,
            mime: "application/pdf".into(),
            dest: "/sdcard/Download/Bndroid/field-notes.pdf".into(),
        });
        println!("示例 PDF 位于下载目录的 Bndroid 文件夹。");
    }
    Ok(items)
}
pub fn check_bill(package: &Package) -> Result<()> {
    ensure!(
        package.identity.package == "org.bndroid.bill"
            && package.identity.version == 2
            && package.parts.len() == 3
            && package.signers.as_slice() == [LOCAL_SIGNER],
        "分账演示的安装文件不匹配。"
    );
    Ok(())
}
pub fn postcard(sdk: &Sdk, repo: &Path, root: &Path) -> Result<PathBuf> {
    apps::build(&sdk.root, root, apps::App::Postcards)?;
    let path = root.join("Postcards.xapk");
    let mut zip = ZipWriter::new(fs::File::create_new(&path)?);
    let method = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("base.apk", method)?;
    zip.write_all(&fs::read(root.join("expansion.apk"))?)?;
    for (name, (stem, hash)) in OBB.into_iter().zip(WALLS) {
        let bytes = fs::read(wall(repo, stem))?;
        ensure!(digest(&bytes) == hash, "示例壁纸的摘要与明信片应用不符。");
        zip.start_file(format!("Android/obb/org.bndroid.expansion/{name}"), method)?;
        zip.write_all(&bytes)?;
    }
    zip.finish()?;
    Ok(path)
}
pub fn check_postcard(package: &Package) -> Result<()> {
    ensure!(
        package.identity.package == "org.bndroid.expansion"
            && package.identity.version == 3
            && package.identity.launch == "org.bndroid.expansion.Postcards"
            && package.signers.as_slice() == [LOCAL_SIGNER]
            && package.expansions.len() == 2
            && package
                .expansions
                .iter()
                .zip(OBB.into_iter().zip(WALLS))
                .all(|(item, (name, (_, hash)))| item.name == name && item.file.sha256 == hash),
        "明信片示例签名、入口或扩展文件不符。"
    );
    Ok(())
}

pub fn video(root: &Path) -> Result<PathBuf> {
    let clip = root.join("Afterglow.mp4");
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-n",
        "-f",
        "lavfi",
        "-i",
        concat!(
            "gradients=size=640x360:rate=24:duration=60:type=spiral:nb_colors=6:",
            "c0=0x100e3e:c1=0x394bdc:c2=0x45c3e9:c3=0xffbe94:c4=0xf04475:c5=0x230c52:",
            "x0=411:y0=97:x1=580:y1=270:speed=0.047:seed=516"
        ),
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=392:duration=60:sample_rate=48000",
        "-filter_complex",
        include_str!("afterglow.ffgraph").trim(),
        "-map",
        "[v]",
        "-map",
        "[a]",
        "-c:v",
        "libx264",
        "-threads",
        "4",
        "-preset",
        "veryfast",
        "-crf",
        "19",
        "-c:a",
        "aac",
        "-movflags",
        "+faststart",
    ])
    .arg(&clip);
    let output = crate::command::run(
        cmd,
        root,
        Stdio::null(),
        Duration::from_secs(120),
        || Ok(()),
    )
    .context("视频演示需要支持 drawtext 和 libx264 的 ffmpeg。")?
    .context("生成视频超时。")?;
    ensure!(
        output.status.success(),
        "无法生成短片，请确认 ffmpeg 支持 gradients、drawtext、AAC 和 libx264。"
    );
    Ok(clip)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_verified_sample_locations() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join(".bndroid/demos");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("other.apk"), b"other").unwrap();
        assert!(optional(dir.path()).unwrap().is_empty());
        std::os::unix::fs::symlink(d.join("other.apk"), CALC.path(dir.path())).unwrap();
        assert!(optional(dir.path()).is_err());
        let source: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/art-runtime/opencalc.json"
        ))
        .unwrap();
        assert_eq!(source["install_sha256"], CALC.hash);
        assert_eq!(source["package"], CALC.package);
    }
    use serde_json::Value;
    #[test]
    fn only_the_known_apks_can_drive_the_samples() {
        for pin in [READER, VIDEO, GALLERY, CALC, EDITOR] {
            let mut app = crate::phone::tests::package(pin.package);
            app.install_sha256 = pin.hash.into();
            app.signers = vec![pin.signer.into()];
            pin.verify(&app).unwrap();
            app.signers.push("0".repeat(64));
            assert!(pin.verify(&app).is_err());
            app.signers.pop();
            app.install_sha256 = "0".repeat(64);
            assert!(pin.verify(&app).is_err());
        }
    }
    #[test]
    fn the_pdf_copy_is_only_for_the_reader() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for reader in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let items = media(&repo, dir.path(), reader).unwrap();
            assert_eq!(items.len(), 2 + usize::from(reader));
            if reader {
                assert_eq!(items[2].dest, "/sdcard/Download/Bndroid/field-notes.pdf");
                assert_eq!(items[2].file.sha256, PDF);
            }
        }
    }
}
