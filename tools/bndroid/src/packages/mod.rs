//! Produce one immutable, signed installation set for either runtime.
mod archive;
pub(crate) use archive::{arm64_shared_object, checked_zip};
mod container;
mod index;
mod manifest;
mod sdk;
pub(crate) mod signers;
mod snapshot;
mod target;
mod wire;
pub use container::Expansion;
pub use index::{Selection, select};
pub use manifest::Module;
pub use sdk::Identity;
pub use snapshot::{Snapshot, capture};

use anyhow::{Context, Result, ensure};
use container::Contents;
use manifest::{Manifest, Types};
use sdk::{Inspector, Tools};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

const MIB: u64 = 1024 * 1024;
#[derive(Debug, Copy, Clone, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Guest,
    Sdk,
}
impl Profile {
    fn is_guest(self) -> bool {
        matches!(self, Self::Guest)
    }
    fn limits(self, budget: u64) -> ProfileLimits {
        let (archive, unpacked, installed) = match self {
            // Large media clients pack more assets than native code. Keep the
            // total installed and decompressed limits independent of APK size.
            Self::Guest => (512 * MIB, 1024 * MIB, 640 * MIB),
            Self::Sdk => (1024 * MIB, 3072 * MIB, 1024 * MIB),
        };
        ProfileLimits {
            profile: self,
            archive: if self.is_guest() {
                budget.min(archive)
            } else {
                archive
            },
            packed: budget.min(archive),
            unpacked,
            installed,
        }
    }
}
struct ProfileLimits {
    profile: Profile,
    archive: u64,
    packed: u64,
    unpacked: u64,
    installed: u64,
}

pub fn valid_package(name: &str) -> bool {
    name.len() <= 223
        && name.contains('.')
        && name.split('.').all(|part| {
            !part.is_empty()
                && part.as_bytes()[0].is_ascii_alphabetic()
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub source: PathBuf,
    pub folder: PathBuf,
    pub tools: PathBuf,
    pub locale: String,
    pub profile: Profile,
    pub remaining: u64,
    pub expansions: bool,
}
#[derive(Debug, Serialize)]
pub struct Part {
    #[serde(flatten)]
    pub module: Module,
    #[serde(flatten)]
    pub file: Snapshot,
    pub manifest: PathBuf,
}
#[derive(Debug, Serialize)]
pub struct Package {
    pub identity: Identity,
    pub signers: Vec<String>,
    pub install_sha256: String,
    pub base: Snapshot,
    pub listing: PathBuf,
    pub manifest: PathBuf,
    pub isolated: bool,
    pub private_services: bool,
    pub uses_webview: bool,
    pub parts: Vec<Part>,
    pub expansions: Vec<Expansion>,
    pub libraries: BTreeMap<String, Snapshot>,
    pub selection: Option<Selection>,
    pub unpacked: u64,
    pub installed: u64,
}

fn save(path: &Path, data: &str) -> Result<()> {
    use std::io::Write;
    fs::File::create_new(path)?.write_all(data.as_bytes())?;
    Ok(())
}

fn digest(base: &str, parts: &[Part], isolated: bool) -> String {
    if parts.is_empty() {
        return base.to_owned();
    }
    let modules = parts.iter().any(|p| p.module.kind != "config");
    let mut record = format!("{base}\n");
    if modules {
        writeln!(record, "modules-v1={}", u8::from(isolated)).unwrap()
    }
    for part in parts {
        let id = &part.module;
        write!(record, "{}={}", id.name, part.file.sha256).unwrap();
        if modules {
            write!(record, ":{}:{}", id.kind, id.parent).unwrap()
        }
        record.push('\n');
    }
    crate::digest(record.as_bytes())
}

fn choose(contents: &Contents, tools: &impl Inspector) -> Result<usize> {
    if let Some(base) = contents.base {
        return Ok(base);
    }
    let mut index = None;
    for (i, item) in contents.members.iter().enumerate() {
        let xml = tools.xml(&item.snapshot.path)?;
        if Manifest::parse(&xml)?.is_base() {
            ensure!(index.replace(i).is_none(), "Multiple APK variants");
        }
    }
    index.context("Multiple APK variants")
}

impl Selection {
    fn verify(&self, identity: &Identity, member: &str, split: &str) -> Result<()> {
        ensure!(
            (self.package.is_empty() || self.package == identity.package)
                && self.paths.get(member).is_some_and(|s| s == split),
            "APK device index mismatch"
        );
        Ok(())
    }
}

impl Request {
    pub fn stage(&self) -> Result<Package> {
        self.verify(&Tools {
            directory: &self.tools,
            work: &self.folder,
        })
    }
    fn verify(&self, inspector: &impl Inspector) -> Result<Package> {
        let limits = self.profile.limits(self.remaining);
        let work = &self.folder;
        let mut staged =
            Contents::stage(&self.source, work, &self.locale, &limits, self.expansions)?;
        let index = choose(&staged, inspector)?;
        let base = staged.members.remove(index);
        let mut signers = inspector.signers(&base.snapshot.path, None)?;
        signers.sort_unstable();
        let listing = inspector.listing(&base.snapshot.path)?;
        let identity = Identity::parse(&listing, self.profile)?;
        if let Some(index) = &staged.index {
            index.verify(&identity, &base.original, "")?
        }
        for obb in &staged.expansion {
            obb.verify(&identity.package, identity.version)?
        }
        let base_xml = inspector.xml(&base.snapshot.path)?;
        let manifest = Manifest::parse(&base_xml)?;
        let isolated = manifest.base()?;
        let mut private_services = manifest.private_services(&identity.package);
        let mut types = Types::default();
        manifest.declarations(&mut types)?;
        let mut libraries = BTreeMap::new();
        let mut uses_webview =
            self.profile.is_guest() && base.materialize(work, true, &mut libraries)?;
        let mut parts = BTreeMap::new();
        for (i, item) in staged.members.into_iter().enumerate() {
            let mut signer = inspector.signers(&item.snapshot.path, Some(identity.minimum))?;
            signer.sort_unstable();
            ensure!(signers == signer, "Mismatched split signers");
            let xml = inspector.xml(&item.snapshot.path)?;
            let tree = Manifest::parse(&xml)?;
            let module = tree.split(&identity.package, identity.version)?;
            tree.declarations(&mut types)?;
            private_services |= tree.private_services(&identity.package);
            item.check_code(module.kind)?;
            if let Some(index) = &staged.index {
                index.verify(&identity, &item.original, &module.name)?
            }
            if self.profile.is_guest() {
                uses_webview |= item.materialize(work, false, &mut libraries)?;
            }
            let path = work.join(format!("split-{i}.xmltree"));
            save(&path, &xml)?;
            let name = module.name.clone();
            let part = Part {
                module,
                file: item.snapshot,
                manifest: path,
            };
            ensure!(
                parts.insert(name, part).is_none(),
                "Duplicate split or native library"
            );
        }
        types.check()?;
        manifest::graph(parts.values().map(|v| &v.module))?;
        let parts = parts.into_values().collect::<Vec<_>>();
        let install_sha256 = digest(&base.snapshot.sha256, &parts, isolated);
        let listing_path = work.join("base.badging");
        let manifest_path = work.join("base.xmltree");
        save(&listing_path, &listing)?;
        save(&manifest_path, &base_xml)?;
        Ok(Package {
            identity,
            signers,
            install_sha256,
            base: base.snapshot,
            listing: listing_path,
            manifest: manifest_path,
            isolated,
            private_services,
            uses_webview,
            parts,
            expansions: staged.expansion,
            libraries,
            selection: staged.index,
            unpacked: staged.unpacked,
            installed: staged.installed,
        })
    }
}
