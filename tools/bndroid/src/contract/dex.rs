//! Read definitions from a signed Framework DEX. A reference in another
//! class is insufficient. Offsets in a v041 container are absolute, even
//! when a string table belongs to the last logical DEX.
//! https://source.android.com/docs/core/runtime/dex-format
use super::Inventory;
use anyhow::{Context, Result, bail, ensure};
use std::ops::Range;

struct Data<'a>(&'a [u8]);
impl<'a> Data<'a> {
    fn range(&self, offset: usize, length: usize) -> Result<&'a [u8]> {
        self.0
            .get(offset..offset.checked_add(length).context("DEX extent overflow")?)
            .context("DEX extent")
    }
    fn half(&self, at: usize) -> Result<usize> {
        Ok(u16::from_le_bytes(self.range(at, 2)?.try_into()?) as usize)
    }
    fn word(&self, at: usize) -> Result<usize> {
        Ok(u32::from_le_bytes(self.range(at, 4)?.try_into()?) as usize)
    }
    fn byte(&self, at: &mut usize) -> Result<u8> {
        let x = *self.0.get(*at).context("truncated DEX")?;
        *at += 1;
        Ok(x)
    }
    fn uleb(&self, at: &mut usize) -> Result<usize> {
        let mut value = 0usize;
        for i in 0..5 {
            let b = self.byte(at)?;
            ensure!(i != 4 || b < 16, "oversized DEX integer");
            value |= usize::from(b & 127) << (i * 7);
            if b & 128 == 0 {
                return Ok(value);
            }
        }
        bail!("unterminated DEX integer")
    }

    // Only scalar initializers occur in the selected Binder interfaces.
    // Ignore non-integer constants instead of treating a reference as a code.
    fn initializer(&self, at: &mut usize) -> Result<Option<u32>> {
        let tag = self.byte(at)?;
        let extra = usize::from(tag >> 5);
        let ty = tag & 31;
        let max = match ty {
            0x1e if extra == 0 => return Ok(None),
            0x1f if extra <= 1 => return Ok(None),
            0 => 0,
            2 | 3 => 1,
            4 | 16 | 21..=27 => 3,
            6 | 17 => 7,
            _ => bail!("unsupported static value in AIDL owner"),
        };
        ensure!(extra <= max, "invalid static value width");
        let bytes = self.range(*at, extra + 1)?;
        *at += bytes.len();
        if ty != 4 || bytes[extra] & 128 != 0 {
            return Ok(None);
        }
        let mut word = [0; 4];
        word[..bytes.len()].copy_from_slice(bytes);
        Ok(Some(u32::from_le_bytes(word)))
    }
    fn table(&self, header: usize, stride: usize) -> Result<Table> {
        let n = self.word(header)?;
        let start = self.word(header + 4)?;
        ensure!(
            start.is_multiple_of(4) && (n == 0) == (start == 0),
            "misaligned or empty DEX table"
        );
        self.range(start, n.checked_mul(stride).context("table size")?)?;
        Ok(Table { start, n, stride })
    }
}
struct Table {
    start: usize,
    n: usize,
    stride: usize,
}
impl Table {
    fn at(&self, i: usize) -> Result<usize> {
        ensure!(i < self.n, "invalid DEX index");
        Ok(self.start + self.stride * i)
    }
    fn indices(&self) -> Range<usize> {
        0..self.n
    }
}
struct Dex<'a> {
    data: Data<'a>,
    strings: Table,
    types: Table,
    protos: Table,
    fields: Table,
    methods: Table,
    classes: Table,
}
impl<'a> Dex<'a> {
    fn open(bytes: &'a [u8], header: usize) -> Result<(Self, usize)> {
        let data = Data(bytes);
        let size = data.word(header + 32)?;
        let header_len = match data.range(header, 8)? {
            b"dex\n041\0" => {
                ensure!(
                    data.word(header + 112)? == bytes.len() && data.word(header + 116)? == header,
                    "inconsistent DEX container"
                );
                120
            }
            b"dex\n039\0" | b"dex\n040\0" | b"dex\n038\0" | b"dex\n037\0" | b"dex\n035\0" => {
                ensure!(header == 0 && size == bytes.len(), "trailing DEX data");
                112
            }
            _ => bail!("unsupported DEX magic"),
        };
        ensure!(
            size >= header_len
                && size.is_multiple_of(4)
                && data.word(header + 36)? == header_len
                && data.word(header + 40)? == 0x12345678,
            "invalid DEX header"
        );
        data.range(header, size)?;
        let dex = Self {
            strings: data.table(header + 56, 4)?,
            types: data.table(header + 64, 4)?,
            protos: data.table(header + 72, 12)?,
            fields: data.table(header + 80, 8)?,
            methods: data.table(header + 88, 8)?,
            classes: data.table(header + 96, 32)?,
            data,
        };
        Ok((dex, header + size))
    }
    fn string(&self, i: usize) -> Result<&'a str> {
        let mut at = self.data.word(self.strings.at(i)?)?;
        let len = self.data.uleb(&mut at)?;
        ensure!(len <= 8192, "unbounded DEX identifier");
        // All frozen Android AIDL descriptors use ASCII. UTF-8 identifiers
        // outside the target classes need only be compared, never decoded.
        let tail = &self.data.0[at..];
        let limit = tail.len().min(3 * len + 1);
        let end = tail[..limit]
            .iter()
            .position(|b| *b == 0)
            .context("DEX string terminator")?;
        let text = std::str::from_utf8(&tail[..end])?;
        ensure!(text.encode_utf16().count() == len, "DEX string length");
        Ok(text)
    }
    fn ty(&self, index: usize) -> Result<&'a str> {
        self.string(self.data.word(self.types.at(index)?)?)
    }
    fn signature(&self, index: usize) -> Result<String> {
        let proto = self.protos.at(index)?;
        let params = self.data.word(proto + 8)?;
        let mut signature = String::from("(");
        if params != 0 {
            let len = self.data.word(params)?;
            ensure!(len <= 255, "AIDL argument count");
            for i in 0..len {
                signature.push_str(self.ty(self.data.half(params + 4 + 2 * i)?)?)
            }
        }
        signature.push(')');
        signature.push_str(self.ty(self.data.word(proto + 4)?)?);
        Ok(signature)
    }
    fn definitions(&self, out: &mut Inventory) -> Result<()> {
        for class in self.classes.indices() {
            let at = self.classes.at(class)?;
            let owner = self.data.word(at)?;
            let name = self.ty(owner)?;
            if !out.wants(name) {
                continue;
            }
            let mut record = self.data.word(at + 24)?;
            let mut values = self.data.word(at + 28)?;
            ensure!(record != 0, "missing definition of {name}");
            let [statics, instances, direct, virtuals] = [
                self.data.uleb(&mut record)?,
                self.data.uleb(&mut record)?,
                self.data.uleb(&mut record)?,
                self.data.uleb(&mut record)?,
            ];
            let initialized = if values == 0 {
                0
            } else {
                self.data.uleb(&mut values)?
            };
            ensure!(
                initialized <= statics
                    && statics + instances <= self.fields.n
                    && direct + virtuals <= self.methods.n,
                "class member count"
            );
            for (is_static, count) in [(true, statics), (false, instances)] {
                let mut index = 0;
                for i in 0..count {
                    let diff = self.data.uleb(&mut record)?;
                    ensure!(i == 0 || diff > 0, "duplicate DEX field");
                    index += diff;
                    let access = self.data.uleb(&mut record)?;
                    let field = self.fields.at(index)?;
                    ensure!(self.data.half(field)? == owner, "foreign field declaration");
                    if !is_static || i >= initialized {
                        continue;
                    }
                    let value = self.data.initializer(&mut values)?;
                    let key = self.string(self.data.word(field + 4)?)?;
                    if out.wants_field(name, key) {
                        ensure!(
                            access & 0x18 == 0x18 && self.ty(self.data.half(field + 2)?)? == "I",
                            "non-constant AIDL field"
                        );
                        out.field(
                            name,
                            key,
                            value.context("expected positive transaction id")?,
                        )?;
                    }
                }
            }
            for count in [direct, virtuals] {
                let mut index = 0;
                for i in 0..count {
                    let diff = self.data.uleb(&mut record)?;
                    ensure!(i == 0 || diff > 0, "duplicate DEX method");
                    index += diff;
                    self.data.uleb(&mut record)?;
                    self.data.uleb(&mut record)?;
                    let method = self.methods.at(index)?;
                    ensure!(
                        self.data.half(method)? == owner,
                        "foreign method declaration"
                    );
                    let key = self.string(self.data.word(method + 4)?)?;
                    if out.wants_method(name, key) {
                        out.method(name, key, &self.signature(self.data.half(method + 2)?)?)?;
                    }
                }
            }
        }
        Ok(())
    }
}

pub fn scan(bytes: &[u8], out: &mut Inventory) -> Result<()> {
    let mut offset = 0;
    ensure!(!bytes.is_empty(), "empty DEX");
    while offset < bytes.len() {
        let (dex, next) = Dex::open(bytes, offset)?;
        dex.definitions(out)
            .with_context(|| format!("reading DEX at offset {offset}"))?;
        offset = next;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_static_constants_are_not_unsigned_ids() {
        for (data, result) in [
            (vec![4, 127], Some(127)),
            (vec![36, 128, 0], Some(128)),
            (vec![4, 128], None),
            (vec![30], None),
            (vec![23, 42], None),
        ] {
            let mut offset = 0;
            assert_eq!(Data(&data).initializer(&mut offset).unwrap(), result);
            assert_eq!(offset, data.len());
        }
        assert!(Data(&[36, 1]).initializer(&mut 0).is_err());
        assert!(Data(&[255; 5]).uleb(&mut 0).is_err());
    }
    #[test]
    fn container_headers_must_cover_exact_inputs() {
        let mut data = vec![0u8; 240];
        for start in [0, 120] {
            data[start..start + 8].copy_from_slice(b"dex\n041\0");
            for (offset, n) in [
                (32, 120u32),
                (36, 120),
                (40, 0x12345678),
                (112, 240),
                (116, start as u32),
            ] {
                data[start + offset..start + offset + 4].copy_from_slice(&n.to_le_bytes());
            }
        }
        let mut inv = Inventory::new().unwrap();
        scan(&data, &mut inv).unwrap();
        for i in [32, 36, 40, 112, 116, 152, 156, 160, 232, 236] {
            data[i] ^= 1;
            assert!(scan(&data, &mut inv).is_err());
            data[i] ^= 1;
        }
        for size in 0..data.len() {
            assert!(scan(&data[..size], &mut inv).is_err())
        }
    }
}
