//! Cross-build only the requested Android ABI services. Android SDK tools
//! are host programs. The bare-metal kernel has a separate target graph.
use crate::{
    apps::{self, Fixture},
    contract,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const TARGET: &str = "aarch64-linux-android";
#[derive(Clone, Copy)]
pub struct Features {
    paired: bool,
    capture: bool,
}
impl Features {
    pub fn selected() -> Self {
        Self {
            paired: env::var_os("BNDROID_APK_PAIR").is_some_and(|v| !v.is_empty()),
            capture: env::var_os("BNDROID_ART_MODE").is_some_and(|v| v == "framework-apk")
                && env::var_os("BNDROID_APK_SCREEN").is_some_and(|v| v == "--capture"),
        }
    }
}

#[derive(Default)]
struct Plan {
    packages: Vec<&'static str>,
    outputs: Vec<&'static str>,
    features: Vec<&'static str>,
    contract: bool,
}
impl Plan {
    fn new(roles: &[&str], options: Features) -> Result<Self> {
        ensure!(!roles.is_empty(), "missing Android process");
        let mut plan = Self::default();
        for role in roles {
            let (package, outputs) = match *role {
                "service" => (
                    "bndroid-runtime-service",
                    &["bndroid-runtime-service", "service-bridge-client"][..],
                ),
                "manager" => {
                    plan.contract = true;
                    if options.paired {
                        plan.features.push("bndroid-app-manager/paired")
                    }
                    ("bndroid-app-manager", &["bndroid-app-manager"][..])
                }
                "controller" => {
                    plan.contract = true;
                    if options.capture {
                        plan.features.push("activitythread-client/capture-pointers")
                    }
                    ("activitythread-client", &["activitythread-client"][..])
                }
                "mapper" => ("bndroid-mapper", &["libbndroid_mapper.so"][..]),
                "graphics" => ("bndroid-graphics", &["libbndroid_graphics.so"][..]),
                "stage" => ("bndroid-stage", &["libbndroid_stage.so"][..]),
                _ => bail!("unknown Android process {role}"),
            };
            ensure!(
                !plan.packages.contains(&package),
                "duplicate Android process {role}"
            );
            plan.packages.push(package);
            plan.outputs.extend_from_slice(outputs);
        }
        Ok(plan)
    }
}
pub fn sdk_root() -> Result<PathBuf> {
    let path = |name: &str| {
        env::var_os(name)
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
    };
    let sdk = path("ANDROID_SDK_ROOT")
        .or_else(|| path("ANDROID_HOME"))
        .or_else(|| path("HOME").map(|home| home.join("Library/Android/sdk")))
        .context("missing Android SDK directory")?;
    Ok(std::path::absolute(sdk)?)
}
fn cross(sdk: &Path, manifest: &str, target_dir: &str) -> Result<(Command, PathBuf)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let target = root.join("target").join(target_dir);
    let linker = apps::ndk(sdk)?.join("aarch64-linux-android35-clang");
    ensure!(
        linker.is_file(),
        "missing Android NDK 27.1 toolchain at {}",
        linker.display()
    );
    let mut cmd = Command::new("cargo");
    cmd.current_dir(&root)
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", &linker)
        .env(
            "CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS",
            "-C link-arg=-Wl,-z,max-page-size=4096 -C link-arg=-Wl,-z,separate-loadable-segments",
        )
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("BNDROID_FRAMEWORK_CODES")
        .args([
            "build",
            "--manifest-path",
            manifest,
            "--release",
            "--locked",
            "--target",
            TARGET,
        ]);
    Ok((cmd, target.join(TARGET).join("release")))
}

/// Build the selected ABI consumer in a separate Cargo workspace.
/// Never include its binaries in the service package list or APK profile.
pub fn probe(sdk: &Path, out: &Path, name: &str) -> Result<()> {
    let build: &[&str] = match name {
        "properties-probe" | "signals-probe" | "memory-probe" | "memfd-probe" | "binder-probe"
        | "launch-probe" | "poll-probe" => &["--bin", name],
        "libbndroidjni.so" => &["-p", "bndroid-managed-jni", "--lib"],
        _ => bail!("unknown native Android check"),
    };
    let (mut cmd, release) = cross(
        sdk,
        "fixtures/art-runtime/native-probes/Cargo.toml",
        "android-probes",
    )?;
    ensure!(
        cmd.args(build).status()?.success(),
        "Android ABI check build failed"
    );
    fs::copy(release.join(name), out.join(name))?;
    Ok(())
}

pub fn build(sdk: &Path, out: &Path, roles: &[&str]) -> Result<()> {
    let plan = Plan::new(roles, Features::selected())?;
    let (mut cmd, release) = cross(sdk, "user/android-runtime/Cargo.toml", "android-runtime")?;
    if plan.contract {
        let codes = out.join("activitythread-contract.codes");
        ensure!(codes.is_file(), "missing verified Framework contract");
        cmd.env("BNDROID_FRAMEWORK_CODES", &codes);
    }
    for package in &plan.packages {
        cmd.args(["-p", package]);
    }
    for feature in &plan.features {
        cmd.args(["--features", feature]);
    }
    ensure!(
        cmd.status()?.success(),
        "Android ABI build failed. Check the NDK and the rustup target {TARGET}."
    );
    for name in plan.outputs {
        fs::copy(release.join(name), out.join(name))?;
    }
    Ok(())
}

pub fn framework(sdk: &Path, out: &Path, apk: bool) -> Result<()> {
    let mut roles = vec!["manager", "controller"];
    if apk {
        apps::application(sdk, out, Fixture::selected())?;
        roles.push("stage");
        if env::var_os("BNDROID_APK_SCREEN").is_some_and(|value| !value.is_empty()) {
            roles.extend(["mapper", "graphics"]);
        }
    }
    let runtime = env::var_os("BNDROID_ART_RUNTIME_DIR")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.bndroid/runtime-inputs/framework")
        });
    contract::extract(&runtime, &out.join("activitythread-contract.codes"))?;
    build(sdk, out, &roles)?;
    println!(
        "ACTIVITY_THREAD_BUILD_OK path={}",
        out.join("bndroid-app-manager").display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn select_only_requested_runtime_profiles() {
        let flags = Features {
            paired: true,
            capture: true,
        };
        for bad in [&[][..], &["other"], &["manager", "manager"]] {
            assert!(Plan::new(bad, flags).is_err());
        }
        let service = Plan::new(&["service"], flags).unwrap();
        assert!(!service.contract && service.features.is_empty());
        assert_eq!(
            service.outputs,
            ["bndroid-runtime-service", "service-bridge-client"]
        );
        let apk = Plan::new(&["manager", "controller", "stage"], flags).unwrap();
        assert!(apk.contract);
        assert_eq!(
            apk.outputs,
            [
                "bndroid-app-manager",
                "activitythread-client",
                "libbndroid_stage.so"
            ]
        );
        assert_eq!(
            apk.features,
            [
                "bndroid-app-manager/paired",
                "activitythread-client/capture-pointers"
            ]
        );
        let desktop = Plan::new(
            &["manager", "controller"],
            Features {
                paired: false,
                capture: false,
            },
        )
        .unwrap();
        assert!(desktop.features.is_empty() && desktop.contract);
    }
}
