//! Owned service binaries, DEX workloads and generated system overlays.
//! An existing verified file is never silently replaced by a local file.
use super::{Catalog, MIB, arguments, arm64, read};
use crate::{
    boot::{self, Work},
    digest,
    packages::checked_zip,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    io::{Cursor, Read},
    path::Path,
};

const DEX: &str = "system/framework/bndroid-probe.dex";
const MANAGED: &str = "data/app/bndroid.runtime/base.apk";
const STAGE: &str = "system/lib64/libbndroid_stage.so";
const OVERLAY: &str = "product/etc/selinux/product_service_contexts";
const PUBLIC: &str = "system/etc/public.libraries.txt";
const LIBRARY: &str = "lib/arm64-v8a/libbndroidjni.so";

/// Inspect one snapshot of the exact APK going into the archive, including
/// the ZIP CRCs, unique names and both loose compile-time reference outputs.
fn verify_managed(apk: &[u8], dex: &[u8], library: &[u8]) -> Result<()> {
    let mut zip = checked_zip(
        Cursor::new(apk),
        1024,
        "invalid or duplicate managed APK members",
    )?;
    let mut left = 64 * MIB;
    let mut found = (false, false);
    for index in 0..zip.len() {
        let mut file = zip.by_index(index)?;
        ensure!(file.size() <= left as u64, "oversized managed APK");
        let mut data = Vec::new();
        let size = file.size() as usize;
        (&mut file).take((size + 1) as u64).read_to_end(&mut data)?;
        ensure!(data.len() == size, "invalid managed APK size");
        left -= size;
        match file.name() {
            "classes.dex" => found.0 = data == dex,
            LIBRARY => found.1 = data == library,
            _ => {}
        }
    }
    ensure!(
        found == (true, true),
        "APK payload differs from the owned DEX/JNI build"
    );
    Ok(())
}

fn publish(tree: &mut Catalog, receipt: &mut Value, name: &str, bytes: Vec<u8>) -> Result<()> {
    receipt["owned_inputs_sha256"][format!("/{name}")] = Value::String(digest(&bytes));
    tree.add(name, bytes)
}

fn services(
    tree: &mut Catalog,
    receipt: &mut Value,
    dir: &Path,
    work: Work,
    screen: bool,
) -> Result<()> {
    let (names, service) = if work.thread() {
        (
            ["bndroid-app-manager", "activitythread-client"],
            "bndroid.application u:object_r:bndroid_application_service:s0\n",
        )
    } else {
        (
            ["bndroid-runtime-service", "service-bridge-client"],
            "bndroid.runtime u:object_r:bndroid_runtime_service:s0\n",
        )
    };
    for name in names {
        let data = read(&dir.join(name), 16 * MIB)?;
        ensure!(arm64(&data), "invalid AArch64 service {name}");
        publish(tree, receipt, &format!("system/bin/{name}"), data)?;
    }
    let mut overlay = service.to_owned();
    if work.app() && screen {
        overlay.push_str("bndroid.preview u:object_r:bndroid_preview_service:s0\n");
        overlay.push_str("mapper/bndroid u:object_r:hal_graphics_allocator_service:s0\n");
        let mapper = read(&dir.join("libbndroid_mapper.so"), 2 * MIB)?;
        ensure!(
            arm64(&mapper) && mapper[16..18] == [3, 0],
            "invalid graphics mapper"
        );
        publish(tree, receipt, "vendor/lib64/hw/mapper.bndroid.so", mapper)?;
        let graphics = read(&dir.join("libbndroid_graphics.so"), 2 * MIB)?;
        ensure!(
            arm64(&graphics) && graphics[16..18] == [3, 0],
            "invalid software EGL driver"
        );
        tree.directories.push("vendor/lib64/egl".into());
        publish(
            tree,
            receipt,
            "vendor/lib64/egl/libGLES_bndroid.so",
            graphics,
        )?;
        let hal = br#"<manifest version="9.0" type="device">
            <hal format="aidl"><name>android.hardware.graphics.allocator</name>
                <version>2</version><fqname>IAllocator/default</fqname></hal>
            <hal format="native"><name>mapper</name><fqname>@5.0/bndroid</fqname></hal>
        </manifest>"#;
        publish(tree, receipt, "vendor/etc/vintf/manifest.xml", hal.to_vec())?;
    }
    publish(tree, receipt, OVERLAY, overlay.into_bytes())
}

pub(super) fn add(
    tree: &mut Catalog,
    receipt: &mut Value,
    dex_path: &Path,
    work: Work,
    screen: bool,
) -> Result<()> {
    let dir = dex_path.parent().context("invalid DEX path")?;
    if !work.thread() {
        let path = match work {
            Work::Client => dir.join("framework-service.dex"),
            Work::Managed => dir.join("managed.dex"),
            _ if work.framework() => dir.join("framework.dex"),
            _ => dex_path.to_owned(),
        };
        let dex = read(&path, 16 * MIB)?;
        ensure!(dex.starts_with(b"dex\n"), "expected a standard DEX input");
        receipt["dex_sha256"] = Value::String(digest(&dex));
        if work == Work::Managed {
            let apk = read(&dir.join("managed.apk"), 32 * MIB)?;
            let library = read(&dir.join("libbndroidjni.so"), 16 * MIB)?;
            verify_managed(&apk, &dex, &library)?;
            receipt["apk_sha256"] = Value::String(digest(&apk));
            tree.add("system/lib64/libbndroidjni.so", library)?;
            tree.add(MANAGED, apk)?;
        } else {
            tree.add(DEX, dex)?;
        }
    }
    if let Some(path) = arguments::executable(work) {
        let name = path.rsplit('/').next().context("missing ABI filename")?;
        let file = dir.join(name.strip_prefix("art-").unwrap_or(name));
        tree.add(&path[1..], read(&file, 16 * MIB)?)?;
    }
    if work == Work::Launch {
        tree.add(
            "system/bin/launch-probe",
            read(&dir.join("launch-probe"), 16 * MIB)?,
        )?;
    }
    if work.binder() || work.thread() {
        services(tree, receipt, dir, work, screen)?;
    }
    let libraries = boot::public_libraries(
        &tree
            .files
            .keys()
            .filter(|p| p.starts_with("system/lib64/"))
            .cloned()
            .collect(),
        work.app(),
    )?;
    if work.app() {
        publish(tree, receipt, PUBLIC, libraries.into_bytes())?;
        let stage = read(&dir.join("libbndroid_stage.so"), 16 * MIB)?;
        ensure!(
            arm64(&stage) && stage[16..18] == [3, 0],
            "missing AArch64 package stage"
        );
        publish(tree, receipt, STAGE, stage)?;
    } else {
        tree.add(PUBLIC, libraries.into_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};
    #[test]
    fn managed_apk_must_match_both_compilers() -> Result<()> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [("classes.dex", b"code"), (LIBRARY, b"rust")] {
            zip.start_file(name, SimpleFileOptions::default())?;
            zip.write_all(data)?;
        }
        let apk = zip.finish()?.into_inner();
        verify_managed(&apk, b"code", b"rust")?;
        assert!(verify_managed(&apk, b"code", b"changed").is_err());
        assert!(verify_managed(&apk, b"wrong", b"rust").is_err());
        Ok(())
    }
}
