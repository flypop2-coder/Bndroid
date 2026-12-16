//! Host-selected, bounded installation record. The host supplies hashes and
//! metadata. The guest recomputes them from the actual mounted files.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use bndr_sm::verified_manifest::{Sha256, sha256};
use std::{collections::BTreeMap, fs::File, io::Read};
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(text, "{byte:02x}").unwrap()
    }
    text
}
pub fn digest(bytes: &[u8]) -> String {
    hex(&sha256(bytes))
}
pub fn hash(path: &str) -> Result<String> {
    let mut file = File::open(path)?;
    let mut buf = vec![0; 32768];
    let mut hash = Sha256::new();
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n])
    }
    Ok(hex(&hash.finalize()))
}

pub struct Spec(BTreeMap<String, String>);
impl Spec {
    pub fn load() -> Result<Self> {
        let data = std::fs::read_to_string("/system/etc/bndroid-package.properties")?;
        Self::parse(&data)
    }
    fn parse(data: &str) -> Result<Self> {
        ensure!(
            data.len() <= 512 * 1024 && data.is_ascii(),
            "session receipt bounds"
        );
        let mut fields = BTreeMap::new();
        for line in data.lines() {
            if line.is_empty() {
                continue;
            }
            let (key, value) = line.split_once('=').context("bad receipt record")?;
            ensure!(
                !key.is_empty() && fields.insert(key.to_owned(), value.to_owned()).is_none(),
                "duplicate property {key}"
            );
        }
        Ok(Self(fields))
    }
    pub fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }
    pub fn opt(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }
    pub fn get(&self, key: &str) -> Result<&str> {
        self.opt(key)
            .with_context(|| format!("missing property {key}"))
    }
    pub fn num(&self, key: &str) -> Result<i32> {
        Ok(self.get(key)?.parse()?)
    }
    pub fn is(&self, key: &str) -> bool {
        matches!(self.opt(key), Some("true" | "True" | "1"))
    }
    pub fn decode(&self, key: &str) -> Result<Vec<u8>> {
        Ok(STANDARD.decode(self.get(key)?)?)
    }
    pub fn decoded(&self, key: &str) -> Result<String> {
        Ok(String::from_utf8(self.decode(key)?)?)
    }
    pub fn check(&self, key: &str, path: &str) -> Result<()> {
        ensure!(hash(path)? == self.get(key)?, "digest mismatch at {key}");
        Ok(())
    }
    pub fn verify(&self, vm: &Vm) -> Result<String> {
        let bytes = std::fs::read("/system/etc/bndroid-aconfig.tsv")?;
        let hash = self.get("aconfig_sha256")?;
        ensure!(
            (1..=65536).contains(&bytes.len()) && digest(&bytes) == hash,
            "feature flag digest"
        );
        let mut count = 0;
        for line in std::str::from_utf8(&bytes)?.lines() {
            let fields = line.split('\t').collect::<Vec<_>>();
            ensure!(
                fields.len() == 3 && matches!(fields[2], "0" | "1"),
                "invalid feature sample"
            );
            let flags = vm.factory(
                "android/os/flagging/AconfigPackage",
                "load",
                "(Ljava/lang/String;)Landroid/os/flagging/AconfigPackage;",
                &[o(&vm.string(fields[0])?)],
            )?;
            let expected = fields[2] == "1";
            ensure!(
                vm.boolean(
                    &flags,
                    "getBooleanFlagValue",
                    "(Ljava/lang/String;Z)Z",
                    &[o(&vm.string(fields[1])?), z(!expected)]
                )? == expected,
                "feature sample mismatch"
            );
            count += 1;
        }
        ensure!(
            count > 0 && count == self.num("aconfig_count")?,
            "incomplete feature sample"
        );
        ensure!(
            matches!(self.get("locale")?, "en-US" | "zh-CN" | "ja-JP" | "ko-KR"),
            "invalid language"
        );
        let zone = vm.factory(
            "java/util/TimeZone",
            "getDefault",
            "()Ljava/util/TimeZone;",
            &[],
        )?;
        ensure!(
            vm.name(&zone, "getID")? == self.get("timezone")?,
            "time zone mismatch"
        );
        Ok(format!("{count}/{hash}"))
    }
    pub fn entry(&self, vm: &Vm) -> Result<Option<Obj>> {
        let Some(encoded) = self.opt("entry_wire") else {
            ensure!(!self.has("entry_sha256"), "missing entry");
            return Ok(None);
        };
        ensure!(
            self.has("screen") && !self.has("explicit_main") && encoded.len() <= 11000,
            "bad launch mode"
        );
        let bytes = STANDARD.decode(encoded)?;
        ensure!(
            bytes.len() <= 8192 && digest(&bytes) == self.get("entry_sha256")?,
            "bad launch payload"
        );
        let fields = std::str::from_utf8(&bytes)?.split('\0').collect::<Vec<_>>();
        ensure!(
            fields.len() == 3 && !fields[2].is_empty(),
            "invalid entry fields"
        );
        let (kind, mime, value) = (fields[0], fields[1], fields[2]);
        if kind == "view" {
            let uri = vm.factory(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[o(&vm.string(value)?)],
            )?;
            let scheme = vm.name(&uri, "getScheme")?;
            ensure!(
                valid_scheme(&scheme)
                    && valid_mime(mime)
                    && vm
                        .object(&uri, "getUserInfo", "()Ljava/lang/String;", &[])?
                        .is_null(),
                "invalid view URI"
            );
            let intent = action(vm, "android.intent.action.VIEW")?;
            let mime = (!mime.is_empty()).then(|| vm.string(mime)).transpose()?;
            vm.object(
                &intent,
                "setDataAndType",
                "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;",
                &[o(&uri), opt(mime.as_ref())],
            )?;
            return Ok(Some(intent));
        }
        ensure!(mime.is_empty(), "unexpected launch MIME");
        let (name, key) = match kind {
            "send" => ("android.intent.action.SEND", "android.intent.extra.TEXT"),
            "search" => ("android.intent.action.SEARCH", "query"),
            _ => bail!("unknown launch action"),
        };
        let intent = action(vm, name)?;
        if kind == "send" {
            set_type(vm, &intent, "text/plain")?
        }
        put_text(vm, &intent, key, value)?;
        Ok(Some(intent))
    }
}
fn valid_scheme(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+.-".contains(&b))
        && !matches!(
            s,
            "file" | "intent" | "javascript" | "data" | "android.resource"
        )
}
pub fn valid_mime(s: &str) -> bool {
    let word = |part: &str| {
        (1..=127).contains(&part.len())
            && part.bytes().enumerate().all(|(i, b)| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || i > 0 && b"!#$&^_.+-".contains(&b)
            })
    };
    s.is_empty() || s.split_once('/').is_some_and(|(a, b)| word(a) && word(b))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn properties_have_one_owner() {
        assert!(Spec::parse("a=1\na=2\n").is_err());
        assert_eq!(
            Spec::parse("blob=YWJjZA==\n")
                .unwrap()
                .decoded("blob")
                .unwrap(),
            "abcd"
        );
    }
    #[test]
    fn restrict_view_data() {
        for s in [
            "file",
            "intent",
            "data",
            "javascript",
            "android.resource",
            "x/",
            "1bad",
            "",
        ] {
            assert!(!valid_scheme(s))
        }
        assert!(valid_scheme("https") && valid_scheme("org.app+test"));
        assert!(valid_mime("text/plain") && valid_mime("application/ld+json"));
        assert!(valid_mime(
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        ));
        assert!(!valid_mime(&format!("application/{}", "a".repeat(128))));
        for mime in ["*/plain", "a/", "text/a/b", "Text/plain", "a/🚲"] {
            assert!(!valid_mime(mime))
        }
    }
}
