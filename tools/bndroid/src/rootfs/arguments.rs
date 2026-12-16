//! Translate one selected workload to the guest argv and environment.
//! No SDK path, host environment or file handle can enter this layer.
use crate::boot::{Identity, Work, profiles};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::BTreeMap;

const LINKER: &str = "/apex/com.android.runtime/bin/linker64";
const ART: &str = "/apex/com.android.art/bin/dalvikvm64";
const FRAMEWORK: &str = "/system/bin/app_process64";
const DEX: &str = "/system/framework/bndroid-probe.dex";
const MANAGED: &str = "/data/app/bndroid.runtime/base.apk";
const ENV: &[&str] = &[
    "LANG=C",
    "ANDROID_ROOT=/system",
    "ANDROID_ART_ROOT=/apex/com.android.art",
    "ANDROID_I18N_ROOT=/apex/com.android.i18n",
    "ANDROID_TZDATA_ROOT=/apex/com.android.tzdata",
    "ANDROID_DATA=/data",
];
const OPTIONS: &[&str] = &[
    "-Xint",
    "-Xusejit:false",
    "-Xms4m",
    "-Xmx16m",
    "-Xnoimage-dex2oat",
];

pub(super) fn executable(work: Work) -> Option<&'static str> {
    match work {
        Work::Memory => Some("/system/bin/art-memory-probe"),
        Work::Memfd => Some("/system/bin/memfd-probe"),
        Work::Binder => Some("/system/bin/binder-probe"),
        Work::Poll => Some("/system/bin/poll-probe"),
        Work::Signals => Some("/system/bin/art-signals-probe"),
        Work::Properties => Some("/system/bin/properties-probe"),
        _ => None,
    }
}

fn classpath(source: &Value, work: Work, env: &mut Vec<String>) -> Result<()> {
    let jars = source["framework"]["bootclasspath"]
        .as_array()
        .context("missing Android boot jars")?
        .iter()
        .map(|j| j.as_str().context("invalid boot jar name"))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        !jars.is_empty()
            && jars.iter().all(|s| s.starts_with('/')
                && s.ends_with(".jar")
                && !s.contains([':', '\n', '\r', '\0'])
                && source["files"][*s].is_object()),
        "unverified boot jar"
    );
    let compiler = source["environment"]["DEX2OATBOOTCLASSPATH"]
        .as_str()
        .context("missing compiler boot jars")?;
    ensure!(
        compiler.split(':').all(|s| jars.contains(&s)),
        "compiler classpath must use verified boot jars"
    );
    env.push(format!("BOOTCLASSPATH={}", jars.join(":")));
    env.push(format!("DEX2OATBOOTCLASSPATH={compiler}"));
    if !work.thread() {
        env.push(format!("CLASSPATH={DEX}"));
    }
    Ok(())
}

fn args(source: &Value, mode: &str, work: Work, env: &mut Vec<String>) -> Result<Vec<String>> {
    let mut out = vec![LINKER.to_owned()];
    if let Some(path) = executable(work) {
        out.push(path.to_owned());
        if work == Work::Signals {
            out.push(mode.to_owned());
        }
        return Ok(out);
    }
    out.push(if work.framework() { FRAMEWORK } else { ART }.into());
    if matches!(mode, "help" | "framework-help") {
        out.push("-help".into());
        if !work.framework() {
            return Ok(out);
        }
    } else {
        if work == Work::Managed {
            out.push(format!("-Djava.library.path={MANAGED}!/lib/arm64-v8a"));
        }
        out.extend(OPTIONS.iter().map(|s| s.to_string()));
    }
    if work.framework() {
        // Common Android framework clients inspect PATH before using
        // File.canExecute. This list only names the guest's system trees.
        env.push("PATH=/system/bin:/system/xbin:/vendor/bin".to_owned());
        classpath(source, work, env)?;
        out.extend(
            [
                "/system/bin",
                "--application",
                "--nice-name=bndroid.framework",
            ]
            .map(String::from),
        );
        if work.thread() {
            out.extend(["android.app.ActivityThread", "seq=1"].map(String::from));
        } else {
            out.push(
                if work == Work::Client {
                    "FrameworkServiceMain"
                } else {
                    "FrameworkMain"
                }
                .to_owned(),
            );
        }
    } else {
        let mut jars = [
            "core-oj",
            "core-libart",
            "okhttp",
            "bouncycastle",
            "apache-xml",
        ]
        .map(|j| format!("/apex/com.android.art/javalib/{j}.jar"))
        .to_vec();
        jars.push("/apex/com.android.i18n/javalib/core-icu4j.jar".into());
        out.push(format!("-Xbootclasspath:{}", jars.join(":")));
        out.push("-cp".into());
        let cmd = if work == Work::Managed {
            [MANAGED, "ManagedMain"]
        } else {
            [DEX, "Main"]
        };
        out.extend(cmd.map(String::from));
    }
    Ok(out)
}

/// Keep APK metadata outside the typed boot capability boundary.
pub(super) fn identity(package: &Value) -> Result<Identity> {
    let mut subset = serde_json::Map::new();
    for key in [
        "package", "launcher", "sha256", "target", "version", "activity", "screen",
    ] {
        if let Some(v) = package.get(key) {
            subset.insert(key.into(), v.clone());
        }
    }
    let identity: Identity = serde_json::from_value(Value::Object(subset))?;
    identity.fields()?;
    Ok(identity)
}

pub(super) fn compile(
    receipt: &mut Value,
    mode: &str,
    work: Work,
    props: &BTreeMap<String, String>,
    reusable: bool,
) -> Result<String> {
    let mut env = ENV.iter().map(|s| s.to_string()).collect();
    let args = args(&receipt["source"], mode, work, &mut env)?;
    if let Some(profile) = work.profile(mode) {
        let id = if work.app() {
            Some(identity(&receipt["package"])?)
        } else {
            None
        };
        let launch = profiles::launch(
            profile,
            id.as_ref(),
            &args[2..],
            &env,
            props.get("dalvik.vm.heapsize").map(String::as_str),
            reusable,
            profiles::Children {
                renderer: receipt.get("webview").is_some(),
                workers: receipt["package"].get("workers").is_some(),
            },
        )?;
        receipt["entrypoint"] = Value::String(
            launch
                .profiles
                .first()
                .context("missing first launch profile")?
                .executable
                .clone(),
        );
        receipt["launch_profiles"] = serde_json::to_value(launch.profiles)?;
        Ok(launch.manifest)
    } else {
        if work.framework() {
            receipt["entrypoint"] = Value::String(FRAMEWORK.into());
        }
        Ok(args
            .iter()
            .map(|v| format!("arg={v}\n"))
            .chain(env.iter().map(|v| format!("env={v}\n")))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn runtime_options_are_per_workload() -> Result<()> {
        let data = json!({});
        for (mode, last) in [
            ("help", "-help"),
            ("managed", "ManagedMain"),
            ("java", "Main"),
            ("signal-guard", "signal-guard"),
        ] {
            let args = args(&data, mode, Work::parse(mode)?, &mut Vec::new())?;
            assert_eq!(args.last().unwrap(), last);
            assert_eq!(
                args.iter().any(|j| j.contains("library.path")),
                mode == "managed"
            );
        }
        Ok(())
    }
    #[test]
    fn activity_thread_uses_only_frozen_boot_classpath() -> Result<()> {
        let mut data = json!({"files":{"/system/boot.jar":{}},"framework":{"bootclasspath":["/system/boot.jar"]},
            "environment":{"DEX2OATBOOTCLASSPATH":"/system/boot.jar"}});
        let mut env = Vec::new();
        let result = args(&data, "framework-apk", Work::Application, &mut env)?;
        assert!(result.ends_with(&["android.app.ActivityThread".into(), "seq=1".into()]));
        assert!(env.iter().all(|s| !s.starts_with("CLASSPATH=")));
        assert_eq!(
            env.iter()
                .filter(|s| s.starts_with("PATH="))
                .collect::<Vec<_>>(),
            ["PATH=/system/bin:/system/xbin:/vendor/bin"]
        );
        data["environment"]["DEX2OATBOOTCLASSPATH"] = json!("/app/unverified.jar");
        assert!(args(&data, "framework", Work::Framework, &mut env).is_err());
        Ok(())
    }
}
