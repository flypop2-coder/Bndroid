//! APK-specific overlays. Only an admitted package can add app files.
//! The scenario adapter deals in numbered byte snapshots. It cannot choose
//! host paths for the reader or overwrite verified system payloads.
use super::{Catalog, MIB, arguments::identity, inventory::PLATFORM, json, read, ustar};
use crate::{
    boot::{flags, permissions},
    digest,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::{Command, Stdio},
};

const PROPS: &str = "system/etc/bndroid-package.properties";
const SAMPLE: &str = "system/etc/bndroid-aconfig.tsv";
const PREVIEW: &str = "system/preview.apk";
const SPLITS: &str = "system/etc/bndroid-splits.bin";
const DEX: &str = "system/p.dex";

fn factory(tree: &Catalog, source: &Value) -> Result<flags::Factory> {
    let mut wire = Vec::new();
    for (_, path) in flags::locations() {
        let blob = tree
            .files
            .get(&path)
            .with_context(|| format!("missing {path}"))?;
        ensure!(blob.len() <= MIB, "oversized factory input");
        wire.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        wire.extend_from_slice(blob);
    }
    let factory = flags::prepare(&wire)?;
    ensure!(
        serde_json::to_value(&factory.facts)? == source["apk"]["aconfig"],
        "unexpected Android factory flags"
    );
    Ok(factory)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Staged {
    package: Value,
    order: Vec<String>,
    private_services: bool,
    uses_webview: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Session {
    app: Staged,
    peer: Option<Staged>,
}

fn stage(
    work: &Path,
    receipt: &Value,
    permissions: &[u8],
    pair: bool,
) -> Result<(Overlay, Option<Overlay>)> {
    let dir = tempfile::Builder::new()
        .prefix("guest-files-")
        .tempdir_in(work)?;
    let path = dir.path();
    let props = &receipt["boot_properties"];
    let request = json!({
        "contract":receipt["activitythread_contract"],
        "timezone":props["persist.sys.timezone"],"locale":props["persist.sys.locale"],
    });
    fs::write(path.join("request.json"), serde_json::to_vec(&request)?)?;
    fs::write(path.join("splits.bin"), permissions)?;
    let adapter =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/android_session_files.py");
    let status = Command::new("python3")
        .arg(adapter)
        .arg(work)
        .arg(path)
        .stdin(Stdio::null())
        .status()?;
    ensure!(status.success(), "unable to stage APK session inputs");
    let plan: Session = serde_json::from_value(json(&path.join("files.json"))?)?;
    ensure!(pair == plan.peer.is_some(), "unexpected peer configuration");
    let mut remaining = 672 * MIB;
    let app = plan
        .app
        .verify(path, "app", 10000, permissions, &mut remaining)?;
    let peer = plan
        .peer
        .map(|p| p.verify(path, "peer", 10001, permissions, &mut remaining))
        .transpose()?;
    Ok((app, peer))
}

struct Overlay {
    private_services: bool,
    uses_webview: bool,
    name: String,
    package: Value,
    files: BTreeMap<String, Vec<u8>>,
}

fn allowed(name: &str, key: &str) -> bool {
    let app = format!("data/app/{name}/");
    if let Some(relative) = key.strip_prefix(&app) {
        return relative == "base.apk"
            || relative
                .strip_prefix("split_")
                .and_then(|s| s.strip_suffix(".apk"))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            || relative
                .strip_prefix("lib/arm64/")
                .is_some_and(|v| !v.contains('/') && v.ends_with(".so"));
    }
    matches!(
        key,
        PROPS
            | PREVIEW
            | SPLITS
            | DEX
            | "system/etc/bndroid-contacts.bin"
            | "system/etc/bndroid-document.bin"
            | "system/etc/bndroid-obb-main"
            | "system/etc/bndroid-obb-patch"
            | "system/etc/bndroid-obb-main.path"
            | "system/etc/bndroid-obb-patch.path"
    ) || key
        .strip_prefix("system/etc/bndroid-pick-")
        .is_some_and(|name| {
            name.len() == 5 && name.ends_with(".bin") && matches!(name.as_bytes()[0], b'0'..=b'7')
        })
        || key
            .strip_prefix("storage/emulated/0/Pictures/Bndroid/Photo_")
            .is_some_and(|name| {
                name.split_once('.').is_some_and(|(i, ext)| {
                    matches!(ext, "png" | "webp" | "jpg" | "gif")
                        && i.len() == 2
                        && i.parse::<usize>().is_ok_and(|n| (1..=8).contains(&n))
                })
            })
}

impl Staged {
    fn verify(
        self,
        dir: &Path,
        label: &str,
        uid: u32,
        permissions: &[u8],
        remaining: &mut usize,
    ) -> Result<Overlay> {
        let package = self.package;
        let fields = identity(&package)?.fields()?;
        let name = &fields[0];
        let fingerprints = package["inputs"]
            .as_object()
            .context("missing APK snapshot hashes")?;
        ensure!(
            package["uid"] == uid
                && self.order.len() == fingerprints.len()
                && self.order.len() <= 640
                && self.order.windows(2).all(|p| p[0] < p[1]),
            "invalid APK file inventory"
        );
        let mut files = BTreeMap::new();
        for (index, key) in self.order.into_iter().enumerate() {
            ensure!(allowed(name, &key), "unexpected application path {key}");
            let bytes = read(&dir.join(format!("{label}-{index}")), *remaining)?;
            *remaining -= bytes.len();
            ensure!(
                fingerprints.get(&key).and_then(Value::as_str) == Some(&digest(&bytes)),
                "APK snapshot changed during staging: {key}"
            );
            ustar::insert(&mut files, &key, bytes)?;
        }
        let base = format!("data/app/{name}/base.apk");
        ensure!(
            fingerprints.get(&base) == Some(&package["sha256"])
                && files.get(DEX).is_some_and(|b| b.starts_with(b"dex\n"))
                && files.get(SPLITS).is_some_and(|data| data == permissions)
                && files.get(PROPS).is_some_and(|p| p.ends_with(b"\n"))
                && files.contains_key(PREVIEW) == package["screen"].is_string(),
            "incorrect APK, permission parcel or preview payload"
        );
        Ok(Overlay {
            private_services: self.private_services,
            uses_webview: self.uses_webview,
            name: name.to_owned(),
            package,
            files,
        })
    }
}

impl Overlay {
    fn pair(&mut self, other: &Self) -> Result<()> {
        let title = other.package["pair_title"]
            .as_str()
            .context("missing peer title")?;
        ensure!(
            self.name != other.name
                && !title.is_empty()
                && title
                    .bytes()
                    .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'+' | b'/' | b'=')),
            "invalid peer identity"
        );
        self.files
            .get_mut(PROPS)
            .context("missing app properties")?
            .extend_from_slice(format!("peer={}\npeer_title={title}\n", other.name).as_bytes());
        Ok(())
    }
    fn install(
        mut self,
        tree: &mut Catalog,
        factory: &flags::Factory,
        secondary: bool,
    ) -> Result<Value> {
        let props = self
            .files
            .get_mut(PROPS)
            .context("missing package properties")?;
        props.extend_from_slice(
            format!(
                "aconfig_sha256={}\naconfig_count={}\n",
                factory.facts.sample_sha256, factory.facts.samples
            )
            .as_bytes(),
        );
        self.package["inputs"][PROPS] = json!(digest(props));
        self.package["inputs"][SAMPLE] = json!(factory.facts.sample_sha256);
        self.package["aconfig"] = serde_json::to_value(&factory.facts)?;
        for (mut path, bytes) in self.files {
            if secondary {
                if matches!(path.as_str(), PROPS | PREVIEW) {
                    path = format!(
                        "system/peer/{}",
                        path.rsplit('/').next().context("missing file name")?
                    );
                } else if !path.starts_with(&format!("data/app/{}/", self.name)) {
                    ensure!(
                        matches!(path.as_str(), DEX | SPLITS)
                            && tree.files.get(&path) == Some(&bytes),
                        "unexpected or different shared peer input {path}"
                    );
                    continue;
                }
            }
            tree.add(&path, bytes)?;
        }
        Ok(self.package)
    }
}

pub(super) fn install(
    tree: &mut Catalog,
    receipt: &mut Value,
    work: &Path,
    mapped: bool,
    pair: bool,
) -> Result<()> {
    let facts = factory(tree, &receipt["source"])?;
    let permissions = permissions::compile(
        tree.files
            .get(PLATFORM)
            .context("missing platform permissions")?,
        &facts.defaults,
    )?;
    let (mut first, mut second) = stage(work, receipt, &permissions, pair)?;
    ensure!(
        mapped == first.package.get("tcp").is_some(),
        "inconsistent network configuration"
    );
    if mapped {
        first.package["cacerts"] = receipt["source"]["apk"]["cacerts"].clone();
    }
    let automatic = first.package["screen"] == "window"
        && !pair
        && std::env::var_os("BNDROID_APK_PROFILE").is_none();
    let webview = match std::env::var("BNDROID_QEMU_WEBVIEW").ok().as_deref() {
        Some("1") => true,
        Some("0") => false,
        None | Some("auto") => {
            automatic && first.uses_webview && super::webview::available(receipt)
        }
        _ => anyhow::bail!("BNDROID_QEMU_WEBVIEW must be auto, 1 or 0"),
    };
    if webview {
        ensure!(
            first.package["screen"].is_string() && !pair,
            "local WebView requires a single displayed app"
        );
        super::webview::add(tree, receipt, work)?;
    }
    let workers = match std::env::var("BNDROID_QEMU_WORKERS").ok().as_deref() {
        Some("1") => true,
        Some("0") => false,
        None | Some("auto") => automatic && first.private_services,
        _ => anyhow::bail!("BNDROID_QEMU_WORKERS must be auto, 1 or 0"),
    };
    if workers {
        ensure!(
            first.package["screen"].is_string() && !pair,
            "private services require a single displayed application"
        );
        first
            .files
            .get_mut(PROPS)
            .context("missing package properties")?
            .extend_from_slice(b"workers=1\n");
        first.package["workers"] = json!(bndr_sm::workers::SLOTS);
    }
    if let Some(peer) = &mut second {
        first.pair(peer)?;
        peer.pair(&first)?;
        tree.directories
            .push(format!("data/app/{}/lib/arm64", peer.name));
    }
    tree.directories
        .extend(["data/user/0", "data/user_de/0", "data/data"].map(String::from));
    tree.directories
        .push(format!("data/app/{}/lib/arm64", first.name));
    // Native text engines cannot use Android's fonts.xml. Keep their
    // directory cache in the owning app's temporary storage so re-opening
    // subtitle renderers does not scan the full CJK collection each time.
    let fonts = br#"<?xml version="1.0"?>
<fontconfig>
  <dir>/system/fonts</dir>
  <cachedir prefix="xdg">fontconfig</cachedir>
  <alias><family>sans-serif</family><prefer><family>Roboto</family></prefer></alias>
  <alias><family>serif</family><prefer><family>Noto Serif</family></prefer></alias>
  <alias><family>monospace</family><prefer><family>Droid Sans Mono</family></prefer></alias>
</fontconfig>"#;
    tree.add("system/etc/fonts.conf", fonts.to_vec())?;
    let mut package = first.install(tree, &facts, false)?;
    if let Some(peer) = second {
        package["peer"] = peer.install(tree, &facts, true)?;
        package["pair_recents"] = json!(true);
        package["pair_quick"] = json!(true);
    }
    tree.add(SAMPLE, facts.probe.into_bytes())?;
    if receipt.get("webview").is_some() {
        package["webview"] = json!("com.google.android.webview");
    }
    receipt["apk_sha256"] = package["sha256"].clone();
    receipt["package"] = package;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn app_namespace_excludes_boot_files_and_other_uids() {
        let owner = "org.bndroid.local";
        for key in [
            "data/app/org.bndroid.local/base.apk",
            "data/app/org.bndroid.local/lib/arm64/libsample.so",
            "system/etc/bndroid-pick-0.bin",
            "storage/emulated/0/Pictures/Bndroid/Photo_01.jpg",
        ] {
            assert!(allowed(owner, key));
        }
        for key in [
            "system/bin/other",
            "system/lib64/libbndroid_stage.so",
            "system/etc/bndroid-aconfig.tsv",
            "data/app/org.bndroid.other/base.apk",
            "system/etc/bndroid-pick-8.bin",
            "system/peer/preview.apk",
            "data/app/org.bndroid.local/lib/arm64/other/lib.so",
        ] {
            assert!(!allowed(owner, key));
        }
    }
}
