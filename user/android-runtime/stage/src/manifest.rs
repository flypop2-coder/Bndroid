//! Build an installed package from the platform parser, independently
//! checking the identity and paths chosen by the host. No app classes run here.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const PARSER: &str = "android/content/pm/PackageParser";
const APP_INFO: &str = "android/content/pm/ApplicationInfo";
const PACKAGE_FLAGS: [&str; 10] = [
    "GET_SIGNING_CERTIFICATES",
    "GET_SIGNATURES",
    "MATCH_DIRECT_BOOT_AWARE",
    "MATCH_DIRECT_BOOT_UNAWARE",
    "GET_ACTIVITIES",
    "GET_META_DATA",
    "GET_PROVIDERS",
    "GET_PERMISSIONS",
    "GET_SERVICES",
    "GET_RECEIVERS",
];

pub struct Installed {
    pub pkg: Obj,
    pub summary: Obj,
    pub app: Obj,
    pub launcher: Obj,
    pub destinations: Vec<Obj>,
    pub services: Vec<Obj>,
    pub receivers: Vec<Obj>,
    pub providers: Vec<Obj>,
    pub declared: Vec<String>,
    pub routes: Routes,
    pub entry: Option<Obj>,
    pub split_proof: String,
}
pub(super) fn declarations(
    vm: &Vm,
    parsed: &Obj,
    name: &str,
    declared: &mut Vec<String>,
) -> Result<Vec<(Obj, Obj)>> {
    let mut activities = Vec::new();
    let mut seen = BTreeSet::new();
    for (key, kind) in [
        ("activities", "ActivityInfo"),
        ("receivers", "ActivityInfo"),
        ("services", "ServiceInfo"),
        ("providers", "ProviderInfo"),
    ] {
        let records = vm.field(parsed, key, "Ljava/util/ArrayList;")?;
        for record in vm.contents(&records, 4096)? {
            let info = vm.field(&record, "info", &format!("Landroid/content/pm/{kind};"))?;
            let class = vm.label(&info, "name")?;
            ensure!(
                vm.label(&info, "packageName")? == name
                    && !class.is_empty()
                    && class.encode_utf16().count() <= 255,
                "invalid component owner or class"
            );
            if vm.maybe(&info, "processName")?.is_none() {
                vm.set_name(&info, "processName", name)?
            }
            // The settings directory also contains disabled declarations.
            if seen.insert(class.clone()) {
                declared.push(class)
            }
            ensure!(
                declared.len() <= installer::MAX_COMPONENTS as usize,
                "too many component declarations"
            );
            if key == "activities" {
                activities.push((record, info))
            }
        }
    }
    Ok(activities)
}

fn restore_implicit(vm: &Vm, parsed: &Obj, pkg: &Obj) -> Result<()> {
    let permissions = vm.strings_field(pkg, "requestedPermissions")?;
    if permissions.is_empty() {
        return Ok(());
    }
    let implicit = vm.field(parsed, "implicitPermissions", "Ljava/util/ArrayList;")?;
    let names = vm
        .contents(&implicit, 4096)?
        .iter()
        .map(|x| vm.text(x))
        .collect::<Result<BTreeSet<_>>>()?;
    let flag = vm.constant(
        "android/content/pm/PackageInfo",
        "REQUESTED_PERMISSION_IMPLICIT",
    )?;
    let mut bits = vm.integers(&vm.field(pkg, "requestedPermissionsFlags", "[I")?)?;
    ensure!(bits.len() == permissions.len(), "permission flags length");
    for (i, p) in permissions.into_iter().enumerate() {
        if names.contains(&p) {
            bits[i] |= flag
        }
    }
    vm.set(pkg, "requestedPermissionsFlags", "[I", o(&vm.ints(&bits)?))
}

impl Installed {
    pub fn parse(vm: &Vm, spec: &Spec) -> Result<Self> {
        let name = spec.get("package")?;
        ensure!(
            !name.is_empty()
                && name.len() <= 255
                && name.split('.').all(|part| !part.is_empty()
                    && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')),
            "invalid package id"
        );
        let dir = format!("/data/app/{name}");
        let apk = format!("{dir}/base.apk");
        spec.check("sha256", &apk)?;
        vm.log(&format!("Parsing {apk}"))?;
        let entry = spec.entry(vm)?;
        let cluster = spec.opt("split_count").unwrap_or("0").parse::<usize>()?;
        ensure!(cluster <= 16, "split count");
        let (source, method) = if cluster == 0 {
            (&apk, "parseMonolithicPackage")
        } else {
            (&dir, "parsePackage")
        };
        let file = vm.construct(
            "java/io/File",
            "(Ljava/lang/String;)V",
            &[o(&vm.string(source)?)],
        )?;
        let parsed = vm.object(
            &vm.empty(PARSER)?,
            method,
            "(Ljava/io/File;I)Landroid/content/pm/PackageParser$Package;",
            &[o(&file), n(0)],
        )?;
        let app = vm.field(
            &parsed,
            "applicationInfo",
            "Landroid/content/pm/ApplicationInfo;",
        )?;
        let flags = vm.num(&app, "flags")?;
        ensure!(
            vm.label(&parsed, "packageName")? == name
                && vm.label(&app, "packageName")? == name
                && vm.num(&app, "targetSdkVersion")? == spec.num("target")?
                && vm.flag(&app, "enabled")?
                && flags & vm.constant(APP_INFO, "FLAG_HAS_CODE")? != 0,
            "manifest identity"
        );
        if vm.maybe(&app, "processName")?.is_none() {
            vm.set_name(&app, "processName", name)?
        }
        ensure!(
            vm.label(&app, "processName")? == name,
            "unsupported global process"
        );
        let mut declared = Vec::new();
        let records = declarations(vm, &parsed, name, &mut declared)?;
        let routes = Routes::resolve(vm, spec, &records, entry.as_ref())?;
        vm.set_num(&app, "uid", spec.num("uid")?)?;
        vm.set_num(
            &app,
            "flags",
            flags | vm.constant(APP_INFO, "FLAG_INSTALLED")?,
        )?;
        vm.set_name(&app, "nativeLibraryDir", &format!("{dir}/lib/arm64"))?;
        if spec.is("native") {
            vm.set_name(&app, "primaryCpuAbi", "arm64-v8a")?
        }
        for (setter, path) in [
            ("setCodePath", &dir),
            ("setResourcePath", &dir),
            ("setBaseCodePath", &apk),
            ("setBaseResourcePath", &apk),
        ] {
            vm.void(
                &app,
                setter,
                "(Ljava/lang/String;)V",
                &[o(&vm.string(path)?)],
            )?
        }
        let split_proof = if cluster > 0 {
            splits::install(vm, spec, &parsed, &app, &dir, cluster)?
        } else {
            String::new()
        };
        vm.void(&app, "initForUser", "(I)V", &[n(0)])?;
        // Android's original verifier also enforces signer equality for splits.
        vm.static_void(
            PARSER,
            "collectCertificates",
            "(Landroid/content/pm/PackageParser$Package;Z)V",
            &[o(&parsed), z(false)],
        )?;
        let mut options = 0;
        for flag in PACKAGE_FLAGS {
            options |= vm.constant("android/content/pm/PackageManager", flag)?
        }
        let generate = |flags| {
            vm.factory(PARSER,"generatePackageInfo","(Landroid/content/pm/PackageParser$Package;Landroid/apex/ApexInfo;I)Landroid/content/pm/PackageInfo;",&[o(&parsed),nil(),n(flags)])
        };
        let pkg = generate(options)?;
        let installed = vm.field(
            &pkg,
            "applicationInfo",
            "Landroid/content/pm/ApplicationInfo;",
        )?;
        ensure!(
            vm.long(&pkg, "getLongVersionCode", "()J", &[])?
                == spec.get("version")?.parse::<i64>()?
                && vm.num(&installed, "uid")? == spec.num("uid")?
                && vm.label(&installed, "sourceDir")? == apk,
            "installed package metadata"
        );
        let data = vm.label(&installed, "dataDir")?;
        if cluster > 0 {
            ensure!(
                vm.strings_field(&app, "splitNames")? == vm.strings_field(&pkg, "splitNames")?,
                "installed split names"
            );
            for key in ["splitSourceDirs", "splitPublicSourceDirs"] {
                ensure!(
                    vm.strings_field(&app, key)? == vm.strings_field(&installed, key)?,
                    "installed split path"
                )
            }
        }
        restore_implicit(vm, &parsed, &pkg)?;
        let activities = vm.entries(&pkg, "activities", "android/content/pm/ActivityInfo")?;
        let services = vm.entries(&pkg, "services", "android/content/pm/ServiceInfo")?;
        let receivers = vm.entries(&pkg, "receivers", "android/content/pm/ActivityInfo")?;
        let providers = vm.entries(&pkg, "providers", "android/content/pm/ProviderInfo")?;
        splits::verify_components(
            vm,
            spec,
            &installed,
            activities
                .iter()
                .chain(&services)
                .chain(&receivers)
                .chain(&providers)
                .cloned(),
        )?;
        let mut launcher = None;
        for info in &activities {
            if vm.label(info, "name")? == spec.get("launcher")? {
                ensure!(
                    launcher.replace(info.clone()).is_none(),
                    "ambiguous launch component"
                )
            }
        }
        let launcher = launcher.context("missing installed launch activity")?;
        // A flat PackageInfo containing thousands of components cannot fit
        // in a single Android Binder reply. Keep the complete parsed arrays
        // for local lookups and ask the platform to produce a summary for
        // ordinary package queries. Signing/permission fields are retained.
        let summary = if declared.len() > installer::MAX_INLINE_COMPONENTS as usize {
            let mut flags = options;
            for key in [
                "GET_ACTIVITIES",
                "GET_RECEIVERS",
                "GET_SERVICES",
                "GET_PROVIDERS",
            ] {
                flags &= !vm.constant("android/content/pm/PackageManager", key)?;
            }
            let compact = generate(flags)?;
            restore_implicit(vm, &parsed, &compact)?;
            compact
        } else {
            pkg.clone()
        };
        // ApplicationInfo metadata can include a whole SDK configuration.
        // A basic component query must not duplicate that Bundle for every
        // activity, receiver and service. Preserve each component's own
        // metadata and the complete app identity used for bindApplication.
        if declared.len() > installer::MAX_INLINE_COMPONENTS as usize {
            let basic = vm.construct(
                APP_INFO,
                "(Landroid/content/pm/ApplicationInfo;)V",
                &[o(&installed)],
            )?;
            vm.set(&basic, "metaData", "Landroid/os/Bundle;", nil())?;
            for component in activities
                .iter()
                .chain(&receivers)
                .chain(&services)
                .chain(&providers)
            {
                vm.set(
                    component,
                    "applicationInfo",
                    "Landroid/content/pm/ApplicationInfo;",
                    o(&basic),
                )?;
            }
        }
        let destinations =
            tasks::destinations(vm, &launcher, &activities, vm.num(&installed, "uid")?)?;
        vm.log(&format!("Parsed {name} data_dir={data}"))?;
        Ok(Self {
            pkg,
            summary,
            app: installed,
            launcher,
            destinations,
            services,
            receivers,
            providers,
            declared,
            routes,
            entry,
            split_proof,
        })
    }

    pub fn local_providers(&self, vm: &Vm) -> Result<Vec<Obj>> {
        let mut components = BTreeMap::new();
        let mut authorities = BTreeSet::from(["settings".to_owned()]);
        let mut local = Vec::new();
        let package = vm.label(&self.pkg, "packageName")?;
        for info in &self.providers {
            if !vm.flag(info, "enabled")? {
                continue;
            }
            let authority = vm.label(info, "authority")?;
            let name = vm.label(info, "name")?;
            let owner = vm.field(
                info,
                "applicationInfo",
                "Landroid/content/pm/ApplicationInfo;",
            )?;
            let process = vm.label(info, "processName")?;
            let local_process = process == package;
            let private_process = process
                .strip_prefix(&package)
                .and_then(|suffix| suffix.strip_prefix(':'))
                .is_some_and(|suffix| !suffix.is_empty() && !suffix.contains(':'));
            ensure!(
                package == vm.label(info, "packageName")?
                    && (local_process || private_process)
                    && vm.num(&owner, "uid")? == vm.num(&self.app, "uid")?
                    && (1..=255).contains(&name.len())
                    && authority.len() <= 511,
                "unsupported provider identity or process"
            );
            // Merged manifests can repeat the same provider, with metadata
            // only on the first entry. Keep that instance and its permissions.
            // A second component with new authorities or process is a conflict.
            let identity = (process, authority.clone());
            if let Some(previous) = components.get(&name) {
                ensure!(previous == &identity, "conflicting provider identity");
                continue;
            }
            components.insert(name, identity);
            // A package can include multiple SDK providers claiming the
            // same name. Android assigns each authority to its first owner.
            // Reserve even deferred names, never replacing system settings.
            let mut accepted = Vec::new();
            for id in authority.split(';') {
                ensure!(
                    (1..=255).contains(&id.len())
                        && id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                        && id != "settings",
                    "invalid or reserved provider authority"
                );
                if authorities.insert(id.into()) {
                    accepted.push(id);
                }
            }
            // No cross-process handle or lookup is published, including for
            // an exported provider that runs in a private process.
            if !local_process {
                println!("APK_PROVIDER_DEFERRED process=private");
                continue;
            }
            if accepted.is_empty() {
                continue;
            }
            let granted = accepted.join(";");
            if granted != authority {
                vm.set_name(info, "authority", &granted)?;
            }
            ensure!(
                local.len() < installer::MAX_PROVIDERS as usize,
                "too many local providers"
            );
            local.push((std::cmp::Reverse(vm.num(info, "initOrder")?), info.clone()));
        }
        // initOrder ties retain manifest order.
        local.sort_by_key(|(order, _)| *order);
        Ok(local.into_iter().map(|(_, info)| info).collect())
    }
}
