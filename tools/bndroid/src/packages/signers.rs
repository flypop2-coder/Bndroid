//! Parse only certificate rows for current signers from a successful SDK
//! verification. Source-stamp rows and public-key hashes are unrelated.
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, BTreeSet};

const INVALID: &str = "Missing, oversized or ambiguous signer set";

fn positive(text: &str) -> Result<u32> {
    ensure!(
        (1..=10).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit()),
        INVALID
    );
    let n = text.parse::<u32>().context(INVALID)?;
    ensure!((1..=i32::MAX as u32).contains(&n), INVALID);
    Ok(n)
}

pub(crate) fn current(report: &str) -> Result<Vec<String>> {
    let mut count = None;
    let mut signers = BTreeMap::new();
    let mut ranges = Vec::new();
    for row in report.lines() {
        if let Some(n) = row.strip_prefix("Number of signers: ") {
            ensure!(count.is_none() && n.len() <= 3, INVALID);
            count = Some(positive(n)?);
        }
        let Some(row) = row.strip_prefix("Signer ") else {
            continue;
        };
        if !row.contains(" certificate SHA-256 digest:") {
            continue;
        }
        let (owner, hash) = row
            .split_once(" certificate SHA-256 digest: ")
            .context(INVALID)?;
        ensure!(
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                && signers.len() + ranges.len() < 16,
            INVALID
        );
        if let Some(number) = owner.strip_prefix('#') {
            let index = positive(number)?;
            ensure!(
                !number.starts_with('0')
                    && index <= 16
                    && ranges.is_empty()
                    && signers.insert(index, hash).is_none(),
                INVALID
            );
        } else {
            ensure!(signers.is_empty(), INVALID);
            let sdk = owner
                .strip_prefix("(minSdkVersion=")
                .and_then(|v| v.strip_suffix(')'))
                .context(INVALID)?;
            let (a, b) = sdk.split_once(", maxSdkVersion=").context(INVALID)?;
            let (low, high) = (positive(a)?, positive(b)?);
            ensure!(
                low <= high
                    && !ranges
                        .iter()
                        .any(|&(start, end, _)| low <= end && start <= high),
                INVALID
            );
            ranges.push((low, high, hash));
        }
    }
    for (low, high, hash) in ranges {
        if (low..=high).contains(&36) {
            signers.insert(1, hash);
        }
    }
    let n = signers.len() as u32;
    ensure!(
        n != 0
            && count.unwrap_or(n) == n
            && signers.keys().copied().eq(1..=n)
            && signers.values().collect::<BTreeSet<_>>().len() == signers.len(),
        INVALID
    );
    Ok(signers.into_values().map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotation_stamp_and_co_signing() {
        let old = "1".repeat(64);
        let new = "2".repeat(64);
        let legacy = format!(
            "Signer (minSdkVersion=24, maxSdkVersion=32) certificate SHA-256 digest: {old}"
        );
        let active = format!(
            "Signer (minSdkVersion=33, maxSdkVersion=2147483647) certificate SHA-256 digest: {new}"
        );
        let stamp = format!("Source Stamp Signer certificate SHA-256 digest: {old}");
        let row = format!("Signer #1 certificate SHA-256 digest: {new}");
        let report = format!("Number of signers: 1\n{active}\n{legacy}\n{stamp}");
        assert_eq!(current(&report).unwrap(), [new.as_str()]);
        assert_eq!(current(&format!("{row}\n{stamp}")).unwrap(), [new.as_str()]);
        let both = format!("{row}\n{}", row.replace("#1", "#2").replace(&new, &old));
        assert_eq!(current(&both).unwrap(), [new.as_str(), old.as_str()]);
        for invalid in [
            legacy,
            stamp,
            format!("{row}\n{active}"),
            format!("{row}\n{row}"),
            row.replace("#1", "#2"),
            report.replace("=32", "=36"),
            report.replace("=33", "=37"),
            report.replace("signers: 1", "signers: 2"),
            report.replace("=24", "=35"),
            both.replace(&old, &new),
        ] {
            assert!(current(&invalid).is_err())
        }
    }
}
