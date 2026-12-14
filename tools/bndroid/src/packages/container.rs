//! Resolve input layout, select one variant and charge every file to its
//! budget. No paths from ZIP metadata become output file names.
use super::{
    ProfileLimits,
    archive::{self, INSTALLED, Member, PACKED, UNPACKED},
    index::{self, MAX_TOC, Selection},
    snapshot::{self, Snapshot, Source},
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const INVALID: &str = "Invalid APK container";
const INVALID_OBB: &str = "Invalid Android expansion file";
const OBB_BUDGET: &str = "APK and expansion files exceed the session budget";
const OVERHEAD: u64 = 4 * 1024 * 1024;
const VARIANTS: &str = "Multiple APK variants";

#[derive(Debug, Serialize)]
pub struct Expansion {
    pub name: String,
    #[serde(flatten)]
    pub file: Snapshot,
}
fn obb_identity(name: &str) -> Result<(&str, u32, &str)> {
    ensure!(name.len() <= 255, INVALID_OBB);
    let name = name.strip_suffix(".obb").context(INVALID_OBB)?;
    let (kind, rest) = name.split_once('.').context(INVALID_OBB)?;
    let (version, package) = rest.split_once('.').context(INVALID_OBB)?;
    ensure!(
        matches!(kind, "main" | "patch")
            && !version.starts_with('0')
            && version.bytes().all(|c| c.is_ascii_digit())
            && super::valid_package(package),
        INVALID_OBB
    );
    let number = version.parse::<u32>().context(INVALID_OBB)?;
    ensure!((1..=i32::MAX as u32).contains(&number), INVALID_OBB);
    Ok((kind, number, package))
}
impl Expansion {
    pub fn verify(&self, package: &str, version: u64) -> Result<()> {
        let (_, published, owner) = obb_identity(&self.name)?;
        ensure!(
            owner == package && u64::from(published) <= version,
            INVALID_OBB
        );
        Ok(())
    }
}
#[derive(Debug, Default)]
pub(super) struct Contents {
    pub members: Vec<Member>,
    pub expansion: Vec<Expansion>,
    pub index: Option<Selection>,
    pub base: Option<usize>,
    pub unpacked: u64,
    pub installed: u64,
}
struct Entry {
    index: usize,
    name: String,
    size: u64,
}

fn classify(source: &Path) -> String {
    source
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn archive(
    source: &Path,
    dir: &Path,
    locale: &str,
    limits: &ProfileLimits,
    expand: bool,
) -> Result<Contents> {
    let kind = classify(source);
    let indexed = kind == "apks";
    let xapk = kind == "xapk" && expand;
    let input = Source::open(source, limits.archive + OVERHEAD, INVALID)?;
    let mut zip = archive::open(input.file.try_clone()?, 128, INVALID)?;
    let mut names = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    let mut apks = Vec::new();
    let mut obbs = Vec::new();
    let mut toc = None;
    let mut remaining = limits.archive;
    let mut overhead = OVERHEAD;
    for i in 0..zip.len() {
        let file = zip.by_index_raw(i).context(INVALID)?;
        let name = file.name();
        let bare = name.strip_suffix('/').unwrap_or(name);
        let directory = name.ends_with('/');
        let mode = file.unix_mode().unwrap_or(0) & 0o170000;
        ensure!(
            archive::canonical(name)
                && !name.contains(':')
                && !name.bytes().any(|c| c < 32)
                && name.len() <= 256
                && names.insert(bare.to_lowercase())
                && !file.encrypted()
                && archive::allowed(file.compression())
                && (mode == 0 || mode == if directory { 0o040000 } else { 0o100000 }),
            INVALID
        );
        let size = file.size();
        if directory {
            ensure!(size == 0, INVALID);
            continue;
        }
        let entry = Entry {
            index: i,
            name: name.to_owned(),
            size,
        };
        if indexed && name.eq_ignore_ascii_case("toc.pb") {
            ensure!(
                name == "toc.pb" && size <= MAX_TOC as u64,
                "Invalid APK device index"
            );
            toc = Some(i);
        }
        match classify(Path::new(name)).as_str() {
            "apk" => {
                ensure!(size != 0, INVALID);
                remaining = remaining.checked_sub(size).context(PACKED)?;
                apks.push(entry);
            }
            "obb" if xapk && name.ends_with(".obb") => {
                let simple = name.rsplit('/').next().context(INVALID_OBB)?;
                let (kind, _, owner) = obb_identity(simple)?;
                ensure!(
                    size != 0
                        && name == format!("Android/obb/{owner}/{simple}")
                        && kinds.insert(kind.to_owned()),
                    INVALID_OBB
                );
                remaining = remaining.checked_sub(size).context(OBB_BUDGET)?;
                obbs.push(Entry {
                    name: simple.to_owned(),
                    ..entry
                });
            }
            "json" | "png" | "webp" | "jpg" | "txt" | "pb" | "xml" | "idsig" => {
                overhead = overhead.checked_sub(size).context(INVALID)?
            }
            _ => bail!("Unsupported APK container payload"),
        }
    }
    ensure!(!apks.is_empty(), INVALID);
    let mut output = Contents::default();
    if let Some(i) = toc {
        let files = apks.iter().map(|p| p.name.clone()).collect();
        let mut bytes = Vec::new();
        zip.by_index(i)
            .context(INVALID)?
            .take((MAX_TOC + 1) as u64)
            .read_to_end(&mut bytes)
            .context(INVALID)?;
        let selected = index::select(&bytes, &files, locale)?;
        apks.retain(|p| selected.paths.contains_key(&p.name));
        output.base = apks.iter().position(|p| selected.paths[&p.name].is_empty());
        output.index = Some(selected);
    }
    let parents = apks
        .iter()
        .map(|p| Path::new(&p.name).parent())
        .collect::<BTreeSet<_>>();
    ensure!(apks.len() <= 17 && parents.len() == 1, VARIANTS);
    if output.base.is_none() {
        output.base = if apks.len() == 1 {
            Some(0)
        } else {
            let bases = apks
                .iter()
                .enumerate()
                .filter(|(_, p)| {
                    matches!(
                        p.name
                            .rsplit('/')
                            .next()
                            .unwrap_or_default()
                            .to_ascii_lowercase()
                            .as_str(),
                        "base.apk" | "base-master.apk"
                    )
                })
                .map(|(i, _)| i)
                .collect::<Vec<_>>();
            ensure!(bases.len() <= 1, VARIANTS);
            bases.first().copied()
        };
    }
    let mut budget = limits.packed;
    for (i, entry) in obbs.into_iter().enumerate() {
        budget = budget.checked_sub(entry.size).context(OBB_BUDGET)?;
        let file = snapshot::copy(
            zip.by_index(entry.index).context(INVALID)?,
            entry.size,
            &dir.join(format!("expansion_{i}.bin")),
        )
        .context(INVALID)?;
        output.expansion.push(Expansion {
            name: entry.name,
            file,
        });
    }
    output.expansion.sort_by(|a, b| a.name.cmp(&b.name));
    for (i, entry) in apks.into_iter().enumerate() {
        budget = budget.checked_sub(entry.size).context(PACKED)?;
        let file = snapshot::copy(
            zip.by_index(entry.index).context(INVALID)?,
            entry.size,
            &dir.join(format!("member_{i:02}.apk")),
        )
        .context(INVALID)?;
        output.add(entry.name, file, limits)?;
    }
    input.confirm()?;
    Ok(output)
}

fn folder(source: &Path, dir: &Path, limits: &ProfileLimits) -> Result<Contents> {
    let mut files = Vec::<PathBuf>::new();
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if classify(&entry.path()) != "apk" {
            continue;
        }
        ensure!(
            files.len() < 17 && entry.file_type()?.is_file(),
            "Invalid APK member"
        );
        files.push(entry.path());
    }
    files.sort();
    let mut output = Contents::default();
    let mut budget = limits.packed;
    ensure!(
        files.iter().any(|p| p.ends_with("base.apk")),
        "Missing base APK"
    );
    for (i, path) in files.into_iter().enumerate() {
        if path.ends_with("base.apk") {
            output.base = Some(i)
        }
        let original = path
            .file_name()
            .and_then(|n| n.to_str())
            .context("Invalid APK member")?;
        let file = snapshot::capture(&path, &dir.join(format!("member_{i:02}.apk")), budget)?;
        budget -= file.size;
        output.add(original.to_owned(), file, limits)?;
    }
    Ok(output)
}
impl Contents {
    fn add(&mut self, original: String, snapshot: Snapshot, limits: &ProfileLimits) -> Result<()> {
        let remaining = limits
            .unpacked
            .checked_sub(self.unpacked)
            .context(UNPACKED)?;
        let member = Member::inspect(original, snapshot, limits.profile, remaining)?;
        self.unpacked += member.unpacked;
        self.installed +=
            member.snapshot.size + member.native.iter().map(|(_, size)| size).sum::<u64>();
        ensure!(self.installed <= limits.installed, INSTALLED);
        self.members.push(member);
        Ok(())
    }
    pub fn stage(
        source: &Path,
        dir: &Path,
        locale: &str,
        limits: &ProfileLimits,
        expand: bool,
    ) -> Result<Self> {
        ensure!(super::valid_locale(locale), "Invalid APK device index");
        let stat = fs::symlink_metadata(source)?;
        ensure!(!stat.is_symlink(), "Invalid APK member");
        ensure!(
            fs::symlink_metadata(dir)?.is_dir(),
            "Invalid staging directory"
        );
        let output = if stat.is_dir() {
            folder(source, dir, limits)?
        } else if matches!(classify(source).as_str(), "apks" | "xapk" | "apkm") {
            archive(source, dir, locale, limits, expand)?
        } else {
            ensure!(classify(source) == "apk", "Invalid APK member");
            let snapshot = snapshot::capture(source, &dir.join("base.apk"), limits.packed)?;
            let mut contents = Contents {
                base: Some(0),
                ..Default::default()
            };
            contents.add(String::from("base.apk"), snapshot, limits)?;
            contents
        };
        let extra = output
            .expansion
            .iter()
            .map(|item| item.file.size)
            .sum::<u64>();
        ensure!(output.installed + extra <= limits.installed, OBB_BUDGET);
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expansion_uses_canonical_owner_and_version() {
        let package = "org.sample.test";
        for kind in ["main", "patch"] {
            let good = format!("{kind}.4.{package}.obb");
            assert_eq!(obb_identity(&good).unwrap(), (kind, 4, package))
        }
        for bad in ["04", "0", "2147483648", "-1", "", "4294967296"] {
            assert!(obb_identity(&format!("main.{bad}.{package}.obb")).is_err())
        }
        for bad in [
            "main.1..obb",
            "main.1.org..bad.obb",
            "other.1.org.test.obb",
            "main.1.org.test.OBB",
        ] {
            assert!(obb_identity(bad).is_err())
        }
    }
}
