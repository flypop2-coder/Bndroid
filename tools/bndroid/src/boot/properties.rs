//! Build the single 128 KiB Bionic bootstrap area in memory. The writer
//! never opens a file or inspects the environment. Android 16 uses offsets
//! relative to prop_area.data_, a sentinel node and a dirty-value backup.
use super::Mode;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const AREA: usize = 128 * 1024;
const HEADER: usize = 128;
const NODE: usize = 20;
const VALUE: usize = 92;
const CAPACITY: &str = "Bootstrap property area exceeds 128 KiB";
type Values = BTreeMap<String, String>;

/// Canonical ASCII segments keep comparison consistent with Bionic's
/// length-first unsigned byte order. Reject excessive trie depth before
/// walking any input, including an adversarial chain of one-letter keys.
fn valid(name: &str, separator: char) -> bool {
    let mut count = 0;
    name.split(separator).all(|token| {
        count += 1;
        count <= 64
            && !token.is_empty()
            && token.bytes().all(|b| {
                b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || separator == '/' && b == b'+'
            })
    })
}

#[derive(Default)]
struct Branch<'a> {
    children: BTreeMap<(usize, &'a str), Branch<'a>>,
    property: Option<(&'a str, &'a str)>,
}

struct Area(Vec<u8>);
impl Area {
    fn allocate(&mut self, length: usize) -> Result<usize> {
        let at = self.0.len();
        let span = length.checked_next_multiple_of(4).context(CAPACITY)?;
        let end = at.checked_add(span).context(CAPACITY)?;
        ensure!(end <= AREA - HEADER, CAPACITY);
        self.0.resize(end, 0);
        Ok(at)
    }
    fn word(&mut self, at: usize, value: usize) {
        self.0[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
    }
    fn info(&mut self, name: &str, value: &str) -> Result<usize> {
        let start = self.allocate(4 + VALUE + name.len() + 1)?;
        self.word(start, value.len() << 24);
        self.0[start + 4..start + 4 + value.len()].copy_from_slice(value.as_bytes());
        let key = start + 4 + VALUE;
        self.0[key..key + name.len()].copy_from_slice(name.as_bytes());
        Ok(start)
    }
    fn children(&mut self, branch: &Branch<'_>) -> Result<usize> {
        let sorted = branch
            .children
            .iter()
            .map(|((_, k), v)| (*k, v))
            .collect::<Vec<_>>();
        self.siblings(&sorted)
    }
    fn siblings(&mut self, nodes: &[(&str, &Branch<'_>)]) -> Result<usize> {
        if nodes.is_empty() {
            return Ok(0);
        }
        let mid = nodes.len() / 2;
        let (token, branch) = nodes[mid];
        let at = self.allocate(NODE + token.len() + 1)?;
        self.0[at + NODE..at + NODE + token.len()].copy_from_slice(token.as_bytes());
        let info = if let Some((name, value)) = branch.property {
            self.info(name, value)?
        } else {
            0
        };
        let child = self.children(branch)?;
        let left = self.siblings(&nodes[..mid])?;
        let right = self.siblings(&nodes[mid + 1..])?;
        for (index, value) in [token.len(), info, left, right, child]
            .into_iter()
            .enumerate()
        {
            self.word(at + index * 4, value);
        }
        Ok(at)
    }
}

/// The kernel's write grants are separate. Listing a non-ro key here
/// only permits the bootstrap image to contain it.
pub fn encode(values: &Values, mutable: &BTreeSet<String>) -> Result<Vec<u8>> {
    let mut root = Branch::default();
    let mut minimum = 0;
    for (key, value) in values {
        ensure!(
            valid(key, '.') && (key.starts_with("ro.") || mutable.contains(key)),
            "Only canonical read-only properties or declared names are supported"
        );
        ensure!(
            value.len() < VALUE && !value.contains('\0'),
            "Bootstrap property values must fit the short-value ABI"
        );
        minimum += 4 + VALUE + key.len() + 1;
        ensure!(minimum <= AREA - HEADER, CAPACITY);
        let mut node = &mut root;
        for token in key.split('.') {
            node = node.children.entry((token.len(), token)).or_default();
        }
        node.property = Some((key, value));
    }
    let mut area = Area(vec![0; NODE + VALUE]);
    let first = area.children(&root)?;
    area.word(16, first);
    let mut image = vec![0; AREA];
    for (i, v) in [area.0.len() as u32, 0, 0x504f_5250, 0xfc6e_d0ab]
        .iter()
        .enumerate()
    {
        image[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    image[HEADER..HEADER + area.0.len()].copy_from_slice(&area.0);
    Ok(image)
}

/// Only names in the Android tzdata index can reach Bionic. The host
/// supplies a suggested zone name, never arbitrary bytes from /etc/localtime.
pub fn timezone(data: &[u8], override_name: Option<&str>, local: Option<&str>) -> Result<String> {
    ensure!(
        (24..=8 * 1024 * 1024).contains(&data.len()) && data.starts_with(b"tzdata"),
        "Missing Android time-zone index"
    );
    let word = |i: usize| u32::from_be_bytes(data[i..i + 4].try_into().unwrap()) as usize;
    let (start, end, limit) = (word(12), word(16), word(20));
    ensure!(
        start >= 24
            && start < end
            && end <= limit
            && limit <= data.len()
            && (end - start).is_multiple_of(52),
        "Invalid Android time-zone index"
    );
    let mut local_match = false;
    let mut selected = false;
    let mut utc = false;
    let request = override_name.filter(|s| !s.is_empty());
    for row in data[start..end].chunks_exact(52) {
        let key = &row[..40];
        let name = std::str::from_utf8(&key[..key.iter().position(|b| *b == 0).unwrap_or(40)])?;
        ensure!(name.is_ascii(), "Invalid time-zone record");
        local_match |= Some(name) == local;
        selected |= Some(name) == request;
        utc |= name == "UTC";
    }
    let zone = match request {
        Some(name) if selected => Some(name),
        Some(_) => None,
        None if local_match => local,
        None if utc => Some("UTC"),
        _ => None,
    }
    .filter(|s| valid(s, '/'))
    .context("Unknown Android time zone. Set BNDROID_ANDROID_TIMEZONE to an IANA zone")?;
    Ok(zone.to_owned())
}

pub fn runtime(source: &str) -> Result<Values> {
    let api = source
        .lines()
        .filter_map(|s| s.split_once('='))
        .filter(|(name, _)| *name == "AndroidVersion.ApiLevel")
        .map(|(_, api)| api)
        .next_back();
    ensure!(
        api == Some("36.1"),
        "Bootstrap version properties require the frozen API 36.1 inputs"
    );
    Ok([
        ("ro.product.cpu.abilist", "arm64-v8a"),
        ("ro.product.cpu.abilist64", "arm64-v8a"),
        ("ro.product.cpu.abilist32", ""),
        ("ro.dalvik.vm.native.bridge", "0"),
        ("ro.product.name", "bndroid"),
        ("ro.product.manufacturer", "Bndroid"),
        ("ro.build.version.sdk", "36"),
        ("ro.build.version.sdk_full", "36.1"),
        ("ro.build.version.preview_sdk", "0"),
        ("ro.build.version.codename", "REL"),
        ("ro.build.version.all_codenames", "REL"),
        ("ro.build.version.release", "16"),
        ("ro.build.version.release_or_codename", "16"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub source: String,
    pub profile: Option<Mode>,
    pub locale: Option<String>,
    pub zone: Option<String>,
    pub local: Option<String>,
    pub activity: bool,
    pub screen: bool,
}

impl Session {
    pub fn compile(&self, tzdata: &[u8]) -> Result<(Values, Vec<u8>)> {
        let (values, mutable) = self.prepare(tzdata)?;
        let bytes = encode(&values, &mutable)?;
        Ok((values, bytes))
    }

    pub(crate) fn prepare(&self, tzdata: &[u8]) -> Result<(Values, BTreeSet<String>)> {
        let mut values = runtime(&self.source)?;
        let mut mutable = BTreeSet::new();
        let mut put = |name: &str, value: &str| {
            if !name.starts_with("ro.") {
                mutable.insert(name.to_owned());
            }
            values.insert(name.to_owned(), value.to_owned());
        };
        if self.profile.is_some() {
            put("ro.property_service.version", "2");
            put("servicemanager.ready", "");
        }
        match self.profile {
            Some(Mode::Bridge | Mode::Client) => put("bndroid.runtime.client_ready", ""),
            Some(Mode::Activitythread | Mode::Apk) => put("bndroid.application.ready", ""),
            _ => {}
        }
        if self.profile == Some(Mode::Apk) {
            let locale = self.locale.as_deref().unwrap_or("en-US");
            ensure!(
                crate::valid_locale(locale),
                "BNDROID_ANDROID_LOCALE must be one of {}",
                crate::LOCALES.join(", ")
            );
            let zone = timezone(tzdata, self.zone.as_deref(), self.local.as_deref())?;
            put("sys.use_memfd", "true");
            put("ro.sf.lcd_density", "320");
            put("persist.sys.timezone", &zone);
            put("persist.sys.locale", locale);
            if self.activity {
                // No SurfaceFlinger vsync source on this software display.
                put("debug.choreographer.vsync", "false");
            }
            if self.screen {
                // AndroidRuntime appends its own heap size after app_process.
                // Both VMs share this ceiling and do not run concurrently.
                put("dalvik.vm.heapsize", "40m");
                put("ro.hardware.egl", "bndroid");
            }
        } else {
            ensure!(
                tzdata.is_empty()
                    && self.zone.is_none()
                    && self.local.is_none()
                    && self.locale.is_none()
                    && !self.screen
                    && !self.activity,
                "APK-only boot options without an app"
            );
        }
        Ok((values, mutable))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = "Pkg.Revision=3\nAndroidVersion.ApiLevel=36.1\n";
    fn index() -> Vec<u8> {
        let mut data = vec![0; 128];
        data[..6].copy_from_slice(b"tzdata");
        data[12..16].copy_from_slice(&24u32.to_be_bytes());
        data[16..20].copy_from_slice(&128u32.to_be_bytes());
        data[20..24].copy_from_slice(&128u32.to_be_bytes());
        data[24..27].copy_from_slice(b"UTC");
        data[76..89].copy_from_slice(b"Asia/Shanghai");
        data
    }

    #[test]
    fn outside_or_malformed_indices_never_choose_host_paths() {
        let data = index();
        for end in 0..data.len() {
            assert!(timezone(&data[..end], None, None).is_err());
        }
        for invalid in [
            "/etc/localtime",
            "../UTC",
            "/UTC",
            "Asia/Fake",
            "UTC\n",
            "Local",
        ] {
            assert!(timezone(&data, Some(invalid), Some("UTC")).is_err());
            assert_eq!(timezone(&data, None, Some(invalid)).unwrap(), "UTC");
        }
        assert_eq!(
            timezone(&data, None, Some("Asia/Shanghai")).unwrap(),
            "Asia/Shanghai"
        );
        assert_eq!(
            timezone(&data, Some("UTC"), Some("Asia/Shanghai")).unwrap(),
            "UTC"
        );
        for offset in [0, 12, 16, 20, 24] {
            let mut broken = data.clone();
            broken[offset] = 255;
            assert!(timezone(&broken, None, None).is_err());
        }
    }

    // A lookup deliberately independent of the writer. The consumer
    // follows unsigned offsets relative to data_, just like Bionic.
    fn lookup<'a>(area: &'a [u8], name: &str) -> Option<&'a str> {
        let data = &area[HEADER..];
        let int = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let mut node = 0;
        for token in name.split('.') {
            node = int(node + 16);
            loop {
                if node == 0 {
                    return None;
                }
                assert_eq!(node % 4, 0);
                let len = int(node);
                let stored = &data[node + NODE..node + NODE + len];
                match token
                    .len()
                    .cmp(&len)
                    .then_with(|| token.as_bytes().cmp(stored))
                {
                    std::cmp::Ordering::Equal => break,
                    std::cmp::Ordering::Less => node = int(node + 8),
                    std::cmp::Ordering::Greater => node = int(node + 12),
                }
            }
        }
        let info = int(node + 4);
        if info == 0 {
            return None;
        }
        let len = int(info) >> 24;
        let key = info + 4 + VALUE;
        assert_eq!(&data[key..key + name.len()], name.as_bytes());
        assert_eq!(data[key + name.len()], 0);
        assert_eq!(data[info + 4 + len], 0);
        std::str::from_utf8(&data[info + 4..info + 4 + len]).ok()
    }

    #[test]
    fn nested_names_and_length_order_round_trip() {
        let mut properties = runtime(SOURCE).unwrap();
        for (k, v) in [
            ("ro.x", "a"),
            ("ro.x.y", "b"),
            ("ro.x.aa", "中"),
            ("ro.x.z", "b"),
            ("ro.x.b", "c"),
        ] {
            properties.insert(k.into(), v.into());
        }
        let image = encode(&properties, &BTreeSet::new()).unwrap();
        assert_eq!(image.len(), AREA);
        assert!(lookup(&image, "ro.missing").is_none());
        for (k, v) in &properties {
            assert_eq!(lookup(&image, k), Some(v.as_str()));
        }
    }

    #[test]
    fn bound_resource_use_before_building_the_tree() {
        let no = BTreeSet::new();
        for name in [
            "ro",
            "ro.error.",
            "ro..x",
            "ro.abc/.d",
            "persist.x",
            "ro.日",
        ] {
            assert!(encode(&[(name.into(), "value".into())].into(), &no).is_err());
        }
        for name in ["ro.x.".repeat(16384), format!("ro.{}", "x".repeat(AREA))] {
            assert!(encode(&[(name, "value".into())].into(), &no).is_err());
        }
        for value in ["a\0b".to_owned(), "a".repeat(VALUE), "汉".repeat(31)] {
            assert!(encode(&[("ro.x".into(), value)].into(), &no).is_err());
        }
        assert!(encode(&[("ro.x".into(), "a".repeat(91))].into(), &no).is_ok());
        assert!(runtime("AndroidVersion.ApiLevel=36.1\nAndroidVersion.ApiLevel=37").is_err());
    }
}
