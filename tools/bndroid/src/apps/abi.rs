//! Build only the executables used by the requested ART workload.
//! These are consumers of the Android ABI and never run as product services.
use super::{Library, assemble, files, root, run, sign_with};
use crate::runtime;
use anyhow::{Result, bail, ensure};
use std::{fs, path::Path, process::Command};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    Basic,
    Framework,
    Properties,
    Managed,
    Memory,
    Signals,
    Binder,
    Poll,
    Memfd,
    Launch,
    Service,
    Client,
    Thread,
    Application,
}
impl Work {
    fn parse(mode: &str) -> Result<Self> {
        Ok(match mode {
            "java" | "help" => Self::Basic,
            "framework" | "framework-help" => Self::Framework,
            "managed" => Self::Managed,
            "properties" => Self::Properties,
            "memory" => Self::Memory,
            "memfd" => Self::Memfd,
            "signals" | "signal-bad-frame" | "signal-bad-pc" | "signal-bad-fp"
            | "signal-default" | "signal-guard" => Self::Signals,
            "binder" => Self::Binder,
            "poll" => Self::Poll,
            "framework-identities" | "framework-services" => Self::Launch,
            "framework-bridge" => Self::Service,
            "framework-client" => Self::Client,
            "framework-activitythread" => Self::Thread,
            "framework-apk" => Self::Application,
            _ => bail!("unsupported ART check {mode}"),
        })
    }
}

/// Java workloads exercise ART itself, including managed threads and GC.
/// Use a clean classes directory for each variant so a previous compiler
/// output cannot silently enter another DEX file.
fn dex(sdk: &Path, out: &Path, name: &str, sources: &[&str], framework: bool) -> Result<()> {
    let scratch = tempfile::tempdir_in(out)?;
    let dir = scratch.path();
    let classes = dir.join("classes");
    let android = sdk.join("platforms/android-36/android.jar");
    let fixture = root().join("fixtures/art-runtime");
    fs::create_dir(&classes)?;
    let mut javac = Command::new("javac");
    javac.args(["--release", "8", "-Xlint:-options", "-encoding", "UTF-8"]);
    if framework {
        javac.arg("-classpath").arg(&android);
    }
    run(javac
        .arg("-d")
        .arg(&classes)
        .args(sources.iter().map(|s| fixture.join(s))))?;
    let mut d8 = Command::new(sdk.join("build-tools/36.1.0/d8"));
    d8.args(["--min-api", "35"]);
    if framework {
        d8.arg("--lib").arg(&android);
    }
    d8.arg("--output").arg(dir).args(files(&classes, "class")?);
    let bridge = classes.join("org/bndroid/runtime");
    if bridge.exists() {
        d8.args(files(&bridge, "class")?);
    }
    run(&mut d8)?;
    fs::rename(dir.join("classes.dex"), out.join(name))?;
    Ok(())
}

fn managed(sdk: &Path, out: &Path) -> Result<()> {
    dex(sdk, out, "managed.dex", &["ManagedMain.java"], false)?;
    runtime::probe(sdk, out, "libbndroidjni.so")?;
    let tools = sdk.join("build-tools/36.1.0");
    let tmp = tempfile::tempdir_in(out)?;
    let dir = tmp.path();
    let resources = dir.join("resources.apk");
    run(Command::new(tools.join("aapt2"))
        .args(["link", "-o"])
        .arg(&resources)
        .arg("--manifest")
        .arg(root().join("fixtures/art-runtime/AndroidManifest.xml"))
        .arg("-I")
        .arg(sdk.join("platforms/android-36/android.jar")))?;
    let library = fs::read(out.join("libbndroidjni.so"))?;
    fs::copy(out.join("managed.dex"), dir.join("classes.dex"))?;
    assemble(
        &resources,
        &dir.join("assembled.apk"),
        Some(dir),
        Some(Library::Managed(&library)),
        false,
    )?;
    let apk = out.join("managed.apk");
    sign_with(
        &tools,
        dir,
        &apk,
        &[
            "--v1-signing-enabled",
            "false",
            "--v2-signing-enabled",
            "true",
            "--v3-signing-enabled",
            "false",
            "--min-sdk-version",
            "35",
        ],
    )?;
    let proof = Command::new(tools.join("apksigner"))
        .args(["verify", "--verbose", "--print-certs"])
        .arg(&apk)
        .output()?;
    ensure!(
        proof.status.success()
            && String::from_utf8_lossy(&proof.stdout)
                .lines()
                .any(|l| l.starts_with("Verified using v2 scheme") && l.ends_with(": true")),
        "missing APK v2 receipt"
    );
    fs::write(out.join("apk-signature.txt"), proof.stdout)?;
    run(Command::new(tools.join("aapt2"))
        .args(["dump", "badging"])
        .arg(apk)
        .stdout(fs::File::create(out.join("apk-badging.txt"))?))
}

pub fn checks(sdk: &Path, out: &Path, mode: &str) -> Result<()> {
    use Work::*;
    let work = Work::parse(mode)?;
    if matches!(work, Thread | Application) {
        return runtime::framework(sdk, out, work == Application);
    }
    dex(sdk, out, "probe.dex", &["Main.java"], false)?;
    if matches!(work, Framework | Launch | Service | Client) {
        dex(sdk, out, "framework.dex", &["FrameworkMain.java"], true)?;
    }
    match work {
        Managed => managed(sdk, out)?,
        Properties => runtime::probe(sdk, out, "properties-probe")?,
        Service | Client => {
            if work == Client {
                dex(
                    sdk,
                    out,
                    "framework-service.dex",
                    &[
                        "framework-client/PlatformRuntime.java",
                        "FrameworkServiceMain.java",
                    ],
                    true,
                )?;
            }
            runtime::build(sdk, out, &["service"])?;
        }
        Memory | Signals | Poll | Binder | Launch | Memfd => legacy(sdk, out, work)?,
        Basic | Framework => {}
        Thread | Application => unreachable!(),
    }
    println!("ART_DEX_BUILD_OK path={}", out.join("probe.dex").display());
    Ok(())
}

fn legacy(sdk: &Path, out: &Path, work: Work) -> Result<()> {
    let (exe, files, libs): (&str, &[&str], &[&str]) = match work {
        Work::Memory => (
            "memory-probe",
            &["memory.c", "proc.c", "paging.c", "remap.c"],
            &[],
        ),
        Work::Signals => ("signals-probe", &["signals.c", "signals.S"], &[]),
        Work::Binder => ("binder-probe", &["binder.c"], &[]),
        Work::Memfd => ("memfd-probe", &["memfd.c"], &[]),
        Work::Launch => ("launch-probe", &["launch.c"], &["-ldl", "-lbinder_ndk"]),
        Work::Poll => ("poll-probe", &["poll.c"], &[]),
        _ => bail!("unknown ABI fixture"),
    };
    run(
        Command::new(super::ndk(sdk)?.join("aarch64-linux-android35-clang"))
            .args([
                "-O2",
                "-g",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-pthread",
                "-fPIE",
                "-pie",
                "-Wl,-z,max-page-size=4096",
                "-Wl,-z,separate-loadable-segments",
            ])
            .args(
                files
                    .iter()
                    .map(|file| root().join("fixtures/art-runtime").join(file)),
            )
            .args(libs)
            .arg("-o")
            .arg(out.join(exe)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workload_is_an_explicit_closed_set() {
        use Work::*;
        for (mode, target) in [
            ("java", Basic),
            ("help", Basic),
            ("managed", Managed),
            ("memory", Memory),
            ("memfd", Memfd),
            ("properties", Properties),
            ("signals", Signals),
            ("signal-bad-pc", Signals),
            ("signal-bad-frame", Signals),
            ("signal-bad-fp", Signals),
            ("signal-guard", Signals),
            ("signal-default", Signals),
            ("binder", Binder),
            ("poll", Poll),
            ("framework", Framework),
            ("framework-help", Framework),
            ("framework-identities", Launch),
            ("framework-services", Launch),
            ("framework-client", Client),
            ("framework-bridge", Service),
            ("framework-activitythread", Thread),
            ("framework-apk", Application),
        ] {
            assert_eq!(Work::parse(mode).unwrap(), target);
        }
        for mode in [
            "",
            "framework-x",
            "../java",
            "signal",
            "signal-unknown",
            "--probe",
        ] {
            assert!(Work::parse(mode).is_err());
        }
    }
}
