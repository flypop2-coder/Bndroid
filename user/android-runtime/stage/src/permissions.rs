//! Read the guest platform's compiled permission metadata. Grants apply
//! to one session, never to the host, and cannot be invented by an APK.
use super::*;
use std::collections::BTreeSet;
const PERMISSION: &str = "android/content/pm/PermissionInfo";
const PACKAGE: &str = "android/content/pm/PackageInfo";
const CONTACTS: [&str; 3] = ["READ_CONTACTS", "WRITE_CONTACTS", "GET_ACCOUNTS"];
const MEDIA: [&str; 3] = [
    "READ_MEDIA_IMAGES",
    "READ_MEDIA_VIDEO",
    "ACCESS_MEDIA_LOCATION",
];
const NS: &str = "http://schemas.android.com/apk/res/android";

#[derive(Default)]
pub struct Grants {
    pub permissions: Vec<(String, Obj)>,
    pub runtime: BTreeSet<String>,
    pub network_state: bool,
    pub detect_recording: bool,
    pub change_network: bool,
    pub loopback: bool,
    pub wake_lock: bool,
    pub foreground: bool,
    pub media_playback: bool,
    pub sync_settings: bool,
    pub sync_stats: bool,
    pub notifications: bool,
    pub contacts: i32,
    pub media: i32,
}

fn platform(vm: &Vm, names: &[String]) -> Result<Vec<(String, Obj)>> {
    let mut requested = names.iter().map(String::as_str).collect::<BTreeSet<_>>();
    let mut out = Vec::new();
    if requested.is_empty() {
        return Ok(out);
    }
    let resources = vm.factory(
        "android/content/res/Resources",
        "getSystem",
        "()Landroid/content/res/Resources;",
        &[],
    )?;
    let assets = vm.object(
        &resources,
        "getAssets",
        "()Landroid/content/res/AssetManager;",
        &[],
    )?;
    let xml = vm.object(
        &assets,
        "openXmlResourceParser",
        "(Ljava/lang/String;)Landroid/content/res/XmlResourceParser;",
        &[o(&vm.string("AndroidManifest.xml")?)],
    )?;
    let ns = vm.string(NS)?;
    let attr = |name| {
        vm.object(
            &xml,
            "getAttributeValue",
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            &[o(&ns), o(&vm.string(name)?)],
        )
    };
    let result = (|| -> Result<()> {
        while !requested.is_empty() {
            match vm.int(&xml, "next", "()I", &[])? {
                1 => break,
                2 if vm.int(&xml, "getDepth", "()I", &[])? == 2
                    && vm.name(&xml, "getName")? == "permission" => {}
                _ => continue,
            }
            let Some(name) = vm.optional(&attr("name")?)? else {
                continue;
            };
            if !requested.remove(name.as_str()) {
                continue;
            }
            let info = vm.empty(PERMISSION)?;
            vm.set_name(&info, "name", &name)?;
            vm.set_name(&info, "packageName", "android")?;
            vm.set(
                &info,
                "group",
                "Ljava/lang/String;",
                o(&attr("permissionGroup")?),
            )?;
            for (key, column, resource) in [
                ("protectionLevel", "protectionLevel", false),
                ("permissionFlags", "flags", false),
                ("label", "labelRes", true),
                ("description", "descriptionRes", true),
                ("icon", "icon", true),
            ] {
                let method = if resource {
                    "getAttributeResourceValue"
                } else {
                    "getAttributeIntValue"
                };
                let value = vm.int(
                    &xml,
                    method,
                    "(Ljava/lang/String;Ljava/lang/String;I)I",
                    &[o(&ns), o(&vm.string(key)?), n(0)],
                )?;
                vm.set_num(&info, column, value)?;
            }
            out.push((name, info));
        }
        Ok(())
    })();
    if !vm.pending() {
        vm.void(&xml, "close", "()V", &[])?
    }
    result?;
    Ok(out)
}

impl Grants {
    pub fn read(vm: &Vm, spec: &Spec, pkg: &Installed) -> Result<Self> {
        let requested = vm.strings_field(&pkg.pkg, "requestedPermissions")?;
        let granted = vm.constant(PACKAGE, "REQUESTED_PERMISSION_GRANTED")?;
        let mut flags = if requested.is_empty() {
            Vec::new()
        } else {
            vm.integers(&vm.field(&pkg.pkg, "requestedPermissionsFlags", "[I")?)?
        };
        ensure!(
            flags.len() == requested.len() && flags.iter().all(|f| f & granted == 0),
            "unexpected permission grant"
        );
        let mut grants = Self {
            permissions: platform(vm, &requested)?,
            ..Self::default()
        };
        let normal = vm.constant(PERMISSION, "PROTECTION_NORMAL")?;
        let dangerous = vm.constant(PERMISSION, "PROTECTION_DANGEROUS")?;
        for (index, name) in requested.iter().enumerate() {
            let Some((_, info)) = grants.permissions.iter().find(|(key, _)| key == name) else {
                continue;
            };
            let level = vm.int(info, "getProtection", "()I", &[])?;
            let Some(short) = name.strip_prefix("android.permission.") else {
                continue;
            };
            if level == normal {
                match short {
                    "ACCESS_NETWORK_STATE" => grants.network_state = true,
                    "DETECT_SCREEN_RECORDING" => grants.detect_recording = true,
                    "CHANGE_NETWORK_STATE" => grants.change_network = true,
                    "INTERNET" => grants.loopback = true,
                    "WAKE_LOCK" => grants.wake_lock = true,
                    "FOREGROUND_SERVICE" if spec.has("screen") => grants.foreground = true,
                    "FOREGROUND_SERVICE_MEDIA_PLAYBACK" if spec.has("screen") => {
                        grants.media_playback = true
                    }
                    "READ_SYNC_SETTINGS" => grants.sync_settings = true,
                    "READ_SYNC_STATS" => grants.sync_stats = true,
                    _ => continue,
                }
            } else if level == dangerous && spec.has("screen") {
                grants.runtime.insert(name.clone());
                if short == "POST_NOTIFICATIONS" && spec.is("notifications") {
                    grants.notifications = true
                } else if let Some(bit) = CONTACTS.iter().position(|key| *key == short)
                    && spec.is("temporary_contacts")
                {
                    grants.contacts |= 1 << bit;
                } else if let Some(bit) = MEDIA.iter().position(|key| *key == short)
                    && spec.has("media_grants")
                    && (bit < 2 || spec.has("album_count"))
                {
                    grants.media |= 1 << bit;
                } else {
                    continue;
                }
            } else {
                continue;
            }
            flags[index] |= granted;
        }
        ensure!(
            !spec.has("tcp_addresses")
                || spec.has("screen") && grants.loopback && !spec.is("temporary_contacts"),
            "unauthorized network policy"
        );
        ensure!(
            !spec.is("notifications") || grants.notifications,
            "missing local notification permission"
        );
        ensure!(
            !spec.is("temporary_contacts") || grants.contacts & 1 != 0,
            "missing contact read permission"
        );
        if spec.has("media_grants") {
            ensure!(
                !spec.has("tcp_addresses")
                    && spec.num("target")? >= 33
                    && grants.media > 0
                    && grants.media == spec.num("media_grants")?,
                "temporary media request"
            );
            if spec.has("album_count") {
                ensure!(
                    pkg.entry.is_none() && grants.media & 1 != 0,
                    "missing album permission"
                );
            } else {
                let ty = vm.name(pkg.entry.as_ref().context("missing entry")?, "getType")?;
                ensure!(
                    spec.has("document_sha256")
                        && (ty.starts_with("image/") && grants.media & 1 != 0
                            || ty.starts_with("video/") && grants.media & 2 != 0),
                    "missing media snapshot permission"
                );
            }
        }
        if !flags.is_empty() {
            vm.set(
                &pkg.pkg,
                "requestedPermissionsFlags",
                "[I",
                o(&vm.ints(&flags)?),
            )?
        }
        let package = spec.get("package")?;
        let prefix = format!("{package}.");
        for info in vm.entries(&pkg.pkg, "permissions", PERMISSION)? {
            let name = vm.label(&info, "name")?;
            if vm.label(&info, "packageName")? == package
                && name.starts_with(&prefix)
                && !grants.permissions.iter().any(|(k, _)| *k == name)
            {
                grants.permissions.push((name, info));
            }
        }
        ensure!(
            grants.permissions.len() <= installer::MAX_PERMISSIONS as usize,
            "permission catalog too large"
        );
        Ok(grants)
    }
}
