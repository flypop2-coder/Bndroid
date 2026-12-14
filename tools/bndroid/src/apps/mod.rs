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
mod bill;
pub use bill::bill;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const SHARED: &[&str] = &[
    "Handset",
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

fn handset() -> Result<Vec<u8>> {
    let repo = root().canonicalize()?;
    let target = repo.join("target/android-runtime");
    // This no_std, allocation-free cdylib has no NDK symbols. rust-lld
    // suffices on SDK-only installs. Keep 16 KiB LOAD alignment in both APKs.
    let flags = "-C linker-flavor=ld.lld -C link-arg=-z -C link-arg=max-page-size=16384 -C link-arg=-z -C link-arg=separate-loadable-segments -C link-arg=--no-undefined -C link-arg=-soname -C link-arg=libbndrdesk.so";
    run(Command::new("cargo")
        .current_dir(&repo)
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", "rust-lld")
        .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS", flags)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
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
        ]))?;
    Ok(fs::read(target.join(
        "aarch64-linux-android/release/libbndroid_handset.so",
    ))?)
}
fn assemble(
    resources: &Path,
    file: &Path,
    dex: Option<&Path>,
    library: Option<&[u8]>,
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
    if let Some(bytes) = library {
        zip.start_file("lib/arm64-v8a/libbndrdesk.so", method)?;
        zip.write_all(bytes)?;
    }
    zip.finish()?;
    Ok(())
}

/// Only declared Android applications can enter the SDK build pipeline.
pub enum App<'a> {
    Home(Option<&'a [String]>),
    Transfer,
    Preview(&'a str),
    Notes,
    Postcards,
}
pub fn build(sdk: &Path, out: &Path, app: App<'_>) -> Result<()> {
    let (name, package, names) = match app {
        App::Home(names) => ("home", None, names),
        App::Transfer => ("transfer", None, None),
        App::Notes => ("notes", None, None),
        App::Postcards => ("expansion", None, None),
        App::Preview(target) => {
            ensure!(crate::packages::valid_package(target), "Invalid target");
            ("preview", Some(target), None)
        }
    };
    let repo = root();
    let source = if matches!(name, "notes" | "expansion") {
        repo.join("fixtures/art-runtime").join(name)
    } else {
        repo.join(format!("user/android-{name}"))
    };
    let shared = repo.join("user/android-preview");
    let tools = sdk.join("build-tools/36.1.0");
    let android = sdk.join("platforms/android-36/android.jar");
    let work = tempfile::Builder::new().prefix(name).tempdir_in(out)?;
    let dir = work.path();
    let classes = dir.join("classes");
    let dex = dir.join("dex");
    let generated = dir.join("generated");
    for path in [&classes, &dex, &generated] {
        fs::create_dir(path)?
    }
    let unsigned = dir.join("unsigned.apk");
    let res = dir.join("res.zip");
    let mut link = Command::new(tools.join("aapt2"));
    link.args(["link", "-o"])
        .arg(&unsigned)
        .arg("--manifest")
        .arg(source.join("AndroidManifest.xml"))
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
        if matches!(name, "transfer" | "notes" | "expansion") {
            link.arg("--java").arg(&generated);
        }
        link.arg(res);
    }
    run(&mut link)?;
    let mut sources = files(&source, "java")?;
    if name == "home" {
        let pinned = if let Some(names) = names {
            ensure!(
                names.iter().all(|n| crate::packages::valid_package(n)),
                "Invalid launcher package"
            );
            let list = names
                .iter()
                .map(|name| format!("{name:?}"))
                .collect::<Vec<_>>()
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
    } else if matches!(name, "transfer" | "notes" | "expansion") {
        sources.push(generated.join(format!("org/bndroid/{name}/R.java")));
        if name == "notes" {
            let config = generated.join("BuildConfig.java");
            fs::write(
                &config,
                concat!(
                    "package org.bndroid.notes; final class BuildConfig { ",
                    "static final boolean CAPTURE = false, PERSISTENT = false, INBOX_CHECK = false, ",
                    "PICKER = true, PICKER_CHECK = false, NOTICES = false, SDK_DEVICE = true; }\n"
                ),
            )?;
            sources.push(config);
        }
    }
    run(Command::new("javac")
        .args(["--release", "8", "-encoding", "UTF-8", "-classpath"])
        .arg(&android)
        .arg("-d")
        .arg(&classes)
        .args(sources))?;
    let bytecode = classes.join(format!(
        "org/bndroid/{}",
        if name == "home" { "preview" } else { name }
    ));
    let api = match name {
        "notes" => "28",
        "expansion" => "30",
        _ => "35",
    };
    run(Command::new(tools.join("d8"))
        .args(["--min-api", api, "--lib"])
        .arg(android)
        .arg("--output")
        .arg(&dex)
        .args(files(&bytecode, "class")?))?;
    let rust = matches!(name, "home" | "preview")
        .then(handset)
        .transpose()?;
    let assembled = dir.join("assembled.apk");
    assemble(&unsigned, &assembled, Some(&dex), rust.as_deref(), false)?;
    sign(&tools, dir, &out.join(format!("{name}.apk")))
}
fn sign(tools: &Path, dir: &Path, destination: &Path) -> Result<()> {
    let repo = root();
    let assembled = dir.join("assembled.apk");
    let aligned = dir.join("aligned.apk");
    run(Command::new(tools.join("zipalign"))
        .args(["-P", "16", "-f", "4"])
        .arg(&assembled)
        .arg(&aligned))?;
    let signed = dir.join("signed.apk");
    let keys = repo.join("fixtures/androidbox-resource-demo");
    run(Command::new(tools.join("apksigner"))
        .args(["sign", "--key"])
        .arg(keys.join("test-only-apk-signing-key.pk8"))
        .arg("--cert")
        .arg(keys.join("test-only-apk-signing-cert.pem"))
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
