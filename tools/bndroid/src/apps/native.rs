//! Build small no_std consumers of the Linux and Android process ABIs.
//! Rust emits one object, then the NDK driver supplies exactly the CRT,
//! libraries and page layout required by that specific kind of executable.
use super::{ndk, root, run};
use crate::digest;
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, PartialEq, Eq)]
enum Test {
    Linux,
    Static,
    Dynamic(Vec<&'static str>),
}
fn switch(value: &str, key: &str) -> Result<bool> {
    match value {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => bail!("{key} must be 0 or 1"),
    }
}
fn dynamic(eof: &str, threads: &str, mode: &str) -> Result<Test> {
    let mut features = Vec::new();
    if switch(eof, "BNDROID_DYNAMIC_FAULT_CHECK")? {
        features.push("eof-fault");
    }
    let name = match mode {
        "normal" => "threads",
        "leader-exit" => "leader-exit",
        "group-exit" => "group-exit",
        "worker-fault" => "worker-fault",
        _ => bail!("unknown BNDROID_THREAD_TEST_MODE"),
    };
    if switch(threads, "BNDROID_DYNAMIC_THREADS_CHECK")? {
        features.push(name);
    }
    Ok(Test::Dynamic(features))
}
fn setting(name: &str, default: &str) -> Result<String> {
    match env::var(name) {
        Ok(s) if !s.is_empty() => Ok(s),
        Ok(_) | Err(env::VarError::NotPresent) => Ok(default.to_owned()),
        _ => bail!("invalid {name}"),
    }
}

fn capture(cmd: &mut Command) -> Result<Vec<u8>> {
    let output = cmd.output()?;
    ensure!(
        output.status.success(),
        "{} failed: {}",
        cmd.get_program().to_string_lossy(),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

/// Use a private directory under the active session. Concurrent builds of
/// different modes must never pick up a stale object from the Cargo cache.
pub(super) fn link(
    command: &mut Command,
    dir: &Path,
    package: &str,
    features: &[&str],
    output: &Path,
    libs: &[&str],
) -> Result<()> {
    let tmp = tempfile::Builder::new()
        .prefix("rust-obj")
        .tempdir_in(dir)?;
    let object = tmp.path().join("guest.o");
    let mut emit = std::ffi::OsString::from("--emit=obj=");
    emit.push(&object);
    let repo = root().canonicalize()?;
    let mut cargo = Command::new("cargo");
    cargo
        .current_dir(&repo)
        .env("CARGO_TARGET_DIR", repo.join("target/ndk-objects"))
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .args([
            "rustc",
            "--locked",
            "--offline",
            "--manifest-path",
            "fixtures/Cargo.toml",
            "--target",
            "aarch64-linux-android",
            "--release",
            "--lib",
            "-p",
            package,
        ]);
    if !features.is_empty() {
        cargo.arg("--features").arg(features.join(","));
    }
    run(cargo
        .args(["--", "-Crelocation-model=pic", "-Cforce-unwind-tables=no"])
        .arg(emit))?;
    ensure!(object.is_file(), "missing Rust object for {package}");
    run(command.arg(&object).args(libs).arg("-o").arg(output))
}

struct Ndk {
    bin: PathBuf,
    toolchain: PathBuf,
    properties: PathBuf,
}
impl Ndk {
    fn locate(sdk: &Path) -> Result<Self> {
        let bin = ndk(sdk)?;
        ensure!(
            bin.join("aarch64-linux-android35-clang").is_file(),
            "Install NDK 27.1.12297006 or set BNDROID_NDK_ROOT"
        );
        let toolchain = bin.parent().context("missing toolchain")?.to_owned();
        let properties = toolchain
            .ancestors()
            .nth(4)
            .context("missing NDK")?
            .join("source.properties");
        Ok(Self {
            bin,
            toolchain,
            properties,
        })
    }
    fn driver(&self) -> Command {
        let mut command = Command::new(self.bin.join("aarch64-linux-android35-clang"));
        command.args([
            "-Wl,-z,max-page-size=4096",
            "-Wl,-z,separate-loadable-segments",
        ]);
        command
    }
    fn receipt(&self, out: &Path) -> Result<()> {
        let libs = self.toolchain.join("sysroot/usr/lib/aarch64-linux-android");
        let mut hashes = BTreeMap::new();
        for name in [
            "libc.a",
            "libm.a",
            "libdl.a",
            "35/crtbegin_static.o",
            "35/crtend_android.o",
        ] {
            hashes.insert(name, digest(&fs::read(libs.join(name))?));
        }
        let receipt = json!({
            "ndk":fs::read_to_string(&self.properties)?,
            "android_api":35,
            "link_mode":"static-unmodified-ndk-crt-libc",
            "input_sha256":hashes,
        });
        fs::write(
            out.join("build-receipt.json"),
            serde_json::to_string_pretty(&receipt)? + "\n",
        )?;
        Ok(())
    }
}

pub fn native_check(sdk: &Path, out: &Path, mode: &str) -> Result<()> {
    let check = match mode {
        "entry" => Test::Linux,
        "static" => Test::Static,
        "dynamic" => dynamic(
            &setting("BNDROID_DYNAMIC_FAULT_CHECK", "0")?,
            &setting("BNDROID_DYNAMIC_THREADS_CHECK", "0")?,
            &setting("BNDROID_THREAD_TEST_MODE", "normal")?,
        )?,
        _ => bail!("unknown native entry test"),
    };
    let ndk = Ndk::locate(sdk)?;
    let mut command = ndk.driver();
    let mut readelf = Command::new(ndk.bin.join("llvm-readelf"));
    readelf.args(["-h", "-l"]);
    if check == Test::Linux || check == Test::Static {
        command.args(["-static", "-Wl,--image-base=0x200000000"]);
    }
    let (name, elf) = match check {
        Test::Linux => {
            let path = out.join("linux-probe.elf");
            // The freestanding entry profile intentionally accepts no
            // PT_GNU_EH_FRAME. Keep the strict kernel loader unchanged.
            command.args([
                "-nostdlib",
                "-Wl,--no-eh-frame-hdr",
                "-Wl,--build-id=none",
                "-Wl,-e,_start",
            ]);
            link(&mut command, out, "linux-entry", &[], &path, &[])?;
            ("LINUX", path)
        }
        Test::Static => {
            let path = out.join("bionic-probe.elf");
            command
                .args(["-Wl,--strip-debug", "-Xlinker", "-Map", "-Xlinker"])
                .arg(out.join("link.map"));
            link(&mut command, out, "bionic-static", &[], &path, &[])?;
            ndk.receipt(out)?;
            ("BIONIC", path)
        }
        Test::Dynamic(features) => {
            let plugin = out.join("libbndroidplugin.so");
            link(
                ndk.driver()
                    .args(["-shared", "-Wl,-soname,libbndroidplugin.so"]),
                out,
                "bionic-plugin",
                &[],
                &plugin,
                &[],
            )?;
            let path = out.join("dynamic-probe");
            link(
                command.arg("-pie"),
                out,
                "bionic-dynamic",
                &features,
                &path,
                &["-ldl", "-lm"],
            )?;
            readelf.arg("-d");
            fs::copy(&ndk.properties, out.join("ndk.properties"))?;
            ("DYNAMIC", path)
        }
    };
    fs::write(out.join("elf.txt"), capture(readelf.arg(&elf))?)?;
    fs::write(
        out.join("compiler.txt"),
        capture(Command::new(ndk.bin.join("clang")).arg("--version"))?,
    )?;
    fs::write(
        out.join("rustc.txt"),
        capture(Command::new("rustc").current_dir(root()).arg("-vV"))?,
    )?;
    println!("{name}_PROBE_BUILD_OK elf={}", elf.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modes_are_closed_and_independent() {
        assert_eq!(dynamic("0", "0", "normal").unwrap(), Test::Dynamic(vec![]));
        assert_eq!(
            dynamic("1", "0", "normal").unwrap(),
            Test::Dynamic(vec!["eof-fault"])
        );
        for (mode, feature) in [
            ("normal", "threads"),
            ("leader-exit", "leader-exit"),
            ("group-exit", "group-exit"),
            ("worker-fault", "worker-fault"),
        ] {
            assert_eq!(
                dynamic("0", "1", mode).unwrap(),
                Test::Dynamic(vec![feature])
            );
        }
        assert!(dynamic("0", "1", "foo").is_err());
        assert!(dynamic("2", "0", "normal").is_err());
        assert!(dynamic("0", "true", "normal").is_err());
    }
}
