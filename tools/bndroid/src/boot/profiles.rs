//! Authority is assigned to executable roles, before constructing argv.
//! Profile order is part of the launch ABI (see user/init).
use super::{Identity, Mode};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const REGISTRY: &str = "service_manager";
const RUNTIME: &str = "bndroid_runtime";
const ACTIVITY: &str = "activity";
const CONTROL: &str = "bndroid_application";
const PREVIEW: &str = "bndroid_preview";
const PROCESS: &str = "/system/bin/app_process64";
const BROKER: &str = "/system/bin/activitythread-client";
const MANAGER: &str = "/system/bin/bndroid-app-manager";
const SERVICES: &[&str] = &[
    "package",
    "permissionmgr",
    "user",
    "connectivity",
    "netstats",
    "appops",
    "legacy_permission",
    "clipboard",
    "notification",
    "content",
    "alarm",
    "power",
    "thermal",
    "jobscheduler",
    "shortcut",
    "mount",
    "storagestats",
    "audio",
    "audioserver",
    "cameraserver",
    "media_router",
    "media_session",
    "trust",
    "sensorservice",
    "webviewupdate",
    "location",
    "batterystats",
    "batteryproperties",
    "account",
    "crossprofileapps",
    "restrictions",
    "uimode",
    "appwidget",
    "role",
    "textservices",
    "uri_grants",
];
const OWNER_ARGS: [&str; 4] = ["10000", "2", "1", "--exit-on-death"];
const FIND: u8 = 2;
const PUBLISH: u8 = 3;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    index: usize,
    uid: u32,
    gid: u32,
    pub(crate) executable: String,
    args: Vec<String>,
    binder_managers: u8,
    service_grants: Vec<(u8, String)>,
    property_grants: Vec<String>,
    control_grants: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    device_grants: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    data_package: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    classpath: Option<String>,
}

fn context(name: &str) -> String {
    format!("u:object_r:{name}_service:s0")
}
fn args<const N: usize>(items: [&str; N]) -> Vec<String> {
    items.map(str::to_owned).into()
}
impl Profile {
    fn role(uid: u32, executable: &str) -> Self {
        let mut role = Self {
            index: 0,
            uid,
            gid: uid,
            executable: executable.into(),
            args: Vec::new(),
            binder_managers: 0,
            service_grants: Vec::new(),
            property_grants: Vec::new(),
            control_grants: Vec::new(),
            device_grants: Vec::new(),
            data_package: None,
            classpath: None,
        };
        if uid != 1000 {
            role.grant(FIND, REGISTRY)
        }
        role
    }
    fn grant(&mut self, rights: u8, name: &str) {
        self.service_grants.push((rights, context(name)));
    }
    fn registry() -> Self {
        let mut registry = Self::role(1000, "/system/bin/servicemanager");
        registry.binder_managers = 1;
        registry.grant(PUBLISH, REGISTRY);
        registry
            .service_grants
            .push((4, "u:r:bndroid_profile_0:s0".into()));
        registry.property_grants = args(["servicemanager.ready"]);
        registry
    }
}
fn share(manager: &mut Profile, app: &mut Profile, services: &[&str]) {
    for service in services {
        manager.grant(PUBLISH, service);
        app.grant(FIND, service);
    }
}

fn application(package: Option<&Identity>) -> Result<Vec<Profile>> {
    let mut manager = Profile::role(1001, MANAGER);
    manager.args = args(OWNER_ARGS);
    manager.property_grants = args(["bndroid.application.ready"]);
    let mut app = Profile::role(10000, PROCESS);
    share(&mut manager, &mut app, &[ACTIVITY]);
    manager.grant(PUBLISH, CONTROL);
    let mut broker = Profile::role(1002, BROKER);
    broker.grant(FIND, ACTIVITY);
    broker.grant(FIND, CONTROL);
    let mut rows = vec![Profile::registry()];
    if let Some(apk) = package {
        manager.args.extend(apk.fields()?);
        share(&mut manager, &mut app, SERVICES);
        app.data_package = Some(apk.package.clone());
        broker.args = args(["--bound"]);
        if apk.activity {
            if let Some(screen) = apk.screen.as_deref() {
                ensure!(
                    matches!(screen, "window" | "capture"),
                    "invalid display mode"
                );
                broker.args = vec![format!("--{screen}")];
                manager.args.push("--screen".into());
                share(
                    &mut manager,
                    &mut app,
                    &[
                        "activity_task",
                        "input",
                        "input_method",
                        "surfaceflinger",
                        "hal_graphics_allocator",
                    ],
                );
                broker.device_grants = args(["scanout", "pointer", "keyboard"]);
                broker.grant(PUBLISH, PREVIEW);
                manager.grant(FIND, PREVIEW);
            } else {
                broker.args = args(["--activity"]);
                manager.args.push("--activity".into());
            }
            share(&mut manager, &mut app, &["window", "display"]);
        }
    }
    rows.extend([manager, app, broker]);
    if package.is_some() {
        let mut parser = Profile::role(1003, PROCESS);
        parser.grant(FIND, CONTROL);
        parser.grant(FIND, "permissionmgr");
        rows.push(parser);
    }
    Ok(rows)
}

pub fn plan(mode: Mode, package: Option<&Identity>) -> Result<Vec<Profile>> {
    ensure!(
        (mode == Mode::Apk) == package.is_some(),
        "unexpected or missing APK identity"
    );
    let mut rows = match mode {
        Mode::Activitythread | Mode::Apk => application(package)?,
        Mode::Bridge | Mode::Client => {
            let mut service = Profile::role(1001, "/system/bin/bndroid-runtime-service");
            service.grant(PUBLISH, RUNTIME);
            let client = "/system/bin/service-bridge-client";
            let mut app = Profile::role(
                10000,
                if mode == Mode::Client {
                    PROCESS
                } else {
                    client
                },
            );
            if mode == Mode::Bridge {
                app.args = args(["client"])
            }
            app.grant(FIND, RUNTIME);
            app.property_grants = args(["bndroid.runtime.client_ready"]);
            let mut broker = Profile::role(1002, client);
            broker.grant(FIND, RUNTIME);
            broker.control_grants = vec![context(RUNTIME)];
            broker.args = args([if mode == Mode::Client {
                "framework-controller"
            } else {
                "controller"
            }]);
            vec![Profile::registry(), service, app, broker]
        }
        Mode::Services | Mode::Identities => {
            let mut registry = Profile::registry();
            let probe = "/system/bin/launch-probe";
            if mode == Mode::Identities {
                registry.executable = probe.into();
                registry.args = args(["system"]);
            }
            let mut app = Profile::role(10000, probe);
            app.args = args([if mode == Mode::Services {
                "lookup"
            } else {
                "app"
            }]);
            vec![registry, app]
        }
    };
    for (index, p) in rows.iter_mut().enumerate() {
        p.index = index;
        ensure!(
            p.service_grants.len() <= bndr_sm::MAX_SERVICE_GRANTS
                && p.service_grants
                    .iter()
                    .map(|(_, s)| s)
                    .collect::<BTreeSet<_>>()
                    .len()
                    == p.service_grants.len(),
            "invalid role grants"
        )
    }
    Ok(rows)
}

pub fn template(mut rows: Vec<Profile>, package: &Identity) -> Result<Vec<Profile>> {
    let expected = plan(Mode::Apk, Some(package))?;
    ensure!(rows.len() == expected.len(), "unexpected profile count");
    for (i, (actual, mut wanted)) in rows.iter().zip(expected).enumerate() {
        // ART command line comes from the verified image builder.
        if i == 2 || i == 4 {
            wanted.args.clone_from(&actual.args);
            if i == 4 && actual.classpath.is_some() {
                wanted.classpath = Some("/system/p.dex".into())
            }
        }
        ensure!(actual == &wanted, "unexpected APK session profile {i}");
    }
    rows[1].args = args(OWNER_ARGS);
    rows[1].args.push("@bndroid-apk-v1".into());
    if package.activity {
        rows[1].args.push(
            if package.screen.is_some() {
                "--screen"
            } else {
                "--activity"
            }
            .into(),
        )
    }
    rows[2].data_package = None;
    // Keep the broker's capture/window mode. Its lifetime is part of
    // the launch policy, independent of the application's identity.
    Ok(rows)
}

#[derive(Clone, Copy, Default)]
pub struct Children {
    pub renderer: bool,
    pub workers: bool,
}

/// Only pass class paths to the managed runtime. Every line entering the
/// kernel's launch grammar is checked before being concatenated.
pub fn launch(
    mode: Mode,
    package: Option<&Identity>,
    vm: &[String],
    environment: &[String],
    heap: Option<&str>,
    reusable: bool,
    children: Children,
) -> Result<Launch> {
    let mut profiles = plan(mode, package)?;
    if matches!(mode, Mode::Apk | Mode::Activitythread | Mode::Client) {
        ensure!(!vm.is_empty() && vm.len() < 64, "missing VM arguments");
        profiles[2].args = vm.to_vec();
    }
    if let Some(apk) = package {
        let parser = &mut profiles[4];
        let last = vm.len().checked_sub(3).context("incomplete VM arguments")?;
        ensure!(
            vm[last..]
                == [
                    "--nice-name=bndroid.framework",
                    "android.app.ActivityThread",
                    "seq=1"
                ],
            "unexpected ActivityThread arguments"
        );
        parser.args = vm[..last].to_vec();
        parser.args.push("PackageStage".into());
        parser.classpath = Some("/system/p.dex".into());
        if apk.screen.is_some() {
            let size = heap.context("missing VM heap")?;
            ensure!(
                !size.is_empty()
                    && size.len() < 12
                    && size.bytes().all(|c| c.is_ascii_alphanumeric()),
                "invalid heap"
            );
            // Compile hot app methods on expanded display guests only. The
            // short-lived parser keeps the original interpreter arguments.
            if size != "40m" {
                let app = &mut profiles[2].args;
                if let Some(first) = app
                    .windows(2)
                    .position(|args| args == ["-Xint", "-Xusejit:false"])
                {
                    app.splice(first..first + 2, ["-Xusejit:true".to_owned()]);
                }
            }
            for i in [2, 4] {
                // The short-lived APK parser never builds the app's
                // Activity tree. Keep its heap within its own budget.
                let limit = if i == 4 && matches!(size, "192m" | "224m") {
                    "128m"
                } else {
                    size
                };
                for arg in &mut profiles[i].args {
                    if arg == "-Xmx16m" {
                        *arg = format!("-Xmx{limit}")
                    }
                }
            }
        }
    }
    let mut compiled = if reusable {
        template(profiles.clone(), package.context("missing identity")?)?
    } else {
        profiles.clone()
    };
    if children.renderer {
        use bndr_sm::webview;
        ensure!(
            mode == Mode::Apk
                && package.is_some_and(|id| id.screen.is_some())
                && profiles.len() == webview::PROFILE as usize,
            "invalid renderer profile"
        );
        // A distinct Linux identity. No data_package, service publication,
        // display, input, mutable properties or transport grants.
        let mut child = Profile::role(webview::ISOLATED_UID, PROCESS);
        child.index = profiles.len();
        child.args = profiles[2]
            .args
            .iter()
            .map(|arg| {
                std::str::from_utf8(webview::renderer_arg(arg.as_bytes()))
                    .expect("derived from a valid VM option")
                    .to_owned()
            })
            .collect();
        let entry = child
            .args
            .len()
            .checked_sub(3)
            .context("renderer VM arguments")?;
        child.args[entry] = "--nice-name=bndroid.webview".into();
        child.args[entry + 2] = format!("seq={}", webview::SEQUENCE);
        for target in [ACTIVITY, "package", "permissionmgr", "webviewupdate"] {
            child.grant(FIND, target);
        }
        compiled.push(child.clone());
        profiles.push(child);
    }
    if children.workers {
        use bndr_sm::workers;
        ensure!(
            mode == Mode::Apk
                && package.is_some_and(|id| id.screen.is_some())
                && profiles.len() == workers::first(children.renderer),
            "invalid worker profile"
        );
        for seq in workers::SEQUENCES {
            // Inherit the app's FIND grants only. Its storage is attached by
            // the kernel after checking the package and live primary process.
            let mut child = Profile::role(10000, PROCESS);
            child.index = profiles.len();
            child.service_grants.clone_from(&profiles[2].service_grants);
            child.args.clone_from(&compiled[2].args);
            let entry = child
                .args
                .len()
                .checked_sub(3)
                .context("worker VM arguments")?;
            child.args[entry] = workers::NICE.into();
            child.args[entry + 2] = seq.into();
            compiled.push(child.clone());
            profiles.push(child);
        }
    }
    let mut manifest = String::new();
    let mut put = |key: &str, item: &str| -> Result<()> {
        ensure!(
            !item.is_empty() && !item.contains(['\n', '\r', '\0']),
            "invalid {key} item"
        );
        manifest.push_str(key);
        manifest.push('=');
        manifest.push_str(item);
        manifest.push('\n');
        Ok(())
    };
    for p in &compiled {
        put("profile", &p.index.to_string())?;
        put("uid", &p.uid.to_string())?;
        put("gid", &p.gid.to_string())?;
        put("binder_managers", &p.binder_managers.to_string())?;
        put("arg", "/apex/com.android.runtime/bin/linker64")?;
        put("arg", &p.executable)?;
        for arg in &p.args {
            put("arg", arg)?;
        }
        if let Some(cp) = &p.classpath {
            put("env", &format!("CLASSPATH={cp}"))?;
        }
        for (rights, target) in &p.service_grants {
            put("service_grant", &format!("{rights} {target}"))?;
        }
        for (key, set) in [
            ("property_grant", &p.property_grants),
            ("control_grant", &p.control_grants),
            ("device_grant", &p.device_grants),
        ] {
            for value in set {
                put(key, value)?
            }
        }
        if let Some(name) = &p.data_package {
            put("data_package", name)?;
        }
        for item in environment {
            let (key, _) = item.split_once('=').context("invalid environment")?;
            if p.executable == PROCESS
                || !matches!(key, "CLASSPATH" | "BOOTCLASSPATH" | "DEX2OATBOOTCLASSPATH")
            {
                put("env", item)?;
            }
        }
    }
    ensure!(manifest.len() <= 65536, "launch manifest too long");
    Ok(Launch { profiles, manifest })
}

#[derive(Serialize)]
pub struct Launch {
    pub(crate) profiles: Vec<Profile>,
    pub(crate) manifest: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boot::fixture;
    #[test]
    fn each_profile_retains_only_its_role() {
        for (mode, count) in [
            (Mode::Bridge, 4),
            (Mode::Client, 4),
            (Mode::Activitythread, 4),
            (Mode::Identities, 2),
            (Mode::Services, 2),
        ] {
            assert!(plan(mode, Some(&fixture())).is_err());
            let rows = plan(mode, None).unwrap();
            assert_eq!(rows.len(), count);
            for (i, p) in rows.iter().enumerate() {
                assert_eq!(p.index, i);
                assert_eq!(p.uid, p.gid);
                assert_eq!(p.binder_managers, u8::from(i == 0));
                assert!(p.device_grants.is_empty() && p.data_package.is_none())
            }
        }
        assert!(plan(Mode::Apk, None).is_err());
        let target = fixture();
        let rows = plan(Mode::Apk, Some(&target)).unwrap();
        assert_eq!(rows[2].data_package.as_deref(), Some("org.example.demo"));
        assert_eq!(rows[3].device_grants, ["scanout", "pointer", "keyboard"]);
        for i in [0, 1, 2, 4] {
            assert!(rows[i].device_grants.is_empty())
        }
        for name in [
            "location",
            "sensorservice",
            "audio",
            "cameraserver",
            "storagestats",
        ] {
            assert!(rows[1].service_grants.contains(&(PUBLISH, context(name))));
            assert!(rows[2].service_grants.contains(&(FIND, context(name))));
            assert!(
                rows[3]
                    .service_grants
                    .iter()
                    .all(|(_, label)| label != &context(name))
            );
        }
        assert!(!rows[2].service_grants.contains(&(FIND, context(CONTROL))));
        assert!(rows[4].service_grants.contains(&(FIND, context(CONTROL))));
        assert!(!rows[4].service_grants.contains(&(FIND, context(ACTIVITY))));
        assert!(rows[2].service_grants.iter().all(|(mode, _)| *mode == FIND));
        let mut changed = rows;
        changed[2].service_grants.push((3, context(CONTROL)));
        assert!(template(changed, &target).is_err());
    }
    #[test]
    fn jit_is_bounded_to_app_processes_in_expanded_display_sessions() {
        let package = fixture();
        let vm = args([
            "-Xint",
            "-Xusejit:false",
            "-Xmx16m",
            "/system/bin",
            "--application",
            "--nice-name=bndroid.framework",
            "android.app.ActivityThread",
            "seq=1",
        ]);
        for heap in ["40m", "128m", "224m"] {
            let launched = launch(
                Mode::Apk,
                Some(&package),
                &vm,
                &["BOOTCLASSPATH=/system/framework/framework.jar".to_owned()],
                Some(heap),
                false,
                Children::default(),
            )
            .unwrap();
            assert_eq!(launched.profiles[4].args[0], "-Xint");
            assert_eq!(
                launched.profiles[2].args[0],
                if heap == "40m" {
                    "-Xint"
                } else {
                    "-Xusejit:true"
                }
            );
        }
    }

    #[test]
    fn launch_policy_preserves_broker_mode_but_not_app_identity() {
        let first = fixture();
        let mut next = first.clone();
        next.package = "org.other".into();
        next.screen = Some("window".into());
        next.sha256 = "b".repeat(64);
        assert_ne!(first.record().unwrap(), next.record().unwrap());
        let vm = args([
            "-Xmx16m",
            "/system/bin",
            "--application",
            "--nice-name=bndroid.framework",
            "android.app.ActivityThread",
            "seq=1",
        ]);
        let compile = |apk: &Identity, reuse, env: &str| {
            launch(
                Mode::Apk,
                Some(apk),
                &vm,
                &[env.into()],
                Some("128m"),
                reuse,
                Children::default(),
            )
        };
        let flags = "BOOTCLASSPATH=/system/framework/framework.jar";
        let output = compile(&first, true, flags).unwrap();
        let text = output.manifest;
        let window = compile(&next, true, flags).unwrap().manifest;
        assert!(text.contains("arg=--capture\n"));
        assert_eq!(text.replace("arg=--capture\n", "arg=--window\n"), window);
        next.screen.clone_from(&first.screen);
        assert_eq!(text, compile(&next, true, flags).unwrap().manifest);
        assert_eq!(text.matches("arg=@bndroid-apk-v1\n").count(), 1);
        assert_eq!(text.matches("env=BOOTCLASSPATH=").count(), 2);
        assert_eq!(text.matches("arg=-Xmx128m\n").count(), 2);
        assert!(text.contains("arg=PackageStage\nenv=CLASSPATH=/system/p.dex\n"));
        assert!(!text.contains("org.example"));
        assert_eq!(output.profiles[3].args, ["--capture"]);
        let web = launch(
            Mode::Apk,
            Some(&first),
            &vm,
            &[flags.into()],
            Some("224m"),
            true,
            Children {
                renderer: true,
                workers: true,
            },
        )
        .unwrap();
        assert_eq!(web.profiles[2].args[0], "-Xmx224m");
        assert_eq!(web.profiles[4].args[0], "-Xmx128m");
        assert_eq!(web.profiles[5].args[0], "-Xmx128m");
        assert_eq!(web.profiles[5].args.last().unwrap(), "seq=2");
        assert_eq!(web.profiles.len(), 6 + bndr_sm::workers::SLOTS);
        for i in 6..web.profiles.len() {
            let child = &web.profiles[i];
            assert_eq!(child.uid, 10000);
            assert!(child.data_package.is_none() && child.device_grants.is_empty());
            assert_eq!(child.service_grants, web.profiles[2].service_grants);
            assert_eq!(
                child.args.last().unwrap(),
                bndr_sm::workers::SEQUENCES[i - 6]
            );
        }
        assert!(
            compile(&first, false, flags)
                .unwrap()
                .manifest
                .contains("data_package=org.example.demo\n")
        );
        assert!(compile(&first, true, "A=bad\narg=other").is_err())
    }
}
