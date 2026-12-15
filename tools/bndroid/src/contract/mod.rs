//! Derive Binder transactions from verified Framework JARs. Keep the
//! versioned interface declarations separate from parsing and packaging.
mod dex;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Cursor, Read},
    path::Path,
};
use zip::ZipArchive;

pub(crate) const SERVICE_JARS: [&str; 5] = [
    "/system/framework/framework.jar",
    "/apex/com.android.tethering/javalib/framework-connectivity.jar",
    "/apex/com.android.tethering/javalib/framework-connectivity-t.jar",
    "/apex/com.android.permission/javalib/framework-permission-s.jar",
    "/system/framework/framework-location.jar",
];

#[derive(Default)]
struct Owner {
    fields: BTreeMap<String, &'static str>,
    methods: BTreeMap<&'static str, &'static str>,
}
struct Inventory {
    owners: BTreeMap<String, Owner>,
    names: BTreeSet<&'static str>,
    codes: BTreeMap<&'static str, u32>,
    matched: BTreeSet<(String, String)>,
    ids: BTreeSet<(String, u32)>,
}
impl Inventory {
    fn new() -> Result<Self> {
        let mut owners = BTreeMap::<String, Owner>::new();
        let mut names = BTreeSet::new();
        for line in include_str!("android16.tsv")
            .lines()
            .filter(|s| !s.starts_with('#'))
        {
            let [key, interface, method, signature]: [&str; 4] = line
                .split('\t')
                .collect::<Vec<_>>()
                .try_into()
                .ok()
                .context("invalid transaction contract")?;
            ensure!(
                names.insert(key) && signature.starts_with('(') && signature.contains(')'),
                "invalid transaction {key}"
            );
            let owner = owners.entry(format!("L{interface};")).or_default();
            ensure!(
                owner.methods.insert(method, signature).is_none(),
                "duplicate AIDL method"
            );
            // IContentProvider predates AIDL, its call constant is on the
            // interface and the signature is on ContentProviderProxy.
            let (stub, field) = if key == "PROVIDER_CALL" {
                (
                    "Landroid/content/IContentProvider;".into(),
                    "CALL_TRANSACTION".into(),
                )
            } else {
                (
                    format!("L{interface}$Stub;"),
                    format!("TRANSACTION_{method}"),
                )
            };
            ensure!(
                owners
                    .entry(stub)
                    .or_default()
                    .fields
                    .insert(field, key)
                    .is_none(),
                "duplicate AIDL field"
            );
        }
        Ok(Self {
            owners,
            names,
            codes: BTreeMap::new(),
            matched: BTreeSet::new(),
            ids: BTreeSet::new(),
        })
    }
    fn wants(&self, owner: &str) -> bool {
        self.owners.contains_key(owner)
    }
    fn wants_field(&self, owner: &str, name: &str) -> bool {
        self.owners
            .get(owner)
            .is_some_and(|o| o.fields.contains_key(name))
    }
    fn wants_method(&self, owner: &str, name: &str) -> bool {
        self.owners
            .get(owner)
            .is_some_and(|o| o.methods.contains_key(name))
    }
    fn field(&mut self, owner: &str, field: &str, value: u32) -> Result<()> {
        let key = self
            .owners
            .get(owner)
            .and_then(|o| o.fields.get(field))
            .context("unknown field")?;
        ensure!(
            (1..=0xffffff).contains(&value)
                && self.ids.insert((owner.into(), value))
                && self.codes.insert(key, value).is_none(),
            "invalid or repeated transaction {key}"
        );
        Ok(())
    }
    fn method(&mut self, owner: &str, key: &str, signature: &str) -> Result<()> {
        let expected = self
            .owners
            .get(owner)
            .and_then(|o| o.methods.get(key))
            .context("unknown method")?;
        ensure!(
            *expected == signature && self.matched.insert((owner.into(), key.into())),
            "unexpected method {owner}.{key}{signature}"
        );
        Ok(())
    }
    fn finish(self) -> Result<BTreeMap<&'static str, u32>> {
        for key in self.names {
            ensure!(self.codes.contains_key(key), "missing transaction {key}")
        }
        for (class, owner) in self.owners {
            for key in owner.methods.keys() {
                ensure!(
                    self.matched.contains(&(class.clone(), key.to_string())),
                    "missing method {class}.{key}"
                );
            }
        }
        Ok(self.codes)
    }
}

fn inspect_jar(data: &[u8], out: &mut Inventory) -> Result<()> {
    let mut zip = ZipArchive::new(Cursor::new(data))?;
    let mut dex_count = 0;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i)?;
        let name = file.name();
        if !name.ends_with(".dex") {
            continue;
        }
        ensure!(
            name.starts_with("classes") && !name.contains('/') && file.size() <= 128 * 1024 * 1024,
            "unexpected DEX file"
        );
        dex_count += 1;
        ensure!(dex_count <= 32, "too many Framework DEX files");
        let mut bytes = Vec::with_capacity(file.size() as usize);
        let size = file.size();
        file.by_ref().take(size + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 == size, "inconsistent DEX size");
        dex::scan(&bytes, out)?;
    }
    ensure!(dex_count > 0, "missing classes.dex");
    Ok(())
}
pub fn extract(runtime: &Path, output: &Path) -> Result<()> {
    let provenance: Value =
        serde_json::from_slice(&fs::read(runtime.join("art-provenance.json"))?)?;
    let mut inventory = Inventory::new()?;
    let mut digests = BTreeMap::new();
    for source in SERVICE_JARS {
        let jar = runtime.join("root").join(&source[1..]);
        let expected = &provenance["files"][source];
        let size = fs::metadata(&jar)?.len();
        ensure!(
            size <= 192 * 1024 * 1024 && expected["size"] == size,
            "unexpected JAR size {source}"
        );
        let bytes = fs::read(&jar)?;
        let hash = crate::digest(&bytes);
        ensure!(
            bytes.len() as u64 == size && expected["sha256"] == hash,
            "Framework changed since verification"
        );
        digests.insert(source, hash);
        inspect_jar(&bytes, &mut inventory).with_context(|| format!("checking {source}"))?;
    }
    let codes = inventory.finish()?;
    let source = SERVICE_JARS[0];
    let result =
        json!({"source":source,"sha256":digests[source],"sources":digests,"transactions":codes});
    let directory = output.parent().context("output directory")?;
    fs::create_dir_all(directory)?;
    let body = codes
        .iter()
        .map(|(key, value)| format!("{key} {value}\n"))
        .collect::<String>();
    fs::write(output, body)?;
    fs::write(
        output.with_extension("json"),
        serde_json::to_string_pretty(&result)? + "\n",
    )?;
    println!("FRAMEWORK_CONTRACT_OK transactions={}", codes.len());
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matching_owners_and_method_shapes_are_required() {
        let mut parsed = Inventory::new().unwrap();
        assert_eq!(parsed.names.len(), 387);
        let owner = "Landroid/app/IActivityManager;";
        let stub = "Landroid/app/IActivityManager$Stub;";
        let key = "TRANSACTION_attachApplication";
        assert!(
            parsed
                .method(
                    owner,
                    "attachApplication",
                    "(Landroid/app/IApplicationThread;I)V"
                )
                .is_err()
        );
        assert!(parsed.field(owner, key, 2).is_err());
        assert!(parsed.field(stub, key, 0).is_err());
        assert!(parsed.field(stub, key, 1 << 24).is_err());
        parsed.field(stub, key, 2).unwrap();
        assert!(parsed.field(stub, key, 2).is_err());
        assert!(parsed.field(stub, "TRANSACTION_bindService", 2).is_err());
        assert!(parsed.finish().is_err());
    }
    #[test]
    fn every_contract_row_is_complete_and_distinct() {
        let mut sample = Inventory::new().unwrap();
        let reference = Inventory::new().unwrap();
        let mut index = 1;
        for (class, owner) in reference.owners {
            for (field, _) in owner.fields {
                sample.field(&class, &field, index).unwrap();
                index += 1;
            }
            for (key, sig) in owner.methods {
                sample.method(&class, key, sig).unwrap();
                assert!(sample.method(&class, key, sig).is_err());
            }
        }
        assert_eq!(sample.finish().unwrap().len(), 387)
    }
}
