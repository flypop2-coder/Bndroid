//! Encode the Android split-permission typed-list body in platform order.
//! Missing feature defaults do not opt applications into new grants.
use anyhow::{Context, Result, bail, ensure};
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use std::collections::BTreeMap;

fn attr(start: &BytesStart<'_>, name: &str) -> Result<Option<String>> {
    start
        .try_get_attribute(name)?
        .map(|v| {
            Ok(v.normalized_value(quick_xml::XmlVersion::Implicit1_0)?
                .into_owned())
        })
        .transpose()
}
fn string(bytes: &mut Vec<u8>, value: &str) -> Result<()> {
    ensure!(
        (1..=255).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.'),
        "invalid platform permission name"
    );
    bytes.extend_from_slice(&(value.len() as i32).to_le_bytes());
    for ch in value.encode_utf16().chain([0]) {
        bytes.extend_from_slice(&ch.to_le_bytes());
    }
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    ensure!(bytes.len() < 65536, "oversized permission list");
    Ok(())
}

struct Rule {
    name: String,
    threshold: i32,
    next: Vec<String>,
}
impl Rule {
    fn read(start: &BytesStart<'_>, defaults: &BTreeMap<String, bool>) -> Result<Option<Self>> {
        if let Some(flag) = attr(start, "featureFlag")? {
            let key = flag.strip_prefix('!').unwrap_or(&flag);
            if key.is_empty() || defaults.get(key) != Some(&!flag.starts_with('!')) {
                return Ok(None);
            }
        }
        let threshold = attr(start, "targetSdk")?
            .map(|s| s.parse::<i32>())
            .transpose()?
            .unwrap_or(10001);
        ensure!(
            (1..=10001).contains(&threshold),
            "malformed platform split permission"
        );
        Ok(Some(Self {
            name: attr(start, "name")?.context("missing permission")?,
            threshold,
            next: Vec::new(),
        }))
    }
    fn write(self, bytes: &mut Vec<u8>) -> Result<()> {
        ensure!(!self.next.is_empty(), "split rule has no target");
        bytes.extend_from_slice(&1i32.to_le_bytes());
        string(bytes, &self.name)?;
        bytes.extend_from_slice(&(self.next.len() as i32).to_le_bytes());
        for child in self.next {
            string(bytes, &child)?;
        }
        bytes.extend_from_slice(&self.threshold.to_le_bytes());
        Ok(())
    }
}

pub fn compile(xml: &[u8], defaults: &BTreeMap<String, bool>) -> Result<Vec<u8>> {
    ensure!(xml.len() <= MIB, "oversized platform permission input");
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().expand_empty_elements = true;
    let mut data = vec![0u8; 4];
    let mut rule = None;
    let mut depth = 0usize;
    let mut root = false;
    let mut count = 0i32;
    loop {
        match reader.read_event()? {
            Event::Start(start) => {
                match (depth, start.name().as_ref()) {
                    (0, b"permissions") if !root => root = true,
                    (0, _) => bail!("expected one permissions root"),
                    (1, b"split-permission") => rule = Rule::read(&start, defaults)?,
                    (2, b"new-permission") => {
                        if let Some(r) = &mut rule {
                            r.next.push(
                                attr(&start, "name")?.context("missing new permission name")?,
                            );
                        }
                    }
                    _ => {}
                }
                depth += 1;
                ensure!(depth <= 64, "platform XML too deep");
            }
            Event::End(_) => {
                depth = depth
                    .checked_sub(1)
                    .context("malformed platform permissions")?;
                if depth == 1
                    && let Some(active) = rule.take()
                {
                    active.write(&mut data)?;
                    count += 1;
                }
            }
            Event::DocType(_) => bail!("unexpected platform XML doctype"),
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(
        root && depth == 0 && count > 0 && data.len() < 65536,
        "missing or oversized platform split permissions"
    );
    data[..4].copy_from_slice(&count.to_le_bytes());
    Ok(data)
}
const MIB: usize = 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_flags_cannot_grant_permissions() -> Result<()> {
        let xml=br#"<permissions>
           <split-permission name="a"><new-permission name="bc"/></split-permission>
           <split-permission name="d" featureFlag="!unknown"><new-permission name="e"/></split-permission>
           <split-permission name="f" targetSdk="29" featureFlag="opt"><new-permission name="g"/></split-permission>
           </permissions>"#;
        let bytes = compile(xml, &BTreeMap::from([("opt".into(), true)]))?;
        let mut expected = Vec::new();
        for i in [
            2i32,
            1,
            1,
            97,
            1,
            2,
            98 + (99 << 16),
            0,
            10001,
            1,
            1,
            102,
            1,
            1,
            103,
            29,
        ] {
            expected.extend_from_slice(&i.to_le_bytes());
        }
        assert_eq!(bytes, expected);
        Ok(())
    }
    #[test]
    fn malformed_platform_xml_is_rejected() {
        for bad in [
            "<permissions/>",
            "<permissions><split-permission name='x'/></permissions>",
            "<permissions><split-permission name='x'><new-permission name='a b'/></split-permission></permissions>",
            "<permissions><split-permission name='x' targetSdk='0'><new-permission name='b'/></split-permission></permissions>",
        ] {
            assert!(compile(bad.as_bytes(), &BTreeMap::new()).is_err());
        }
    }
}
