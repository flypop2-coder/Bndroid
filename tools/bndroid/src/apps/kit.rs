//! Private local signing for the optional Android application preview.
//! This module never runs ADB and never handles ROM or platform keys.
use super::{App, compile_app, root, run};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
};

pub(super) const PINNED: &[&str] = &[
    "org.bndroid.device",
    "com.miui.calculator",
    "com.miui.notes",
    "com.android.deskclock",
];
const ENV: &str = "BNDROID_LOCAL_APK_PASSWORD";
const ALIAS: &str = "bndroid";
const STORE: &str = "identity.p12";
const PASSWORD: &str = "key.pass";
pub(super) struct Signing {
    store: PathBuf,
    pass: String,
    certificate: String,
}

fn require_private(path: &Path, folder: bool) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        (if folder {
            meta.is_dir()
        } else {
            meta.is_file() && meta.nlink() == 1
        }) && meta.mode() & 0o077 == 0
            && meta.uid() == rustix::process::geteuid().as_raw(),
        "签名文件需要由当前用户单独持有，且不能使用链接或共享权限。"
    );
    Ok(())
}

impl Signing {
    fn load(parent: &Path) -> Result<Self> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
        require_private(parent, true)?;
        // Publish both files together. Never repair or replace partial credentials.
        let identity = parent.join("identity");
        if !identity.try_exists()? {
            let scratch = tempfile::Builder::new()
                .prefix(".key-")
                .tempdir_in(parent)?;
            fs::set_permissions(scratch.path(), fs::Permissions::from_mode(0o700))?;
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("无法创建签名凭据。"))?;
            let pass = crate::hex_digest(bytes);
            let mut secret = OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(scratch.path().join(PASSWORD))?;
            secret.write_all(pass.as_bytes())?;
            secret.sync_all()?;
            let store = scratch.path().join(STORE);
            run(Command::new("keytool")
                .env(ENV, &pass)
                .args([
                    "-genkeypair",
                    "-alias",
                    ALIAS,
                    "-dname",
                    "CN=Bndroid Local, O=Bndroid",
                    "-keyalg",
                    "RSA",
                    "-keysize",
                    "3072",
                    "-validity",
                    "9000",
                    "-storetype",
                    "PKCS12",
                    "-storepass:env",
                    ENV,
                    "-noprompt",
                    "-keystore",
                ])
                .arg(&store))?;
            fs::set_permissions(&store, fs::Permissions::from_mode(0o600))?;
            File::open(&store)?.sync_all()?;
            fs::rename(scratch.path(), &identity)
                .context("保存签名身份失败，请检查本机签名目录。")?;
        }
        require_private(&identity, true)?;
        let store = identity.join(STORE);
        require_private(&store, false)?;
        let password = identity.join(PASSWORD);
        require_private(&password, false)?;
        ensure!(fs::metadata(&password)?.len() == 64, "本地签名凭据损坏。");
        let pass = fs::read_to_string(password)?;
        ensure!(
            pass.bytes().all(|b| b.is_ascii_hexdigit()),
            "本地签名凭据损坏。"
        );
        let output = Command::new("keytool")
            .env(ENV, &pass)
            .args([
                "-exportcert",
                "-storetype",
                "PKCS12",
                "-alias",
                ALIAS,
                "-storepass:env",
                ENV,
                "-keystore",
            ])
            .arg(&store)
            .output()?;
        ensure!(
            output.status.success() && !output.stdout.is_empty(),
            "无法读取本机 APK 签名证书。"
        );
        let certificate = crate::digest(&output.stdout);
        let demo = root().join("fixtures/androidbox-resource-demo/test-only-apk-signing-cert.pem");
        let fixture = Command::new("openssl")
            .args(["x509", "-outform", "DER", "-in"])
            .arg(demo)
            .output()?;
        ensure!(
            fixture.status.success()
                && !fixture.stdout.is_empty()
                && crate::digest(&fixture.stdout) != certificate,
            "禁止使用公开测试证书签署手机体验包。"
        );
        Ok(Self {
            store,
            pass,
            certificate,
        })
    }

    pub(super) fn configure(&self, command: &mut Command) {
        command
            .env(ENV, &self.pass)
            .args([
                "--ks-type",
                "PKCS12",
                "--ks-key-alias",
                ALIAS,
                "--ks-pass",
                "env:BNDROID_LOCAL_APK_PASSWORD",
                "--ks",
            ])
            .arg(&self.store);
    }

    fn verify(&self, sdk: &Path, apk: &Path) -> Result<()> {
        let report = Command::new(sdk.join("build-tools/36.1.0/apksigner"))
            .args(["verify", "--verbose", "--print-certs"])
            .arg(apk)
            .output()?;
        ensure!(
            report.status.success()
                && crate::packages::signers::current(std::str::from_utf8(&report.stdout)?)?
                    == [self.certificate.as_str()],
            "手机体验包签名与本机证书不匹配。"
        );
        Ok(())
    }
}

pub fn device_kit() -> Result<()> {
    let sdk = crate::runtime::sdk_root()?;
    let output = root().canonicalize()?.join(".bndroid/device/chenfeng");
    fs::create_dir_all(&output)?;
    let staging = tempfile::Builder::new()
        .prefix(".build-")
        .tempdir_in(&output)?;
    let folder = staging.path();
    let key = Signing::load(&output.join(".signing"))?;
    let mut checksums = String::new();
    for (app, name, title) in [
        (App::HomePreview, "home", "Bndroid-Home.apk"),
        (App::Device, "device", "Bndroid-Device.apk"),
    ] {
        compile_app(&sdk, folder, app, Some(&key))?;
        let file = folder.join(title);
        fs::rename(folder.join(format!("{name}.apk")), &file)?;
        key.verify(&sdk, &file)?;
        checksums.push_str(&format!("{}  {title}\n", crate::digest(&fs::read(&file)?)));
    }
    fs::write(folder.join("SHA256SUMS"), &checksums)?;
    fs::write(
        folder.join("certificate.sha256"),
        format!("{}\n", key.certificate),
    )?;
    let destination = output.join(format!(
        "kit-{}",
        &crate::digest(checksums.as_bytes())[..16]
    ));
    if destination.try_exists()? {
        ensure!(destination.symlink_metadata()?.is_dir(), "输出目录不可用。");
        let mut count = 0;
        for entry in fs::read_dir(&destination)? {
            let file = entry?;
            ensure!(
                file.file_type()?.is_file()
                    && fs::read(file.path())? == fs::read(folder.join(file.file_name()))?,
                "已有同名体验包，文件内容发生变更。"
            );
            count += 1;
        }
        ensure!(count == 4, "已有体验包内容不完整。");
    } else {
        fs::rename(folder, &destination)?;
    }
    println!(
        "Android 15+ · arm64 · 本机签名 APK（未安装）\n{}\n签名证书 SHA-256  {}\n{checksums}",
        destination.display(),
        key.certificate
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_does_not_take_platform_roles_or_request_permissions() {
        let xml = include_str!("../../../../user/android-home/preview/AndroidManifest.xml");
        assert!(xml.contains("android.intent.category.LAUNCHER"));
        for forbidden in [
            "<service",
            "<uses-permission",
            "android.intent.category.HOME",
            "android.intent.category.DEFAULT",
        ] {
            assert!(!xml.contains(forbidden));
        }
        let apk = include_str!("../../../../user/android-device/AndroidManifest.xml");
        for forbidden in [
            "android.permission.INTERNET",
            "android.permission.READ_CONTACTS",
            "android.permission.READ_PHONE_STATE",
            "android.permission.READ_CALL_LOG",
            "ACCESS_BACKGROUND_LOCATION",
            "<service",
            "android.permission.MANAGE_EXTERNAL_STORAGE",
        ] {
            assert!(!apk.contains(forbidden));
        }
        assert_eq!(apk.matches("<uses-permission").count(), 5);
    }

    #[test]
    fn signer_rejects_nonprivate_or_linked_credentials() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let file = scratch.path().join("file");
        fs::write(&file, "unusable")?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
        assert!(require_private(&file, false).is_err());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
        require_private(&file, false)?;
        assert!(require_private(&file, true).is_err());
        let sym = scratch.path().join("sym");
        std::os::unix::fs::symlink(&file, &sym)?;
        assert!(require_private(&sym, false).is_err());
        fs::hard_link(&file, scratch.path().join("linked"))?;
        assert!(require_private(&file, false).is_err());
        Ok(())
    }
}
