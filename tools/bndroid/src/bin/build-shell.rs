//! Build the three project-owned Android UI packages. Android's own tools
//! handle resource compilation, DEX, alignment and signing. The guest uses
//! the same immutable Rust library as the SDK Home APK.
#![forbid(unsafe_code)]
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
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
fn sdk() -> Result<PathBuf> {
    if let Some(path) = env::var_os("ANDROID_SDK_ROOT")
        .or_else(|| env::var_os("ANDROID_HOME"))
        .filter(|v| !v.is_empty())
    {
        return Ok(path.into());
    }
    Ok(PathBuf::from(env::var_os("HOME").context("Missing HOME")?).join("Library/Android/sdk"))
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
fn assemble(resources: &Path, file: &Path, dex: &Path, library: Option<&[u8]>) -> Result<()> {
    // Recreate both local and central headers together. Editing only the
    // central directory of the aapt2 zip can leave inconsistent versions.
    let mut input = ZipArchive::new(fs::File::open(resources)?)?;
    let mut zip = ZipWriter::new(fs::File::create_new(file)?);
    for i in 0..input.len() {
        zip.raw_copy_file(input.by_index(i)?)?;
    }
    let method = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("classes.dex", method)?;
    zip.write_all(&fs::read(dex.join("classes.dex"))?)?;
    if let Some(bytes) = library {
        zip.start_file("lib/arm64-v8a/libbndrdesk.so", method)?;
        zip.write_all(bytes)?;
    }
    zip.finish()?;
    Ok(())
}

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let (name, package) = match args.as_slice() {
        [kind] if kind == "--android-transfer" => ("transfer", None),
        [kind] if kind == "--android-home" => ("home", None),
        [kind, target] if kind == "--preview" && bndroid_tools::packages::valid_package(target) => {
            ("preview", Some(target))
        }
        _ => bail!("Expected --android-home, --android-transfer or --preview PACKAGE"),
    };
    let repo = root();
    let source = repo.join(format!("user/android-{name}"));
    let shared = repo.join("user/android-preview");
    let out =
        PathBuf::from(env::var_os("BNDROID_ART_PROBE_DIR").context("Missing session directory")?)
            .canonicalize()?;
    let sdk = sdk()?;
    let tools = sdk.join("build-tools/36.1.0");
    let android = sdk.join("platforms/android-36/android.jar");
    let work = tempfile::Builder::new().prefix(name).tempdir_in(&out)?;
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
    if name != "transfer" {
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
        if name == "transfer" {
            link.arg("--java").arg(&generated);
        }
        link.arg(res);
    }
    run(&mut link)?;
    let mut sources = files(&source, "java")?;
    if name == "home" {
        sources.push(out.join("Installed.java"));
        sources.extend(
            SHARED
                .iter()
                .map(|name| shared.join(format!("{name}.java"))),
        )
    } else if name == "transfer" {
        sources.push(generated.join("org/bndroid/transfer/R.java"));
    }
    run(Command::new("javac")
        .args(["--release", "8", "-encoding", "UTF-8", "-classpath"])
        .arg(&android)
        .arg("-d")
        .arg(&classes)
        .args(sources))?;
    let bytecode = classes.join(if name == "transfer" {
        "org/bndroid/transfer"
    } else {
        "org/bndroid/preview"
    });
    run(Command::new(tools.join("d8"))
        .args(["--min-api", "35", "--lib"])
        .arg(android)
        .arg("--output")
        .arg(&dex)
        .args(files(&bytecode, "class")?))?;
    let rust = if name == "transfer" {
        None
    } else {
        Some(handset()?)
    };
    let assembled = dir.join("assembled.apk");
    assemble(&unsigned, &assembled, &dex, rust.as_deref())?;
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
    fs::rename(signed, out.join(format!("{name}.apk")))?;
    Ok(())
}
