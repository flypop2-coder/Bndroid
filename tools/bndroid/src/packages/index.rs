//! Read the supported BuildApksResult subset. An index can narrow a selection
//! but can never override the verified package name or a signed split identity.
use super::{
    target::{Dimension::*, compatible},
    wire::{INVALID, UNSUPPORTED, parse},
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MAX_TOC: usize = 512 * 1024;
const INCOMPATIBLE: &str = "No APK variant for this device";

#[derive(Debug, Serialize)]
pub struct Selection {
    pub package: String,
    pub variant: u32,
    pub paths: BTreeMap<String, String>,
    pub skipped: usize,
}

fn word<'a>(bytes: &'a [u8], max: usize, extra: &str) -> Result<&'a str> {
    ensure!(
        !bytes.is_empty()
            && bytes.len() <= max
            && bytes
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || extra.contains(char::from(*b))),
        INVALID
    );
    Ok(std::str::from_utf8(bytes)?)
}
fn module_name(raw: &[u8]) -> Result<&str> {
    let name = word(raw, 64, "_")?;
    ensure!(name.as_bytes()[0].is_ascii_alphabetic(), INVALID);
    Ok(name)
}
struct Group<'a> {
    name: &'a str,
    dependencies: BTreeSet<&'a str>,
    paths: BTreeMap<String, String>,
    standalone: bool,
}
fn group<'a>(
    data: &'a [u8],
    available: &BTreeSet<String>,
    seen: &mut BTreeSet<&'a str>,
    locale: &str,
) -> Result<Group<'a>> {
    let group = parse(data, &[1, 2], &[], &[2])?;
    let info = parse(group.get(1), &[1, 4, 5], &[2, 3, 6, 7], &[4])?;
    let name = module_name(info.get(1))?;
    ensure!(
        info.int(6) <= 2 && info.int(7) <= 1 && info.int(3) == 0 && info.int(2) <= 1,
        UNSUPPORTED
    );
    let enabled = compatible(info.get(5), &[(1, Sdk)], locale)?.enabled
        && info.int(6) != 2
        && info.int(2) == 0;
    let dependencies = info
        .all(4)
        .iter()
        .map(|s| module_name(s))
        .collect::<Result<_>>()?;
    let mut paths = BTreeMap::new();
    let (mut master, mut standalone, mut needs_abi, mut has_abi) = (false, false, false, false);
    for apk in group.all(2) {
        let fields = parse(apk, &[1, 2, 3, 4, 10], &[], &[])?;
        let path = word(fields.get(2), 256, "_./+-")?;
        ensure!(
            path.len() > 4
                && path.ends_with(".apk")
                && seen.insert(path)
                && available.contains(path)
                && fields.has(3) != fields.has(4),
            INVALID
        );
        if !enabled {
            continue;
        }
        let choice = compatible(
            fields.get(1),
            &[(1, Abi), (3, Language), (4, Density), (5, Sdk)],
            locale,
        )?;
        needs_abi |= choice.has_abi;
        if !choice.enabled {
            continue;
        }
        has_abi |= choice.has_abi;
        let mut split = "";
        if fields.has(4) {
            ensure!(name == "base" && paths.is_empty(), INVALID);
            standalone = true;
            master = true;
        } else {
            let meta = parse(fields.get(3), &[1], &[2], &[])?;
            ensure!(!standalone && meta.int(2) <= 1, INVALID);
            if !meta.get(1).is_empty() {
                split = word(meta.get(1), 255, "_.")?
            }
            if meta.int(2) == 1 {
                if name == "base" && split == "base" {
                    split = ""
                }
                ensure!(
                    !master && split == if name == "base" { "" } else { name },
                    INVALID
                );
                master = true;
            } else {
                let config = if name == "base" {
                    split
                } else {
                    split
                        .strip_prefix(name)
                        .and_then(|v| v.strip_prefix('.'))
                        .context(INVALID)?
                };
                ensure!(config.starts_with("config.") && config.len() > 7, INVALID);
            }
        }
        paths.insert(path.to_owned(), split.to_owned());
    }
    ensure!(
        !enabled || (master && (!needs_abi || has_abi)),
        INCOMPATIBLE
    );
    Ok(Group {
        name,
        dependencies,
        paths,
        standalone,
    })
}

pub fn select(data: &[u8], available: &BTreeSet<String>, locale: &str) -> Result<Selection> {
    ensure!(
        (1..=MAX_TOC).contains(&data.len())
            && available.len() <= 128
            && super::valid_locale(locale),
        INVALID
    );
    let root = parse(data, &[1, 2, 4, 5, 8], &[], &[1, 8])?;
    let package = if root.get(4).is_empty() {
        String::new()
    } else {
        let text = word(root.get(4), 255, "_.")?;
        ensure!(
            text.len() >= 2 && text.as_bytes()[0].is_ascii_alphabetic(),
            INVALID
        );
        text.to_owned()
    };
    let mut candidates = BTreeMap::new();
    for raw in root.all(1) {
        let variant = parse(raw, &[1, 2, 4], &[3], &[2])?;
        if compatible(variant.get(1), &[(1, Sdk), (2, Abi), (3, Density)], locale)?.enabled {
            ensure!(
                candidates.insert(variant.int(3), variant).is_none(),
                INVALID
            );
        }
    }
    let (variant, selected) = candidates.pop_last().context(INCOMPATIBLE)?;
    let groups = selected.all(2);
    let mut seen = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut modules = BTreeMap::new();
    let mut paths = BTreeMap::new();
    for raw in groups {
        let group = group(raw, available, &mut seen, locale)?;
        ensure!(
            names.insert(group.name) && (!group.standalone || groups.len() == 1),
            INVALID
        );
        if !group.paths.is_empty() {
            paths.extend(group.paths);
            modules.insert(group.name, group.dependencies);
        }
    }
    ensure!(
        modules.contains_key("base")
            && modules
                .values()
                .all(|deps| deps.iter().all(|name| modules.contains_key(name))),
        INCOMPATIBLE
    );
    let splits = paths.values().map(String::as_str).collect::<BTreeSet<_>>();
    ensure!(splits.len() == paths.len() && splits.contains(""), INVALID);
    Ok(Selection {
        package,
        variant,
        skipped: available.len() - paths.len(),
        paths,
    })
}
