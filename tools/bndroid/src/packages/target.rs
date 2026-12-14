//! Per-dimension APK targeting for a 320 dpi ARM64 device on API 36.
use super::wire::{INVALID, UNSUPPORTED, parse};
use anyhow::{Result, ensure};
use std::collections::BTreeSet;

const API: u32 = 36;
const ARM64: u32 = 3;
const DPI: u32 = 320;

#[derive(Clone, Copy)]
pub(super) enum Dimension {
    Sdk,
    Abi,
    Density,
    Language,
}
use Dimension::*;

fn language(raw: &[u8]) -> Result<u32> {
    ensure!(
        (2..=3).contains(&raw.len()) && raw.iter().all(u8::is_ascii_lowercase),
        INVALID
    );
    Ok(raw.iter().fold(0, |v, &byte| (v << 8) | u32::from(byte)))
}
fn best_density(values: &BTreeSet<u32>) -> u32 {
    let low = values.range(..=DPI).next_back();
    let high = values.range(DPI..).next();
    match (low, high) {
        (Some(&a), Some(&b)) => {
            // The target lies above the lower density. Prefer downscaling
            // unless the imbalance is substantial. Keep products signed.
            let dpi = i64::from(DPI);
            if (2 * i64::from(a) - dpi) * i64::from(b) > dpi * dpi {
                a
            } else {
                b
            }
        }
        (Some(&only), None) | (None, Some(&only)) => only,
        (None, None) => 0,
    }
}
impl Dimension {
    fn value(self, raw: &[u8]) -> Result<u32> {
        Ok(match self {
            Language => language(raw)?,
            Sdk => {
                let wrapper = parse(raw, &[1], &[], &[])?;
                let sdk = parse(wrapper.get(1), &[], &[1], &[])?.int(1);
                ensure!(sdk <= i32::MAX as u32, INVALID);
                sdk
            }
            Abi => {
                let alias = parse(raw, &[], &[1], &[])?.int(1);
                ensure!((1..=8).contains(&alias), UNSUPPORTED);
                alias
            }
            Density => {
                let density = parse(raw, &[], &[1, 2], &[])?;
                ensure!(density.has(1) != density.has(2), UNSUPPORTED);
                let dpi = match density.int(1) {
                    2 => 120,
                    3 => 160,
                    4 => 213,
                    5 => 240,
                    6 => 320,
                    7 => 480,
                    8 => 640,
                    _ => density.int(2),
                };
                ensure!((1..65534).contains(&dpi), UNSUPPORTED);
                dpi
            }
        })
    }
    fn matches(self, raw: &[u8], locale: &str) -> Result<bool> {
        let targets = parse(raw, &[1, 2], &[], &[1, 2])?;
        let mut values = BTreeSet::new();
        let mut choices = BTreeSet::new();
        for num in [1, 2] {
            for &entry in targets.all(num) {
                let value = self.value(entry)?;
                ensure!(choices.insert(value), INVALID);
                if num == 1 {
                    values.insert(value);
                }
            }
        }
        if choices.is_empty() {
            return Ok(true);
        }
        Ok(match self {
            Sdk => {
                ensure!(values.len() <= 1, INVALID);
                let min = values.first().copied().unwrap_or(0);
                min <= API && !choices.iter().any(|&v| min < v && v <= API)
            }
            Density => values.contains(&best_density(&choices)),
            Abi | Language => {
                let device = if matches!(self, Abi) {
                    ARM64
                } else {
                    language(locale.split('-').next().unwrap_or_default().as_bytes())?
                };
                if values.is_empty() {
                    !choices.contains(&device)
                } else {
                    values.contains(&device)
                }
            }
        })
    }
}
pub(super) struct Match {
    pub enabled: bool,
    pub has_abi: bool,
}
pub(super) fn compatible(raw: &[u8], dims: &[(u32, Dimension)], locale: &str) -> Result<Match> {
    let keys = dims.iter().map(|d| d.0).collect::<Vec<_>>();
    let fields = parse(raw, &keys, &[], &[])?;
    let mut result = Match {
        enabled: true,
        has_abi: false,
    };
    for &(key, dim) in dims {
        if fields.has(key) {
            result.has_abi |= matches!(dim, Abi);
            result.enabled &= dim.matches(fields.get(key), locale)?;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn density_prefers_downscaling() {
        for (choices, expected) in [
            (vec![120, 160, 320, 640], 320),
            (vec![480, 640], 480),
            (vec![213, 240], 240),
            (vec![240, 480], 480),
            (vec![300, 640], 300),
            (vec![100, 65533], 65533),
        ] {
            assert_eq!(best_density(&choices.into_iter().collect()), expected)
        }
    }
    #[test]
    fn language_fallback_and_exclusivity() {
        let raw = b"\x12\x02de\x12\x02zh";
        assert!(Language.matches(raw, "en-US").unwrap());
        assert!(!Language.matches(raw, "zh-CN").unwrap());
        assert!(Language.matches(b"\x0a\x02en\x12\x02en", "en-US").is_err());
    }
}
