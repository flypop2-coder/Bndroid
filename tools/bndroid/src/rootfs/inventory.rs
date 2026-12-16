//! Validate the frozen set of runtime files, including System.loadLibrary
//! edges that are absent from ELF DT_NEEDED. Never infer system dependencies
//! from the libraries an application happens to ship.
use super::{Catalog, MIB, json, ustar, verified};
use crate::{
    boot::{Work, flags},
    contract::SERVICE_JARS,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const TRAFFIC: &str = "/apex/com.android.tethering/lib64/libframework-connectivity-tiramisu-jni.so";
const SERVICE: &[&str] = &[
    "/system/bin/servicemanager",
    "/system/lib64/libbinder_ndk.so",
];
const CONTEXTS: &[&str] = &[
    "/system/etc/init/servicemanager.rc",
    "/system/etc/selinux/plat_service_contexts",
    "/system_ext/etc/selinux/system_ext_service_contexts",
];
const CRYPTO: &str = "/apex/com.android.conscrypt/lib64/libjavacrypto.so";
const APK_JNI: &[&str] = &[
    "/system/lib64/libjnigraphics.so",
    "/system/lib64/libstdc++.so",
    "/system/lib64/libsoundpool.so",
    "/system/lib64/libmedia_jni.so",
    "/system/lib64/libaudioeffect_jni.so",
    "/system/lib64/libcamera2ndk.so",
    "/system/lib64/libaaudio.so",
    "/system/lib64/libOpenSLES.so",
    "/system/lib64/libOpenMAXAL.so",
    "/apex/com.android.os.statsd/lib64/libstats_jni.so",
    "/apex/com.android.tethering/lib64/libframework-connectivity-jni.so",
];
const FONTS: &[&str] = &[
    "/system/etc/fonts.xml",
    "/system/etc/font_fallback.xml",
    "/system/etc/permissions/platform.xml",
    "/system/fonts/Roboto-Regular.ttf",
    "/system/fonts/RobotoFlex-Regular.ttf",
    "/system/fonts/DroidSansMono.ttf",
    "/system/fonts/NotoSerif-Regular.ttf",
    "/system/fonts/NotoSerif-Bold.ttf",
    "/system/fonts/NotoSerif-Italic.ttf",
    "/system/fonts/NotoSerif-BoldItalic.ttf",
    "/system/fonts/NotoSansSymbols-Regular-Subsetted.ttf",
    "/system/fonts/NotoColorEmoji.ttf",
    "/system/fonts/NotoSansCJK-Regular.ttc",
    "/system/fonts/NotoNaskhArabic-Regular.ttf",
    "/system/fonts/NotoNaskhArabic-Bold.ttf",
    "/system/fonts/NotoNaskhArabicUI-Regular.ttf",
    "/system/fonts/NotoNaskhArabicUI-Bold.ttf",
    "/system/fonts/NotoSansHebrew-Regular.ttf",
    "/system/fonts/NotoSansHebrew-Bold.ttf",
    "/system/fonts/NotoSansThai-Regular.ttf",
    "/system/fonts/NotoSansThai-Bold.ttf",
    "/system/fonts/NotoSansThaiUI-Regular.ttf",
    "/system/fonts/NotoSansThaiUI-Bold.ttf",
    "/system/fonts/NotoSansDevanagari-VF.ttf",
    "/system/fonts/NotoSansDevanagariUI-VF.ttf",
];
const ROOTS: &str = "/apex/com.android.conscrypt/cacerts/";
const LIMIT: usize = 512 * MIB;
pub(super) const PLATFORM: &str = "system/etc/permissions/platform.xml";

fn expected_apk_inputs() -> Vec<String> {
    APK_JNI
        .iter()
        .map(|v| v.to_string())
        .chain(flags::locations().map(|(s, _)| s))
        .chain(FONTS.iter().map(|v| v.to_string()))
        .collect()
}

fn dependencies<'a>(source: &'a Value, entries: &[&'a str]) -> Result<()> {
    let mut pending = entries.to_vec();
    let mut visited = BTreeSet::new();
    while let Some(path) = pending.pop() {
        if !visited.insert(path) {
            continue;
        }
        ensure!(
            source["files"][path].is_object(),
            "missing runtime dependency {path}"
        );
        for entry in source["dependencies"][path]
            .as_array()
            .with_context(|| format!("missing dependency list for {path}"))?
        {
            pending.push(entry.as_str().context("invalid dependency path")?);
        }
    }
    Ok(())
}

fn hash(value: &Value) -> Result<&str> {
    let text = value.as_str().context("missing SHA-256")?;
    ensure!(
        text.len() == 64
            && text
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "invalid SHA-256"
    );
    Ok(text)
}

fn certificates(source: &Value, image: &str) -> Result<()> {
    let payload = hash(&source["activitythread"]["apex_payloads"]["com.android.conscrypt"])?;
    ensure!(
        source["activitythread"]["source_image_sha256"] == image
            && source["apk"]["apex_payloads"]["com.android.conscrypt"] == payload,
        "mismatched certificate store source"
    );
    let files = source["files"]
        .as_object()
        .context("missing Android files")?;
    let mut records = BTreeMap::new();
    for (path, item) in files {
        let Some(name) = path.strip_prefix(ROOTS) else {
            continue;
        };
        let (key, index) = name
            .split_once('.')
            .context("invalid root certificate name")?;
        let size = item["size"].as_u64().context("missing root size")?;
        ensure!(
            key.len() == 8
                && key
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && (1..=2).contains(&index.len())
                && index.bytes().all(|v| v.is_ascii_digit())
                && (1..=32768).contains(&size)
                && item["source_path"] == path.as_str()
                && item["source_image_sha256"] == image,
            "invalid Android factory certificate {name}"
        );
        records.insert(path, format!("{path} {size} {}\n", hash(&item["sha256"])?));
    }
    let count = records.len();
    ensure!(
        (1..=256).contains(&count),
        "missing or oversized factory CA set"
    );
    let digest = crate::digest(records.into_values().collect::<String>().as_bytes());
    ensure!(
        source["apk"]["cacerts"]
            == json!({"count":count,"files_sha256":digest,"payload_sha256":payload}),
        "factory CA digest differs from extraction"
    );
    Ok(())
}

fn check(source: &Value, work: Work, mapped: bool, apk_inputs: &[String]) -> Result<()> {
    if !work.framework() {
        return Ok(());
    }
    let files = &source["files"];
    ensure!(
        source["framework"].is_object() && files["/system/etc/init/netbpfload.rc"].is_object(),
        "re-extract local inputs with --include-framework"
    );
    dependencies(source, &[TRAFFIC])?;
    if work == Work::Framework {
        return Ok(());
    }
    ensure!(
        source["services"].is_object() && CONTEXTS.iter().all(|p| files[*p].is_object()),
        "missing verified inputs from extract-android-services.py"
    );
    dependencies(source, SERVICE)?;
    if !work.thread() {
        return Ok(());
    }
    ensure!(
        source["activitythread"].is_object(),
        "missing ActivityThread inputs"
    );
    dependencies(source, &[CRYPTO])?;
    if !work.app() {
        return Ok(());
    }
    dependencies(source, APK_JNI)?;
    let image = hash(&source["services"]["source_image_sha256"])?;
    ensure!(
        source["apk"]["source_image_sha256"] == image
            && source["apk"]["inputs"] == json!(apk_inputs)
            && apk_inputs
                .iter()
                .all(|p| files[p]["source_image_sha256"] == image),
        "missing or mixed system image inputs, run extract-activitythread-inputs.py --include-apk"
    );
    for (path, _) in flags::locations() {
        ensure!(
            files[&path]["source_path"] == path,
            "flag source path differs from receipt"
        );
    }
    if mapped {
        certificates(source, image)?;
    }
    Ok(())
}

pub(super) fn contract(source: &Value, work: &Path) -> Result<Value> {
    let contract = json(&work.join("activitythread-contract.json"))?;
    let mut hashes = BTreeMap::new();
    for path in SERVICE_JARS {
        hashes.insert(path, hash(&source["files"][path]["sha256"])?);
    }
    ensure!(
        contract["sha256"] == hashes[SERVICE_JARS[0]] && contract["sources"] == json!(hashes),
        "ActivityThread contract differs from frozen Framework"
    );
    Ok(contract)
}

fn aliases(catalog: &mut Catalog) -> Result<()> {
    for name in ["libc.so", "libm.so", "libdl.so", "libdl_android.so"] {
        let alias = format!("system/lib64/{name}");
        let target = format!("apex/com.android.runtime/lib64/bionic/{name}");
        let copy = catalog.files.remove(&alias);
        let primary = catalog
            .files
            .get(&target)
            .with_context(|| format!("missing Bionic file {target}"))?;
        ensure!(
            copy.as_ref().is_none_or(|other| other == primary),
            "alias differs from {target}"
        );
        catalog.aliases.insert(alias, format!("/{target}"));
    }
    Ok(())
}

pub(super) fn read(runtime: &Path, work: Work, mapped: bool) -> Result<(Catalog, Value)> {
    let source = json(&runtime.join("art-provenance.json"))?;
    let list = expected_apk_inputs();
    check(&source, work, mapped, &list)?;
    let apk_files = list.into_iter().collect::<BTreeSet<_>>();
    let destinations = flags::locations().collect::<BTreeMap<_, _>>();
    let mut catalog = Catalog::default();
    let mut left = LIMIT;
    for (name, record) in source["files"]
        .as_object()
        .context("missing source files")?
    {
        let path = name
            .strip_prefix('/')
            .context("expected an absolute Android path")?;
        ustar::name(path)?;
        if name.starts_with(ROOTS) && !mapped {
            continue;
        }
        let bytes = verified(&runtime.join("root").join(path), record, left)?;
        left -= bytes.len();
        if work.app() || !apk_files.contains(name) {
            let dest = destinations.get(name).map(String::as_str).unwrap_or(path);
            catalog.add(dest, bytes)?;
        }
    }
    for name in ["linker64", "libc.so", "libm.so", "libdl.so"] {
        let record = &source["source"]["files"][name];
        verified(&runtime.join(name), record, 8 * MIB)?;
    }
    ensure!(
        source["source"]["files"]
            .as_object()
            .is_some_and(|m| m.len() == 4),
        "unexpected Bionic inputs"
    );
    for (name, destination) in [
        ("ld.config.txt", "linkerconfig/ld.config.txt"),
        (
            "ld.art.config.txt",
            "linkerconfig/com.android.art/ld.config.txt",
        ),
        ("apex-info-list.xml", "apex/apex-info-list.xml"),
    ] {
        if name == "apex-info-list.xml" && !work.framework() {
            continue;
        }
        let record = &source["metadata_files"][name];
        ensure!(
            record["path"] == format!("/{destination}"),
            "missing frozen namespace metadata {name}"
        );
        catalog.add(destination, verified(&runtime.join(name), record, 4 * MIB)?)?;
    }
    aliases(&mut catalog)?;
    Ok((catalog, source))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graph_contains_all_nodes_and_can_have_cycles() {
        let mut source = json!({"files":{"a":{},"b":{}},"dependencies":{"a":["b"],"b":["a"]}});
        assert!(dependencies(&source, &["a"]).is_ok());
        source["dependencies"]["b"] = json!(["c"]);
        assert!(dependencies(&source, &["a"]).is_err());
    }
    #[test]
    fn no_stale_alias_overrides_android() -> Result<()> {
        let mut tree = Catalog::default();
        for name in ["libc.so", "libm.so", "libdl.so", "libdl_android.so"] {
            tree.add(
                &format!("apex/com.android.runtime/lib64/bionic/{name}"),
                vec![1],
            )?;
        }
        tree.add("system/lib64/libc.so", vec![2])?;
        assert!(aliases(&mut tree).is_err());
        Ok(())
    }
    #[test]
    fn all_android_flag_inputs_are_accounted_for() {
        let entries = expected_apk_inputs();
        assert_eq!(entries.len(), 132);
        assert_eq!(entries.iter().collect::<BTreeSet<_>>().len(), entries.len());
    }
}
