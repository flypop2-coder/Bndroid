//! Build the project-owned Android packages. Android's own tools
//! handle resource compilation, DEX, alignment and signing. The guest uses
//! the same immutable Rust library as the SDK Home APK.
use anyhow::{Result, ensure};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
mod abi;
mod bill;
mod counter;
mod guest;
mod kit;
mod native;
pub use kit::device_kit;
mod relay;
mod selection;
pub use abi::checks;
pub use bill::bill;
pub use guest::{application, permissions};
pub use native::native_check;
pub use relay::relay_material;
pub use selection::{Counter, Fixture, Notes};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const SHARED: &[&str] = &[
    "Handset",
    "AppSearch",
    "DeskTools",
    "ToolArtwork",
    "Appearance",
    "Glass",
    "ControlGlyphs",
    "WidgetFace",
    "DeskIcons",
    "PreviewLanguage",
    "CompositionBar",
    "TouchKeyboard",
    "TouchKeys",
    "Pinyin",
    "PinyinData",
    "Kana",
    "Hangul",
];
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn run(command: &mut Command) -> Result<()> {
    let status = command.stdin(Stdio::null()).status()?;
    ensure!(
        status.success(),
        "{} failed ({status})",
        command.get_program().to_string_lossy()
    );
    Ok(())
}
fn files(dir: &Path, ext: &str) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|e| e == ext) {
            out.push(entry.path())
        }
    }
    out.sort();
    ensure!(!out.is_empty(), "No {ext} inputs");
    Ok(out)
}

fn handset(sdk: &Path, preview: bool) -> Result<Vec<u8>> {
    let repo = root().canonicalize()?;
    let target = repo.join("target/android-runtime");
    // Only the guest SurfaceView adapter needs libandroid. Home and
    // Hardware stay self-contained and can be built with just the SDK.
    let flags = "-C linker-flavor=ld.lld -C link-arg=-z -C link-arg=max-page-size=16384 -C link-arg=-z -C link-arg=separate-loadable-segments -C link-arg=--no-undefined -C link-arg=-soname -C link-arg=libbndrdesk.so";
    let mut command = Command::new("cargo");
    command.env_remove("CARGO_ENCODED_RUSTFLAGS");
    if preview {
        let libs = ndk(sdk)?.join("../sysroot/usr/lib/aarch64-linux-android/35");
        command.env(
            "CARGO_ENCODED_RUSTFLAGS",
            format!(
                "{}\x1f-Lnative={}",
                flags.replace(' ', "\x1f"),
                libs.display()
            ),
        );
    }
    run(command
        .current_dir(&repo)
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", "rust-lld")
        .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS", flags)
        .env_remove("RUSTFLAGS")
        .args([
            "build",
            "--manifest-path",
            "user/android-runtime/Cargo.toml",
            "--release",
            "--locked",
            "--package",
            "bndroid-handset",
            "--target",
            "aarch64-linux-android",
        ])
        .args(preview.then_some("--features=preview-window")))?;
    Ok(fs::read(target.join(
        "aarch64-linux-android/release/libbndroid_handset.so",
    ))?)
}
#[derive(Clone, Copy)]
enum Library<'a> {
    Handset(&'a [u8]),
    Counter(&'a [u8]),
    Managed(&'a [u8]),
}
fn assemble(
    resources: &Path,
    file: &Path,
    dex: Option<&Path>,
    library: Option<Library<'_>>,
    expanded: bool,
) -> Result<()> {
    // Recreate both local and central headers together. Editing only the
    // central directory of the aapt2 zip can leave inconsistent versions.
    let mut input = ZipArchive::new(fs::File::open(resources)?)?;
    let mut zip = ZipWriter::new(fs::File::create_new(file)?);
    for i in 0..input.len() {
        zip.raw_copy_file(input.by_index(i)?)?;
    }
    let method = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    if let Some(dex) = dex {
        zip.start_file("classes.dex", method)?;
        zip.write_all(&fs::read(dex.join("classes.dex"))?)?;
    }
    if expanded {
        zip.start_file("assets/expanded.bin", method)?;
        let block = vec![0; 1024 * 1024];
        for _ in 0..56 {
            zip.write_all(&block)?
        }
    }
    if let Some(lib) = library {
        let (path, bytes) = match lib {
            Library::Handset(data) => ("lib/arm64-v8a/libbndrdesk.so", data),
            Library::Counter(data) => ("lib/arm64-v8a/libcounter.so", data),
            Library::Managed(data) => ("lib/arm64-v8a/libbndroidjni.so", data),
        };
        zip.start_file(path, method)?;
        zip.write_all(bytes)?;
    }
    zip.finish()?;
    Ok(())
}

/// Only declared Android applications can enter the SDK build pipeline.
#[derive(Clone, Copy)]
pub enum App<'a> {
    GuestNotes(Notes),
    Relay,
    Address,
    Navigation { single_task: bool },
    Home(Option<&'a [String]>),
    HomePreview,
    Device,
    Transfer,
    Preview(&'a str),
    Notes,
    Postcards,
}
pub fn build(sdk: &Path, out: &Path, app: App<'_>) -> Result<()> {
    compile_app(sdk, out, app, None)
}

fn compile_app(sdk: &Path, out: &Path, app: App<'_>, signing: Option<&kit::Signing>) -> Result<()> {
    let (name, package, names) = match app {
        App::Home(names) => ("home", None, names),
        App::HomePreview => ("home", None, Some(&[] as &[String])),
        App::Device => ("device", None, None),
        App::Transfer => ("transfer", None, None),
        App::Notes | App::GuestNotes(_) => ("notes", None, None),
        App::Relay => ("relay", None, None),
        App::Address => ("address", None, None),
        App::Navigation { .. } => ("navigation", None, None),
        App::Postcards => ("expansion", None, None),
        App::Preview(target) => {
            ensure!(crate::packages::valid_package(target), "Invalid target");
            ("preview", Some(target), None)
        }
    };
    let repo = root();
    let source = if !matches!(name, "home" | "transfer" | "preview" | "device") {
        repo.join("fixtures/art-runtime").join(name)
    } else {
        repo.join(format!("user/android-{name}"))
    };
    let shared = repo.join("user/android-preview");
    let tools = sdk.join("build-tools/36.1.0");
    let android = sdk.join("platforms/android-36/android.jar");
    let work = tempfile::Builder::new().prefix(name).tempdir_in(out)?;
    let dir = work.path();
    let generated = dir.join("generated");
    fs::create_dir(&generated)?;
    let unsigned = dir.join("unsigned.apk");
    let res = dir.join("res.zip");
    let original = if matches!(app, App::HomePreview) {
        source.join("preview/AndroidManifest.xml")
    } else {
        source.join("AndroidManifest.xml")
    };
    let manifest = if matches!(app, App::Navigation { single_task: true }) {
        let xml = fs::read_to_string(&original)?;
        let anchor = r#"android:name=".Library""#;
        ensure!(
            xml.matches(anchor).count() == 1,
            "Ambiguous navigation entry"
        );
        let path = dir.join("AndroidManifest.xml");
        fs::write(
            &path,
            xml.replace(
                anchor,
                &format!(r#"{anchor} android:launchMode="singleTask""#),
            ),
        )?;
        path
    } else if matches!(app, App::Notes) {
        // The SDK Home and Notes APKs share only the current save receipt.
        // Never register the provider in the AndroidBox notebook.
        let xml = fs::read_to_string(&original)?;
        let permission = r#"<queries><package android:name="org.bndroid.home"/></queries>
    <permission android:name="org.bndroid.notes.permission.STATUS" android:protectionLevel="signature"/>"#;
        let provider = r#"<provider android:name=".SaveStatus" android:authorities="org.bndroid.notes.status"
            android:exported="true" android:permission="org.bndroid.notes.permission.STATUS"/>"#;
        ensure!(
            xml.matches("<application ").count() == 1 && xml.matches("</application>").count() == 1,
            "ambiguous Notes declaration"
        );
        let path = dir.join("AndroidManifest.xml");
        fs::write(
            &path,
            xml.replace("<application ", &format!("{permission}\n    <application "))
                .replace(
                    "</application>",
                    &format!("    {provider}\n    </application>"),
                ),
        )?;
        path
    } else {
        original
    };
    let mut link = Command::new(tools.join("aapt2"));
    link.args(["link", "-o"])
        .arg(&unsigned)
        .arg("--manifest")
        .arg(manifest)
        .arg("-I")
        .arg(&android);
    if matches!(name, "home" | "preview") {
        link.arg("-A").arg(shared.join("assets"));
    }
    if let Some(package) = package {
        link.arg("--rename-instrumentation-target-package")
            .arg(package);
    } else {
        run(Command::new(tools.join("aapt2"))
            .args(["compile", "--dir"])
            .arg(source.join("res"))
            .arg("-o")
            .arg(&res))?;
        if !matches!(name, "preview" | "home") {
            link.arg("--java").arg(&generated);
        }
        link.arg(res);
        if name == "relay" {
            relay_material(out)?;
            link.arg(guest::relay_resources(&tools, out, dir)?);
        }
    }
    run(&mut link)?;
    let mut sources = files(&source, "java")?;
    if name == "home" {
        let pinned = if let Some(names) = names {
            ensure!(
                names.iter().all(|n| crate::packages::valid_package(n)),
                "Invalid launcher package"
            );
            let list = if matches!(app, App::HomePreview) {
                kit::PINNED
                    .iter()
                    .map(|p| format!("{p:?}"))
                    .collect::<Vec<_>>()
            } else {
                names.iter().map(|name| format!("{name:?}")).collect()
            }
            .join(", ");
            let file = generated.join("Installed.java");
            fs::write(
                &file,
                format!(
                    "package org.bndroid.preview; final class Installed {{static final String[] PINNED = {{{list}}};}}\n"
                ),
            )?;
            file
        } else {
            out.join("Installed.java")
        };
        sources.push(pinned);
        sources.extend(
            SHARED
                .iter()
                .map(|name| shared.join(format!("{name}.java"))),
        )
    } else if !matches!(name, "preview" | "home") {
        sources.push(generated.join(format!("org/bndroid/{name}/R.java")));
        if name == "notes" {
            if matches!(app, App::Notes) {
                sources.push(source.join("sdk/SaveStatus.java"));
            }
            let config = generated.join("BuildConfig.java");
            let flags = if let App::GuestNotes(flags) = app {
                flags
            } else {
                Notes::SDK
            };
            fs::write(&config, flags.source())?;
            sources.push(config);
        }
    }
    let api = match name {
        "notes" => "28",
        "home" | "device" => "31",
        "expansion" | "relay" | "address" | "navigation" => "30",
        _ => "35",
    };
    let code_package = if name == "home" { "preview" } else { name };
    let dex = compile(sdk, dir, code_package, api, &sources)?;
    let rust = matches!(name, "home" | "preview" | "device")
        .then(|| handset(sdk, name == "preview"))
        .transpose()?;
    let assembled = dir.join("assembled.apk");
    assemble(
        &unsigned,
        &assembled,
        Some(&dex),
        rust.as_deref().map(Library::Handset),
        false,
    )?;
    sign_apk(&tools, dir, &out.join(format!("{name}.apk")), &[], signing)
}
fn compile(
    sdk: &Path,
    dir: &Path,
    package: &str,
    api: &str,
    sources: &[PathBuf],
) -> Result<PathBuf> {
    let android = sdk.join("platforms/android-36/android.jar");
    let classes = dir.join("classes");
    let dex = dir.join("dex");
    fs::create_dir(&classes)?;
    fs::create_dir(&dex)?;
    run(Command::new("javac")
        .args([
            "--release",
            "8",
            "-encoding",
            "UTF-8",
            "-Xlint:-options",
            "-classpath",
        ])
        .arg(&android)
        .arg("-d")
        .arg(&classes)
        .args(sources))?;
    let bytecode = classes.join("org/bndroid").join(package);
    run(Command::new(sdk.join("build-tools/36.1.0/d8"))
        .args(["--min-api", api, "--lib"])
        .arg(android)
        .arg("--output")
        .arg(&dex)
        .args(files(&bytecode, "class")?))?;
    Ok(dex)
}
pub(crate) fn ndk(sdk: &Path) -> Result<PathBuf> {
    let tag = match std::env::consts::OS {
        "macos" => "darwin-x86_64",
        "linux" => "linux-x86_64",
        _ => anyhow::bail!("unsupported NDK host"),
    };
    let base = std::env::var_os("BNDROID_NDK_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| sdk.join("ndk/27.1.12297006"));
    Ok(std::path::absolute(base)?
        .join("toolchains/llvm/prebuilt")
        .join(tag)
        .join("bin"))
}
fn sign(tools: &Path, dir: &Path, destination: &Path) -> Result<()> {
    sign_with(tools, dir, destination, &[])
}
fn sign_with(tools: &Path, dir: &Path, destination: &Path, options: &[&str]) -> Result<()> {
    sign_apk(tools, dir, destination, options, None)
}
fn sign_apk(
    tools: &Path,
    dir: &Path,
    destination: &Path,
    options: &[&str],
    signing: Option<&kit::Signing>,
) -> Result<()> {
    let repo = root();
    let assembled = dir.join("assembled.apk");
    let aligned = dir.join("aligned.apk");
    run(Command::new(tools.join("zipalign"))
        .args(["-P", "16", "-f", "4"])
        .arg(&assembled)
        .arg(&aligned))?;
    let signed = dir.join("signed.apk");
    let mut signer = Command::new(tools.join("apksigner"));
    signer.arg("sign");
    if let Some(local) = signing {
        local.configure(&mut signer);
    } else {
        let keys = repo.join("fixtures/androidbox-resource-demo");
        signer
            .arg("--key")
            .arg(keys.join("test-only-apk-signing-key.pk8"))
            .arg("--cert")
            .arg(keys.join("test-only-apk-signing-cert.pem"));
    }
    run(signer
        .args(options)
        .args(["--v4-signing-enabled", "false", "--out"])
        .arg(&signed)
        .arg(aligned))?;
    run(Command::new(tools.join("zipalign"))
        .args(["-c", "-P", "16", "4"])
        .arg(&signed))?;
    run(Command::new(tools.join("apksigner"))
        .arg("verify")
        .arg(&signed))?;
    fs::rename(signed, destination)?;
    Ok(())
}
