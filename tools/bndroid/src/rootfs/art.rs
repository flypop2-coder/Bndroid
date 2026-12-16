//! Plan and publish an immutable ART image. The result is self-contained
//! except for the private boot identity supplied to reusable APK kernels.
use super::{
    Catalog, MIB, application, arguments, inventory, json, payload, publish, read, receipt,
};
use crate::{
    boot::{Work, properties},
    digest,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

const SMALL: usize = 96 * MIB;
const STANDARD: usize = 320 * MIB;
const LARGE: usize = 352 * MIB;
const EXPANDED: usize = 640 * MIB;
const EXTENDED: usize = 960 * MIB;
// The provider and its shared library add about 225 MiB to the archive.
// Select the extra space only for a verified, offline WebView session.
const WEBVIEW_LARGE: usize = EXTENDED + 256 * MIB;
fn capacity(bytes: usize, work: Work) -> Result<usize> {
    let budget = if !work.framework() {
        SMALL
    } else if !work.app() || bytes <= STANDARD {
        STANDARD
    } else if bytes <= LARGE {
        LARGE
    } else if bytes <= EXPANDED {
        EXPANDED
    } else {
        EXTENDED
    };
    ensure!(
        bytes <= budget,
        "rootfs exceeds the selected runtime profile capacity"
    );
    Ok(budget)
}
fn image_capacity(bytes: usize, work: Work, record: &Value) -> Result<usize> {
    if bytes > EXTENDED && work.app() && record.get("webview").is_some() {
        ensure!(bytes <= WEBVIEW_LARGE, "WebView archive too large");
        return Ok(WEBVIEW_LARGE);
    }
    let normal = capacity(bytes, work)?;
    if record["package"].get("seed").is_some() {
        ensure!(work.app(), "unexpected initial files");
        return Ok(normal.max(EXPANDED));
    }
    Ok(normal)
}
fn check_count(count: usize, work: Work, mapped: bool) -> Result<()> {
    // The guest adds the interpreter, two devices, three Binder domains,
    // fourteen proc entries and four CPU nodes. Launch profiles also publish
    // thirteen security interface entries in the same fixed-size catalog.
    const BASE: usize = 1 + 2 + 3 + 14 + 4;
    const LAUNCH: usize = BASE + 13;
    let (reserved, limit) = if mapped || work.app() {
        (LAUNCH, bndr_sm::ROOTFS_NODES)
    } else if work.framework() {
        (
            if work == Work::Framework {
                BASE
            } else {
                LAUNCH
            },
            512,
        )
    } else {
        (BASE, 128)
    };
    ensure!(
        count <= limit - reserved,
        "rootfs exceeds catalog capacity (files={count} reserved={reserved} limit={limit})"
    );
    Ok(())
}

fn active(key: &str) -> bool {
    env::var_os(key).is_some_and(|v| !v.is_empty())
}
fn local_zone() -> Option<String> {
    let zone = Path::new("/etc/localtime").canonicalize().ok()?;
    let name = zone.to_str()?.split_once("/zoneinfo/")?.1;
    (!name.is_empty()).then(|| name.to_owned())
}

type BootProperties = (BTreeMap<String, String>, BTreeSet<String>);
fn properties(
    tree: &mut Catalog,
    result: &mut Value,
    work: Work,
    mode: &str,
) -> Result<BootProperties> {
    if !work.framework() && work != Work::Properties {
        return Ok(BootProperties::default());
    }
    let source = result["source"]["source"]["package_properties"]
        .as_str()
        .context("missing SDK properties")?;
    let mut session = properties::Session {
        source: source.to_owned(),
        profile: work.profile(mode),
        zone: None,
        local: None,
        locale: None,
        activity: false,
        screen: false,
    };
    let tzdata = if work.app() {
        session.local = local_zone();
        session.zone = env::var("BNDROID_ANDROID_TIMEZONE").ok();
        session.locale = env::var("BNDROID_ANDROID_LOCALE").ok();
        session.activity = env::var("BNDROID_APK_ACTIVITY").is_ok_and(|s| s == "1");
        session.screen = active("BNDROID_APK_SCREEN");
        tree.files
            .get("apex/com.android.tzdata/etc/tz/tzdata")
            .context("missing tzdata")?
            .as_slice()
    } else {
        &[]
    };
    let (values, mutable) = session.prepare(tzdata)?;
    result["boot_properties"] = serde_json::to_value(&values)?;
    Ok((values, mutable))
}

fn bind(result: &mut Value, launch: &str) -> Result<String> {
    let package = &mut result["package"];
    let identity = arguments::identity(package)?.record()?;
    package["boot_identity_sha256"] = json!(digest(identity.as_bytes()));
    package["launch_policy_sha256"] = json!(digest(launch.as_bytes()));
    if let Some(peer) = package.get_mut("peer") {
        let record = arguments::identity(peer)?.record()?;
        peer["boot_identity_sha256"] = json!(digest(record.as_bytes()));
    }
    Ok(identity)
}

pub fn art(runtime: &Path, dex: &Path, output: &Path, mode: &str) -> Result<()> {
    let work = Work::parse(mode)?;
    let dir = dex.parent().context("missing session directory")?;
    let mapped = work.app() && active("BNDROID_APK_TCP");
    let reusable = work.app() && env::var("BNDROID_APK_STATIC_LAUNCH").as_deref() != Ok("1");
    let (mut tree, source) = inventory::read(runtime, work, mapped)?;
    tree.directories.extend(
        [
            "data",
            "data/dalvik-cache",
            "system/etc",
            "apex/com.android.tzdata",
        ]
        .map(String::from),
    );
    let mut result = json!({"mode":mode,"aliases":tree.aliases,
        "namespace_mode":"verified source global and ART linker configuration"});
    if work.thread() {
        result["activitythread_contract"] = inventory::contract(&source, dir)?;
        result["application_entry_class"] = json!("android.app.ActivityThread");
        result["apk_bound"] = json!(false);
    }
    result["source"] = source;
    let (mut props, mut mutable) = properties(&mut tree, &mut result, work, mode)?;
    payload::add(
        &mut tree,
        &mut result,
        dex,
        work,
        active("BNDROID_APK_SCREEN"),
    )?;
    if work.app() {
        application::install(
            &mut tree,
            &mut result,
            dir,
            mapped,
            active("BNDROID_APK_PAIR"),
        )?;
        if result.get("webview").is_some() {
            // WebView reads its command line only on development builds.
            // Only the embedding APK can receive explicitly mapped routes.
            // The isolated renderer has no network grant or debug service.
            props.insert("ro.build.type".into(), "userdebug".into());
            result["boot_properties"]["ro.build.type"] = json!("userdebug");
        }
    }
    // Even a small WebView host can hold the engine, injected scripts
    // and a large Activity tree on the same managed heap. Keep the
    // property area, VM arguments and session receipt in agreement.
    if !props.is_empty() {
        if let Some(size) = result["package"]["installed_bytes"].as_u64()
            && (size >= (128 * MIB) as u64 || result.get("webview").is_some())
            && let Some(heap) = props.get_mut("dalvik.vm.heapsize")
        {
            *heap = if size >= (384 * MIB) as u64 && result.get("webview").is_some() {
                "224m"
            } else if size >= (384 * MIB) as u64 {
                "192m"
            } else {
                "128m"
            }
            .to_owned();
            result["boot_properties"]["dalvik.vm.heapsize"] = json!(heap);
            let startup_burst = heap == "224m" && result["package"].get("workers").is_some();
            // Use AndroidRuntime properties for the cache bounds instead of
            // enlarging the app_process bootstrap stack for every worker.
            for (key, value) in [
                ("dalvik.vm.jitinitialsize", "64K"),
                ("dalvik.vm.jitmaxsize", "8M"),
            ] {
                mutable.insert(key.into());
                props.insert(key.into(), value.into());
                result["boot_properties"][key] = json!(value);
            }
            // ART reserves twice the heap for copying and another heap
            // for large objects. The 3 GiB guest's low arena has 832 MiB
            // including the boot image. Give the startup burst room to
            // grow without increasing the low-address reservation.
            if startup_burst {
                for (key, value) in [
                    ("dalvik.vm.heapstartsize", "32m"),
                    ("dalvik.vm.heapminfree", "16m"),
                    ("dalvik.vm.heapmaxfree", "48m"),
                ] {
                    mutable.insert(key.into());
                    props.insert(key.into(), value.into());
                    result["boot_properties"][key] = json!(value);
                }
            }
        }
        tree.add("dev/__properties__", properties::encode(&props, &mutable)?)?;
    }
    if let Some(raw) = env::var_os("BNDROID_APK_FILES") {
        ensure!(
            work.app()
                && !mapped
                && reusable
                && !active("BNDROID_APK_PAIR")
                && !active("BNDROID_APK_PROFILE")
                && !active("BNDROID_APK_SHARE_OUT"),
            "仅支持离线应用临时数据。"
        );
        let args: Vec<String> =
            serde_json::from_str(raw.to_str().context("invalid app data argument")?)?;
        let package = &mut result["package"];
        let owner = package["package"]
            .as_str()
            .context("missing app data owner")?;
        let (image, info) = crate::app_files::guest(&args, owner, dir)?;
        tree.add(bndr_sm::android_files::IMAGE, image)?;
        package["seed"] = info;
    }
    check_count(tree.count(), work, mapped)?;
    let capacity = image_capacity(tree.size()?, work, &result)?;
    let launch = arguments::compile(&mut result, mode, work, &props, reusable)?;
    let identity = if reusable {
        Some(bind(&mut result, &launch)?)
    } else {
        None
    };
    fs::create_dir_all(output.parent().context("missing output directory")?)?;
    let (size, hash) = tree.publish(output, capacity)?;
    result["rootfs_sha256"] = json!(hash);
    result["rootfs_capacity"] = json!(capacity);
    result["files"] = json!(tree.count());
    result["bytes"] = json!(size);
    publish(&output.with_extension("launch"), launch.as_bytes())?;
    if let Some(record) = identity {
        publish(&output.with_extension("identity"), record.as_bytes())?;
    }
    receipt(output, &result)?;
    println!(
        "ART_ROOTFS_BUILD_OK files={} bytes={size} path={}",
        tree.count(),
        output.display()
    );
    Ok(())
}

/// Bind the kernel cache to the immutable launch policy only. The guest's
/// package identity is carried separately through the temporary session.
pub fn cache_launch(output: &Path, cache: &Path) -> Result<(PathBuf, &'static str)> {
    let source = output.with_extension("launch");
    let launch = read(&source, 65536)?;
    let summary = json(&output.with_extension("json"))?;
    let size = usize::try_from(fs::metadata(output)?.len())?;
    let capacity = image_capacity(size, Work::Application, &summary)?;
    ensure!(
        summary["mode"] == "framework-apk"
            && summary["bytes"] == size
            && summary["rootfs_capacity"] == capacity,
        "rootfs size changed after assembly"
    );
    let hash = digest(&launch);
    if let Some(expected) = summary["package"].get("launch_policy_sha256") {
        ensure!(expected == &hash, "changed launch policy");
        let identity = read(&output.with_extension("identity"), 512)?;
        ensure!(
            summary["package"]["boot_identity_sha256"] == digest(&identity),
            "changed boot identity"
        );
    }
    fs::create_dir_all(cache)?;
    let destination = cache.join(format!("{hash}.launch"));
    if destination.is_symlink()
        || !destination.is_file()
        || read(&destination, 65536).ok().as_ref() != Some(&launch)
    {
        publish(&destination, &launch)?;
    }
    Ok((
        destination,
        match capacity {
            WEBVIEW_LARGE => "apk-webview-large-rootfs",
            EXTENDED => "apk-extended-rootfs",
            EXPANDED => "apk-expanded-rootfs",
            LARGE => "apk-large-rootfs",
            _ => "default",
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capacity_includes_record_padding_and_reserves_kernel_entries() -> Result<()> {
        assert_eq!(capacity(SMALL, Work::Basic)?, SMALL);
        assert!(capacity(SMALL + 1, Work::Basic).is_err());
        assert_eq!(capacity(STANDARD, Work::Thread)?, STANDARD);
        assert!(capacity(STANDARD + 1, Work::Thread).is_err());
        for (size, expected) in [
            (STANDARD, STANDARD),
            (STANDARD + 1, LARGE),
            (LARGE, LARGE),
            (LARGE + 1, EXPANDED),
            (EXPANDED, EXPANDED),
            (EXPANDED + 1, EXTENDED),
            (EXTENDED, EXTENDED),
        ] {
            assert_eq!(capacity(size, Work::Application)?, expected);
        }
        assert!(capacity(EXTENDED + 1, Work::Application).is_err());
        let provider = json!({"webview":{"jitless":true}});
        assert_eq!(
            image_capacity(EXTENDED + 1, Work::Application, &provider)?,
            WEBVIEW_LARGE
        );
        assert!(image_capacity(WEBVIEW_LARGE + 1, Work::Application, &provider).is_err());
        assert!(image_capacity(EXTENDED + 1, Work::Thread, &provider).is_err());
        for (work, tcp, count) in [
            (Work::Basic, false, 104),
            (Work::Framework, false, 488),
            (Work::Thread, false, 475),
            (Work::Application, false, bndr_sm::ROOTFS_NODES - 37),
            (Work::Application, true, bndr_sm::ROOTFS_NODES - 37),
        ] {
            check_count(count, work, tcp)?;
            assert!(check_count(count + 1, work, tcp).is_err());
        }
        Ok(())
    }
    #[test]
    fn modified_launch_and_identity_never_reach_cache() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("rootfs.tar");
        let cache = dir.path().join("cache");
        fs::write(&file, b"test")?;
        fs::write(file.with_extension("launch"), b"args")?;
        fs::write(file.with_extension("identity"), b"id")?;
        receipt(
            &file,
            &json!({"mode":"framework-apk","bytes":4,"rootfs_capacity":STANDARD,
            "package":{"launch_policy_sha256":digest(b"args"),"boot_identity_sha256":digest(b"id")}}),
        )?;
        let (path, variant) = cache_launch(&file, &cache)?;
        assert_eq!(fs::read(&path)?, b"args");
        assert_eq!(variant, "default");
        fs::write(&path, b"damaged")?;
        cache_launch(&file, &cache)?;
        assert_eq!(fs::read(path)?, b"args");
        fs::write(file.with_extension("identity"), b"other")?;
        assert!(cache_launch(&file, &cache).is_err());
        fs::write(file.with_extension("identity"), b"id")?;
        fs::write(file.with_extension("launch"), b"changed")?;
        assert!(cache_launch(&file, &cache).is_err());
        Ok(())
    }
}
