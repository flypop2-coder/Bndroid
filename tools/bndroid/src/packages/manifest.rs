//! Only properties needed for installation are read from aapt2. Raw labels,
//! reference IDs and child intent filters do not confer module identity.
use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, BTreeSet};

const INVALID: &str = "Invalid split manifest";
const DEP: &str = "Invalid split dependency";

#[derive(Debug)]
struct Element<'a> {
    tag: &'a str,
    attrs: BTreeMap<&'a str, &'a str>,
    children: Vec<usize>,
}
impl<'a> Element<'a> {
    fn get(&self, key: &str) -> &'a str {
        self.attrs.get(key).copied().unwrap_or_default()
    }
    fn flag(&self, key: &str, default: bool) -> Result<bool> {
        match self.attrs.get(key).copied() {
            None => Ok(default),
            Some("true") => Ok(true),
            Some("false") => Ok(false),
            _ => bail!(INVALID),
        }
    }
}
pub(super) struct Manifest<'a>(Vec<Element<'a>>);
fn attribute(raw: &str) -> Option<(&str, &str)> {
    let (name, value) = raw.split_once('=')?;
    let name = if let Some(name) = name.strip_prefix("http://schemas.android.com/apk/res/android:")
    {
        name.split('(').next()?
    } else if matches!(name, "split" | "package" | "configForSplit") {
        name
    } else {
        return None;
    };
    let parsed = value
        .strip_prefix('"')
        .and_then(|v| v.split_once('"'))
        .and_then(|(text, rest)| {
            (rest.is_empty() || (rest.starts_with(" (Raw: ") && rest.ends_with(')')))
                .then_some(text)
        })
        .unwrap_or(value);
    Some((name, parsed))
}
impl<'a> Manifest<'a> {
    pub fn parse(xml: &'a str) -> Result<Self> {
        let mut stack = Vec::<(usize, usize)>::new();
        let mut nodes = Vec::<Element<'_>>::new();
        for line in xml.lines() {
            let text = line.trim_start_matches(' ');
            let indent = line.len() - text.len();
            if let Some(tag) = text.strip_prefix("E: ") {
                let tag = tag.split_once(" (line=").map_or(tag, |(s, _)| s);
                ensure!(
                    !tag.is_empty()
                        && tag
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)),
                    INVALID
                );
                while stack.last().is_some_and(|(n, _)| *n >= indent) {
                    stack.pop();
                }
                let index = nodes.len();
                if let Some(&(_, parent)) = stack.last() {
                    nodes[parent].children.push(index);
                } else {
                    ensure!(index == 0 && tag == "manifest", INVALID);
                }
                ensure!(index < 200_000 && stack.len() < 128, INVALID);
                stack.push((indent, index));
                nodes.push(Element {
                    tag,
                    attrs: BTreeMap::new(),
                    children: vec![],
                });
            } else if let Some((key, value)) = text.strip_prefix("A: ").and_then(attribute)
                && let Some(&(_, i)) = stack.last()
            {
                ensure!(nodes[i].attrs.insert(key, value).is_none(), INVALID);
            }
        }
        ensure!(!nodes.is_empty(), INVALID);
        Ok(Self(nodes))
    }
    fn root(&self) -> &Element<'a> {
        &self.0[0]
    }
    fn children(&self, parent: &Element<'a>) -> impl Iterator<Item = &Element<'a>> {
        parent.children.iter().map(|&i| &self.0[i])
    }
    pub fn is_base(&self) -> bool {
        self.root().get("split").is_empty()
    }
    pub fn base(&self) -> Result<bool> {
        let root = self.root();
        ensure!(
            self.is_base()
                && root.get("configForSplit").is_empty()
                && !root.flag("isFeatureSplit", false)?
                && self.children(root).all(|e| e.tag != "uses-split"),
            INVALID
        );
        root.flag("isolatedSplits", false)
    }
    // Only a launch sizing hint. The guest validates each ServiceInfo,
    // its owner, permissions and process peers before accepting a bind.
    pub fn private_services(&self, package: &str) -> bool {
        self.children(self.root())
            .filter(|e| e.tag == "application")
            .any(|app| {
                self.children(app).any(|service| {
                    if service.tag != "service"
                        || !service.get("permission").is_empty()
                        || !service.flag("enabled", true).unwrap_or(false)
                        || service.flag("isolatedProcess", false).unwrap_or(true)
                        || service.flag("externalService", false).unwrap_or(true)
                        || service
                            .flag(
                                "exported",
                                self.children(service)
                                    .any(|item| item.tag == "intent-filter"),
                            )
                            .unwrap_or(true)
                    {
                        return false;
                    }
                    let suffix = service.get("process");
                    suffix.starts_with(':')
                        && suffix.len() <= 255
                        && bndr_sm::workers::private_name(package, &format!("{package}{suffix}"))
                })
            })
    }
    pub fn declarations(&self, types: &mut Types) -> Result<()> {
        for (key, set) in [
            ("requiredSplitTypes", &mut types.needed),
            ("splitTypes", &mut types.supplied),
        ] {
            let raw = self.root().get(key);
            if raw.is_empty() {
                continue;
            }
            for value in raw.split(',') {
                ensure!(
                    (1..=160).contains(&value.len())
                        && value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)),
                    INVALID
                );
                set.insert(value.to_owned());
            }
        }
        Ok(())
    }
    pub fn split(&self, package: &str, version: u64) -> Result<Module> {
        let root = self.root();
        let text = root.get("versionCode");
        let number = if let Some(v) = text.strip_prefix("0x") {
            u64::from_str_radix(v, 16).ok()
        } else if text.bytes().all(|b| b.is_ascii_digit()) {
            text.parse().ok()
        } else {
            None
        };
        ensure!(
            root.get("package") == package
                && number == Some(version)
                && root.attrs.get("versionCodeMajor").is_none_or(|v| *v == "0"),
            "Mismatched split identity"
        );
        let feature = root.flag("isFeatureSplit", false)?;
        let name = root.get("split");
        let mut parent = root.get("configForSplit");
        let mut app = None;
        let mut dependency = None;
        for item in self.children(root) {
            match item.tag {
                "application" if app.is_none() => app = Some(item),
                "uses-split" if dependency.is_none() => dependency = Some(item),
                "uses-sdk" => {}
                _ => bail!(INVALID),
            }
        }
        let app = app.context(INVALID)?;
        ensure!(!app.attrs.contains_key("classLoader"), INVALID);
        let code = app.flag("hasCode", true)?;
        let kind = if feature {
            ensure!(parent.is_empty(), INVALID);
            for node in self.children(app) {
                match node.tag {
                    "activity" | "activity-alias" | "meta-data" => {}
                    "provider" | "service" | "receiver" => ensure!(
                        code && !node.get("name").is_empty()
                            && node.attrs.get("splitName").is_none_or(|s| *s == name),
                        INVALID
                    ),
                    _ => bail!(INVALID),
                }
            }
            if let Some(dep) = dependency {
                parent = dep.get("name");
                ensure!(!parent.is_empty() && dep.children.is_empty(), DEP);
            }
            ensure!(
                !matches!(name, "base" | "config") && valid_feature(name),
                INVALID
            );
            if code { "code" } else { "resources" }
        } else {
            ensure!(!code && app.children.is_empty(), "Executable split APK");
            ensure!(dependency.is_none(), INVALID);
            let id = if parent.is_empty() {
                name
            } else {
                name.strip_prefix(parent)
                    .and_then(|v| v.strip_prefix('.'))
                    .context(INVALID)?
            };
            let config = id.strip_prefix("config.").context(INVALID)?;
            ensure!(
                (1..=96).contains(&config.len())
                    && config
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                INVALID
            );
            "config"
        };
        ensure!(parent.is_empty() || valid_feature(parent), INVALID);
        Ok(Module {
            name: name.to_owned(),
            kind,
            parent: parent.to_owned(),
        })
    }
}
fn valid_feature(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value.as_bytes()[0].is_ascii_alphabetic()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
#[derive(Default)]
pub(super) struct Types {
    needed: BTreeSet<String>,
    supplied: BTreeSet<String>,
}
impl Types {
    pub fn check(&self) -> Result<()> {
        ensure!(
            self.needed.is_subset(&self.supplied),
            "Missing required split types"
        );
        Ok(())
    }
}
#[derive(Debug, serde::Serialize)]
pub struct Module {
    pub name: String,
    pub kind: &'static str,
    pub parent: String,
}
pub(super) fn graph<'a>(modules: impl Iterator<Item = &'a Module>) -> Result<()> {
    let nodes = modules
        .map(|v| (v.name.as_str(), v))
        .collect::<BTreeMap<_, _>>();
    for module in nodes.values() {
        let mut seen = BTreeSet::new();
        let mut parent = module.parent.as_str();
        while !parent.is_empty() {
            ensure!(seen.insert(parent), DEP);
            let next = nodes.get(parent).context(DEP)?;
            ensure!(next.kind != "config", DEP);
            parent = &next.parent;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const ANDROID: &str = "http://schemas.android.com/apk/res/android:";
    fn xml() -> String {
        format!(
            r#"  E: manifest (line=2)
    A: {ANDROID}versionCode(0x0101021b)=8
    A: package="org.demo" (Raw: "org.demo")
    A: split="config.en" (Raw: "config.en")
      E: application (line=5)
        A: {ANDROID}hasCode(0x0101000c)=false"#
        )
    }
    fn parse(xml: &str) -> Result<Module> {
        Manifest::parse(xml)?.split("org.demo", 8)
    }
    #[test]
    fn config_cannot_carry_code_or_impersonate_a_feature() {
        let config = xml();
        let module = parse(&config).unwrap();
        assert_eq!(
            (module.name.as_str(), module.kind, module.parent.as_str()),
            ("config.en", "config", "")
        );
        for (old, new) in [
            ("org.demo", "org.other"),
            ("=8", "=9"),
            ("config.en", "../name"),
            ("config.en", "feature"),
            ("=false", "=true"),
            ("hasCode", "unused"),
            ("  E: manifest", "  E: permission"),
        ] {
            assert!(parse(&config.replace(old, new)).is_err())
        }
    }
    #[test]
    fn only_code_features_may_own_components_in_their_own_module() {
        let feature = xml().replace("config.en", "amount").replace(
            "      E: application",
            &format!("    A: {ANDROID}isFeatureSplit(0x0101055b)=true\n      E: application"),
        );
        assert_eq!(parse(&feature).unwrap().kind, "resources");
        for kind in ["provider", "service", "receiver"] {
            let child = format!(
                "\n          E: {kind} (line=10)\n            A: {ANDROID}name(0x01010003)=\"org.demo.Other\""
            );
            let named = format!("{feature}{child}");
            assert!(parse(&named).is_err());
            let valid = named.replace("=false", "=true");
            assert_eq!(parse(&valid).unwrap().kind, "code");
            assert!(parse(&valid.replace("name(0x", "notName(0x")).is_err());
            assert!(
                parse(&format!(
                    "{valid}\n            A: {ANDROID}splitName(0x01010549)=\"billing\""
                ))
                .is_err()
            );
            assert!(parse(&valid.replace("=true", "=false")).is_err());
        }
    }
    #[test]
    fn declared_types_are_mandatory_even_for_an_apparently_complete_base() {
        let prefix = format!("  E: manifest (line=1)\n    A: {ANDROID}");
        let raw = format!("{prefix}requiredSplitTypes(0x0101064e)=\"base__abi,base__density\"");
        let mut types = Types::default();
        Manifest::parse(&raw)
            .unwrap()
            .declarations(&mut types)
            .unwrap();
        for supplied in ["base__abi", "base__density"] {
            assert!(types.check().is_err());
            let xml = format!("{prefix}splitTypes(0x0101064f)=\"{supplied}\"");
            Manifest::parse(&xml)
                .unwrap()
                .declarations(&mut types)
                .unwrap();
        }
        types.check().unwrap()
    }
}
