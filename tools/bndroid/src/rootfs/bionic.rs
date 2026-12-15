//! Minimal linker64 input set used by the dynamic Bionic process checks.
use super::{Catalog, MIB, arm64, json, read, receipt, verified};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{collections::BTreeMap, fs, path::Path};

const LIMIT: usize = 8 * MIB;
pub fn bionic(runtime: &Path, probe: &Path, output: &Path) -> Result<()> {
    let source = json(&runtime.join("provenance.json"))?;
    let mut catalog = Catalog::default();
    for name in ["linker64", "libc.so", "libm.so", "libdl.so"] {
        let data = verified(&runtime.join(name), &source["files"][name], LIMIT)?;
        ensure!(arm64(&data), "expected arm64 ELF {name}");
        if name != "linker64" {
            catalog.add(
                &format!("apex/com.android.runtime/lib64/bionic/{name}"),
                data,
            )?;
        }
    }
    for (name, target) in [
        ("dynamic-probe", "system/bin/dynamic-probe"),
        ("libbndroidplugin.so", "system/lib64/libbndroidplugin.so"),
    ] {
        let bytes = read(&probe.join(name), LIMIT)?;
        ensure!(arm64(&bytes), "invalid arm64 input {name}");
        catalog.add(target, bytes)?;
    }
    let mut data = vec![0u8; 8192];
    data[..4].copy_from_slice(b"BNDR");
    data[8191] = 0x5a;
    catalog.add("system/etc/runtime-data", data)?;
    catalog
        .aliases
        .insert("system/etc/runtime-link".into(), "runtime-data".into());
    let hashes = catalog
        .files
        .iter()
        .map(|(key, bytes)| (key, crate::digest(bytes)))
        .collect::<BTreeMap<_, _>>();
    fs::create_dir_all(output.parent().context("expected output directory")?)?;
    let (_, hash) = catalog.publish(output, LIMIT)?;
    receipt(
        output,
        &json!({
            "source":source,
            "rootfs_sha256":hash,
            "files":hashes,
            "runtime_binaries_in_git":false,
        }),
    )?;
    println!(
        "BIONIC_ROOTFS_BUILD_OK files={} path={}",
        catalog.count(),
        output.display()
    );
    Ok(())
}
