//! Counter exercises an ordinary Java application and, optionally, the
//! Android NDK ABI. Keep its split ABI library out of the base APK.
use super::{Counter, Library, assemble, compile, files, root, run, sign};
use anyhow::{Context, Result, bail, ensure};
use quick_xml::{Reader, events::Event};
use std::{fs, path::Path, process::Command};

fn version(manifest: &[u8]) -> Result<u32> {
    let mut reader = Reader::from_reader(manifest);
    loop {
        match reader.read_event()? {
            Event::Start(start) if start.name().as_ref() == b"manifest" => {
                let attribute = start
                    .try_get_attribute("android:versionCode")?
                    .context("missing versionCode")?;
                let value = std::str::from_utf8(&attribute.value)?.parse::<u32>()?;
                ensure!(
                    (1..=i32::MAX as u32).contains(&value),
                    "invalid versionCode"
                );
                return Ok(value);
            }
            Event::Decl(_) | Event::Comment(_) | Event::Text(_) => {}
            _ => bail!("invalid counter manifest"),
        }
    }
}
fn native(sdk: &Path, dir: &Path, mode: Counter) -> Result<Option<Vec<u8>>> {
    if mode == Counter::Java {
        return Ok(None);
    }
    let path = dir.join("libcounter.so");
    let compiler = super::ndk(sdk)?.join("aarch64-linux-android28-clang");
    run(Command::new(compiler)
        .arg(format!(
            "-DBNDROID_CRASH_PROBE={}",
            u8::from(mode == Counter::CrashProbe)
        ))
        .args([
            "-O2",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-fPIC",
            "-shared",
            "-Wl,-z,relro,-z,now,-z,noexecstack",
            "-Wl,-z,max-page-size=16384,-z,separate-loadable-segments,-soname,libcounter.so",
        ])
        .arg(root().join("fixtures/art-runtime/app/native/counter.c"))
        .args(["-landroid", "-ldl", "-o"])
        .arg(&path))?;
    Ok(Some(fs::read(path)?))
}
pub fn build(sdk: &Path, out: &Path, mode: Counter) -> Result<()> {
    let tools = sdk.join("build-tools/36.1.0");
    let android = sdk.join("platforms/android-36/android.jar");
    let source = root().join("fixtures/art-runtime/app");
    let temp = tempfile::Builder::new().prefix("counter").tempdir_in(out)?;
    let dir = temp.path();
    let generated = dir.join("generated");
    let resources = dir.join("res.zip");
    let unsigned = dir.join("unsigned.apk");
    let manifest = source.join("AndroidManifest.xml");
    let split = mode == Counter::Split;
    let version = version(&fs::read(&manifest)?)?;
    let aapt = tools.join("aapt2");
    fs::create_dir(&generated)?;
    run(Command::new(&aapt)
        .args(["compile", "--dir"])
        .arg(source.join("res"))
        .arg("-o")
        .arg(&resources))?;
    let mut link = Command::new(&aapt);
    link.args(["link", "-o"])
        .arg(&unsigned)
        .arg("--manifest")
        .arg(&manifest)
        .arg("--java")
        .arg(&generated)
        .arg("-I")
        .arg(&android)
        .arg("-A")
        .arg(source.join("assets"))
        .arg(&resources);
    if split {
        let config = dir.join("config.zip");
        run(Command::new(&aapt)
            .args(["compile", "--dir"])
            .arg(source.join("split/res"))
            .arg("-o")
            .arg(&config))?;
        link.arg(config);
        for (label, qualifier) in [("en", "en"), ("density", "xhdpi")] {
            let mut option = dir.join(format!("{label}.apk")).into_os_string();
            option.push(":");
            option.push(qualifier);
            link.arg("--split").arg(option);
        }
    }
    run(&mut link)?;
    let config = generated.join("BuildConfig.java");
    fs::write(
        &config,
        format!(
            "package org.bndroid.counter; final class BuildConfig {{ static final long VERSION_CODE = {version}L; static final boolean SPLIT = {split}; }}\n"
        ),
    )?;
    let mut sources = files(&source, "java")?;
    let variant = if mode == Counter::Java {
        "java"
    } else {
        "native"
    };
    sources.extend([
        config,
        source.join(variant).join("CounterMath.java"),
        generated.join("org/bndroid/counter/R.java"),
    ]);
    let dex = compile(sdk, dir, "counter", "28", &sources)?;
    let native = native(sdk, dir, mode)?;
    let lib = native.as_deref().map(Library::Counter);
    assemble(
        &unsigned,
        &dir.join("assembled.apk"),
        Some(&dex),
        if split { None } else { lib },
        false,
    )?;
    if !split {
        return sign(&tools, dir, &out.join("counter.apk"));
    }
    let output = out.join("split-counter");
    fs::create_dir(&output)?;
    sign(&tools, dir, &output.join("base.apk"))?;
    let abi = dir.join("abi.apk");
    run(Command::new(&aapt)
        .args(["link", "-o"])
        .arg(&abi)
        .arg("-I")
        .arg(&android)
        .arg("--version-code")
        .arg(version.to_string())
        .arg("--manifest")
        .arg(source.join("split/AndroidManifest.xml")))?;
    for name in ["en", "density", "abi"] {
        let work = dir.join(name);
        fs::create_dir(&work)?;
        assemble(
            &dir.join(format!("{name}.apk")),
            &work.join("assembled.apk"),
            None,
            if name == "abi" { lib } else { None },
            false,
        )?;
        sign(&tools, &work, &output.join(format!("{name}.apk")))?;
    }
    println!("SPLIT_COUNTER_DIR={}", output.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_comes_from_the_manifest() {
        assert!(
            version(include_bytes!(
                "../../../../fixtures/art-runtime/app/AndroidManifest.xml"
            ))
            .is_ok()
        );
        for data in [
            "<root/>",
            "<manifest>",
            "<manifest android:versionCode=\"0\">",
            "<manifest android:versionCode=\"-1\">",
        ] {
            assert!(version(data.as_bytes()).is_err())
        }
    }
}
