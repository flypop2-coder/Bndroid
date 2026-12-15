//! Android 16 factory defaults. The parser only reads the four paired
//! tables from each pinned container. Table references must be reachable
//! exactly once from a bucket, and each value must belong to a named flag.
use crate::digest;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const FILE_LIMIT: usize = 1 << 20;
const LIMIT: usize = 32768;
const MEMBERS: [&str; 4] = ["package.map", "flag.map", "flag.val", "flag.info"];
const INVENTORY: &str = include_str!("android16-flags.tsv");
fn names(kind: &str) -> impl Iterator<Item = &'static str> + '_ {
    INVENTORY
        .lines()
        .filter_map(|s| s.split_once('\t'))
        .filter_map(move |(k, n)| (k == kind).then_some(n))
}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self(data)
    }
    pub fn done(&self) -> bool {
        self.0.is_empty()
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (v, r) = self
            .0
            .split_at_checked(n)
            .context("truncated Android flag storage")?;
        self.0 = r;
        Ok(v)
    }
    fn word(&mut self) -> Result<usize> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?) as usize)
    }
    fn short(&mut self) -> Result<usize> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?) as usize)
    }
    fn name(&mut self) -> Result<&'a str> {
        let size = self.word()?;
        ensure!(
            (1..=512).contains(&size),
            "invalid Android flag name length"
        );
        let value = self.take(size)?;
        ensure!(
            value
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'_' | b'.')),
            "invalid flag name"
        );
        Ok(std::str::from_utf8(value)?)
    }
    /// The host pipe uses four u32-length-prefixed members per container.
    fn member(&mut self) -> Result<&'a [u8]> {
        let n = self.word()?;
        ensure!(n <= FILE_LIMIT, "oversized Android flag storage");
        self.take(n)
    }
    fn group(&mut self) -> Result<[&'a [u8]; 4]> {
        Ok([
            self.member()?,
            self.member()?,
            self.member()?,
            self.member()?,
        ])
    }
}

struct Table<'a> {
    count: usize,
    data: &'a [u8],
    buckets: usize,
    total: usize,
}
impl<'a> Table<'a> {
    fn read(data: &'a [u8], name: &str, tag: u8) -> Result<Self> {
        let mut c = Cursor::new(data);
        ensure!(
            data.len() <= FILE_LIMIT
                && c.word()? == 2
                && c.name()? == name
                && c.take(1)? == [tag]
                && c.word()? == data.len(),
            "unexpected flag storage header for {name}"
        );
        let count = c.word()?;
        let offset = c.word()?;
        ensure!(count <= LIMIT, "too many flags");
        let buckets = if tag >= 2 {
            ensure!(
                offset == data.len() - c.0.len() && c.0.len() == count,
                "invalid flag data"
            );
            if tag == 2 {
                ensure!(c.0.iter().all(|&b| b <= 1), "non-boolean flag")
            }
            0
        } else {
            let nodes = c.word()?;
            ensure!(
                offset == data.len() - c.0.len()
                    && offset < nodes
                    && nodes <= data.len()
                    && (nodes - offset).is_multiple_of(4),
                "invalid map offsets"
            );
            nodes - offset
        };
        Ok(Self {
            count,
            data: c.0,
            buckets,
            total: data.len(),
        })
    }
}
struct Entry<'a> {
    package: usize,
    name: &'a str,
    index: usize,
}
fn map<'a>(data: &'a [u8], name: &str, kind: u8) -> Result<Vec<Entry<'a>>> {
    let table = Table::read(data, name, kind)?;
    let (bucket, records) = table.data.split_at(table.buckets);
    let mut items = Vec::with_capacity(table.count);
    let mut links = BTreeMap::new();
    let mut input = Cursor::new(records);
    for _ in 0..table.count {
        let addr = table.total - input.0.len();
        let (package, name, index) = if kind == 0 {
            let key = input.name()?;
            let id = input.word()?;
            input.take(8)?; // package fingerprint
            (id, key, input.word()?)
        } else {
            let id = input.word()?;
            let key = input.name()?;
            ensure!(input.short()? <= 2, "invalid Android flag type");
            (id, key, input.short()?)
        };
        links.insert(addr, input.word()?);
        items.push(Entry {
            package,
            name,
            index,
        });
    }
    ensure!(input.done(), "trailing map bytes");
    let mut buckets = Cursor::new(bucket);
    while !buckets.done() {
        let mut next = buckets.word()?;
        while next != 0 {
            next = links
                .remove(&next)
                .context("invalid or repeated Android flag link")?;
        }
    }
    ensure!(links.is_empty(), "unreachable Android flag nodes");
    Ok(items)
}
type Flags<'a> = BTreeMap<(&'a str, &'a str), u8>;

fn entries<'a>(name: &str, [packages, flags, values, info]: [&'a [u8]; 4]) -> Result<Flags<'a>> {
    let values = Table::read(values, name, 2)?;
    ensure!(
        Table::read(info, name, 3)?.count == values.count,
        "wrong flag-info count"
    );
    let mut names = BTreeSet::new();
    let mut registry = BTreeMap::new();
    for e in map(packages, name, 0)? {
        ensure!(
            e.index <= values.count
                && names.insert(e.name)
                && registry.insert(e.package, (e.name, e.index)).is_none(),
            "invalid or repeated flag owner"
        );
    }
    let mut seen = BTreeSet::new();
    let mut result = BTreeMap::new();
    for e in map(flags, name, 1)? {
        let &(pkg, start) = registry
            .get(&e.package)
            .context("unregistered flag package")?;
        let pos = start + e.index;
        let &value = values.data.get(pos).context("flag index out of range")?;
        ensure!(
            seen.insert(pos) && result.insert((pkg, e.name), value).is_none(),
            "duplicate flag value or name"
        );
    }
    ensure!(result.len() == values.count, "incomplete Android flag map");
    Ok(result)
}
pub fn one<'a>(name: &str, raw: &'a [u8]) -> Result<Vec<(&'a str, &'a str, u8)>> {
    let mut c = Cursor::new(raw);
    let rows = entries(name, c.group()?)?;
    ensure!(c.done(), "unexpected Android flag tables");
    Ok(rows
        .into_iter()
        .map(|((pkg, flag), v)| (pkg, flag, v))
        .collect())
}

#[derive(Serialize)]
pub struct Factory {
    pub(crate) defaults: BTreeMap<String, bool>,
    pub(crate) probe: String,
    pub(crate) facts: Facts,
}
#[derive(Serialize)]
pub(crate) struct Facts {
    files_sha256: String,
    pub(crate) sample_sha256: String,
    containers: usize,
    flags: usize,
    pub(crate) samples: usize,
}

fn location(platform: bool, name: &str, member: &str) -> (String, String) {
    let origin = if platform {
        format!("/{name}/etc/aconfig/{member}")
    } else {
        format!("/apex/{name}/etc/{member}")
    };
    let target = if member.ends_with(".map") {
        format!("metadata/aconfig/maps/{name}.{member}")
    } else {
        format!("metadata/aconfig/boot/{name}.{}", &member[5..])
    };
    (origin, target)
}

/// Use the same order for the extraction receipt, flag compiler and archive.
pub(crate) fn locations() -> impl Iterator<Item = (String, String)> {
    names("platform")
        .map(|n| (true, n))
        .chain(names("module").map(|n| (false, n)))
        .flat_map(|(platform, n)| MEMBERS.iter().map(move |m| location(platform, n, m)))
}

pub fn prepare(data: &[u8]) -> Result<Factory> {
    let mut cursor = Cursor::new(data);
    let mut defaults = BTreeMap::new();
    let mut probe = String::new();
    let mut samples = BTreeMap::new();
    let required = names("required").collect::<BTreeSet<_>>();
    let mut missing = required.clone();
    let mut files = BTreeMap::new();
    let mut count = 0;
    for (platform, name) in names("platform")
        .map(|n| (true, n))
        .chain(names("module").map(|n| (false, n)))
    {
        count += 1;
        let group = cursor.group()?;
        for (member, blob) in MEMBERS.iter().zip(group) {
            let (origin, target) = location(platform, name, member);
            ensure!(
                files
                    .insert(origin, format!("{target} {}\n", digest(blob)))
                    .is_none(),
                "duplicate container"
            );
        }
        let mut seen = [false; 2];
        for ((owner, key), v) in entries(name, group)? {
            ensure!(
                defaults.insert(format!("{owner}.{key}"), v == 1).is_none(),
                "duplicate Android default"
            );
            if !seen[v as usize] || required.contains(owner) {
                seen[v as usize] = true;
                missing.remove(owner);
                samples.insert((owner, key), v);
            }
        }
    }
    ensure!(
        cursor.done() && missing.is_empty(),
        "unexpected or missing Android flag inputs"
    );
    for ((owner, key), v) in &samples {
        writeln!(probe, "{owner}\t{key}\t{v}")?;
        ensure!(probe.len() <= 65536, "oversized flag sample");
    }
    ensure!(!probe.is_empty(), "empty flag sample");
    let facts = Facts {
        files_sha256: digest(files.into_values().collect::<String>().as_bytes()),
        sample_sha256: digest(probe.as_bytes()),
        containers: count,
        flags: defaults.len(),
        samples: samples.len(),
    };
    Ok(Factory {
        defaults,
        probe,
        facts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn table(name: &str, package: &str, tag: u8, value: u8) -> Vec<u8> {
        fn word(data: &mut Vec<u8>, v: usize) {
            data.extend((v as u32).to_le_bytes())
        }
        fn text(data: &mut Vec<u8>, v: &str) {
            word(data, v.len());
            data.extend(v.as_bytes())
        }
        let mut data = Vec::new();
        word(&mut data, 2);
        text(&mut data, name);
        data.push(tag);
        let offset = data.len();
        word(&mut data, 0);
        word(&mut data, 1);
        if tag >= 2 {
            word(&mut data, offset + 12);
            data.push(value);
        } else {
            word(&mut data, offset + 16);
            word(&mut data, offset + 20);
            word(&mut data, offset + 20);
            if tag == 0 {
                text(&mut data, package);
                word(&mut data, 1);
                data.extend(42u64.to_le_bytes());
                word(&mut data, 0);
            } else {
                word(&mut data, 1);
                text(&mut data, "demo");
                data.extend([2, 0, 0, 0]);
            }
            word(&mut data, 0);
        }
        let end = (data.len() as u32).to_le_bytes();
        data[offset..offset + 4].copy_from_slice(&end);
        data
    }
    fn group(name: &str, package: &str) -> [Vec<u8>; 4] {
        [0, 1, 2, 3].map(|tag| table(name, package, tag, u8::from(tag == 2)))
    }
    fn wire(data: &mut Vec<u8>, group: [Vec<u8>; 4]) {
        for file in group {
            data.extend((file.len() as u32).to_le_bytes());
            data.extend(file)
        }
    }
    #[test]
    fn no_partial_container_or_unreachable_links() {
        let valid = group("system", "org.example");
        let decode = |blobs: &[Vec<u8>; 4]| {
            entries("system", blobs.each_ref().map(|x| x.as_slice())).is_ok()
        };
        assert!(decode(&valid));
        for k in 0..4 {
            for pos in 0..valid[k].len() {
                let mut edited = valid.clone();
                edited[k].truncate(pos);
                assert!(!decode(&edited))
            }
        }
        for (index, offset, value) in [
            (0, 0, 1),
            (1, 14, 0),
            (0, 31, 36),
            (1, 31, 0),
            (2, 27, 4),
            (3, 8, 65),
        ] {
            let mut edited = valid.clone();
            edited[index][offset] = value;
            assert!(!decode(&edited))
        }
        let mut edited = valid;
        let bytes = &mut edited[0];
        let end = bytes.len() - 4;
        bytes[end] = 35;
        assert!(!decode(&edited))
    }
    #[test]
    fn all_the_factory_members_are_bound_once_to_the_probe() {
        let mut data = Vec::new();
        let mut required = names("required");
        for n in names("platform").chain(names("module")) {
            wire(&mut data, group(n, required.next().unwrap_or(n)));
        }
        let parsed = prepare(&data).unwrap();
        assert_eq!(parsed.facts.containers, 27);
        assert_eq!(parsed.facts.flags, 27);
        assert_eq!(parsed.facts.samples, 27);
        assert!(
            parsed
                .probe
                .contains("android.os.profiling.anomaly.flags\tdemo\t1\n")
        );
        assert_eq!(digest(parsed.probe.as_bytes()), parsed.facts.sample_sha256);
        data.push(0);
        assert!(prepare(&data).is_err());
        let mut duplicates = Vec::new();
        for n in names("platform") {
            wire(&mut duplicates, group(n, "same"));
        }
        assert!(
            prepare(&duplicates)
                .err()
                .unwrap()
                .to_string()
                .contains("duplicate")
        );
    }
}
