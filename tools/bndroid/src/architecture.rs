//! Enforce source ownership and allowed crate dependencies independently
//! of the SDK. The kernel must build without JNI, Bionic or host tooling.
#[cfg(test)]
mod tests {
    use anyhow::{Context, Result, ensure};
    use std::{
        collections::BTreeSet,
        fs,
        path::{Path, PathBuf},
        process::Command,
    };
    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap()
    }
    fn inspect(base: &Path, path: &Path) -> Result<()> {
        for item in fs::read_dir(path)? {
            let item = item?;
            let file = item.path();
            if item.file_type()?.is_dir() {
                if item.file_name() != "target" {
                    inspect(base, &file)?
                }
                continue;
            }
            let extension = file
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            let relative = file.strip_prefix(base)?;
            match extension {
                "java" if relative.starts_with("fixtures") => {
                    // DEX clients are explicit test inputs, never service code.
                    // APK sources must be within a manifest-bearing tree.
                    let workload = matches!(
                        relative.to_str(),
                        Some(
                            "fixtures/art-runtime/Main.java"
                                | "fixtures/art-runtime/FrameworkMain.java"
                                | "fixtures/art-runtime/FrameworkServiceMain.java"
                                | "fixtures/art-runtime/framework-client/PlatformRuntime.java"
                                | "fixtures/art-runtime/ManagedMain.java"
                        )
                    );
                    let app = file
                        .ancestors()
                        .skip(1)
                        .take_while(|folder| *folder != base.join("fixtures"))
                        .filter(|folder| *folder != base.join("fixtures/art-runtime"))
                        .any(|folder| folder.join("AndroidManifest.xml").is_file());
                    ensure!(
                        workload || app,
                        "unpackaged Java source {}",
                        relative.display()
                    );
                }
                "java" | "kt" => {
                    let app = [
                        "user/android-home",
                        "user/android-device",
                        "user/android-preview",
                        "user/android-transfer",
                    ]
                    .into_iter()
                    .find(|app| relative.starts_with(app))
                    .context("non-APK Java source")?;
                    ensure!(
                        base.join(app).join("AndroidManifest.xml").is_file(),
                        "unpackaged Java source"
                    );
                }
                "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "m" | "mm" | "swift" | "class"
                | "dex" | "so" => anyhow::bail!(
                    "non-Rust system source or precompiled body {}",
                    relative.display()
                ),
                _ => {}
            }
        }
        Ok(())
    }
    #[test]
    fn shared_ui_has_no_platform_dependencies() -> Result<()> {
        let base = root();
        let manifest = fs::read_to_string(base.join("crates/bndr-handset/Cargo.toml"))?;
        ensure!(
            !manifest.contains("dependencies"),
            "handset rules require no SDK or runtime"
        );
        let src = fs::read_to_string(base.join("crates/bndr-handset/src/lib.rs"))?;
        ensure!(
            src.contains("#![no_std]") && src.contains("#![forbid(unsafe_code)]"),
            "unexpected platform surface"
        );
        Ok(())
    }

    #[test]
    fn system_logic_stays_in_rust() -> Result<()> {
        let base = root();
        for folder in ["kernel", "crates", "user", "tools", "fixtures"] {
            inspect(&base, &base.join(folder))?
        }
        Ok(())
    }

    #[test]
    fn runtime_dependencies_point_in_one_direction() -> Result<()> {
        let work = root().join("user/android-runtime");
        let output = Command::new(env!("CARGO"))
            .current_dir(&work)
            .args([
                "metadata",
                "--offline",
                "--locked",
                "--no-deps",
                "--format-version",
                "1",
            ])
            .output()?;
        ensure!(output.status.success(), "cargo metadata failed");
        let manifest: serde_json::Value = serde_json::from_slice(&output.stdout)?;
        let packages = manifest["packages"]
            .as_array()
            .context("workspace packages")?;
        let layers: [(&str, &[&str]); 9] = [
            ("bndr-binder", &["bndr-abi"]),
            ("bndroid-runtime-service", &["bndr-binder"]),
            ("activitythread-client", &["bndr-abi", "bndr-binder"]),
            (
                "bndroid-app-manager",
                &["bndr-abi", "bndr-binder", "bndr-sm"],
            ),
            ("bndroid-stage", &["bndr-abi", "bndr-sm"]),
            ("bndroid-stage-loader", &[]),
            ("bndroid-handset", &["bndr-handset"]),
            ("bndroid-mapper", &["bndr-abi"]),
            ("bndroid-graphics", &[]),
        ];
        assert_eq!(packages.len(), layers.len());
        for (name, allowed) in layers {
            let package = packages
                .iter()
                .find(|p| p["name"] == name)
                .context("missing component")?;
            let deps = package["dependencies"]
                .as_array()
                .context("missing dependencies")?;
            let local = deps
                .iter()
                .filter(|d| d.get("path").is_some())
                .map(|d| d["name"].as_str().unwrap())
                .collect::<BTreeSet<_>>();
            assert_eq!(
                local,
                allowed.iter().copied().collect::<BTreeSet<_>>(),
                "{name}"
            );
            assert_eq!(
                deps.iter().any(|d| d["name"] == "jni"),
                name == "bndroid-stage"
            );
        }
        Ok(())
    }
}
