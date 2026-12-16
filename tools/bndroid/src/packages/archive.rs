//! ZIP admission before we pass any candidate to SDK tools. Never turn a
//! member name into a host path. A classic ZIP footer also bounds the count
//! before the ZIP crate can collapse duplicate names in its lookup table.
use super::{
    Profile,
    snapshot::{self, Snapshot},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};
use zip::{CompressionMethod, ZipArchive};

const APK_ENTRIES: usize = u16::MAX as usize;
const INVALID: &str = "Unreadable APK archive";
const MISSING: &str = "Missing DEX/manifest, duplicate entries or oversized APK";
pub(super) const PACKED: &str = "APK exceeds the temporary rootfs budget";
pub(super) const UNPACKED: &str = "Uncompressed APK exceeds the session budget";
pub(super) const INSTALLED: &str = "APK and extracted libraries exceed the session budget";
type Archive = ZipArchive<BufReader<File>>;

pub(super) fn open(file: File, max: usize, reason: &'static str) -> Result<Archive> {
    checked_zip(BufReader::with_capacity(128 * 1024, file), max, reason)
}
pub(crate) fn checked_zip<T: Read + Seek>(
    mut file: T,
    max: usize,
    reason: &'static str,
) -> Result<ZipArchive<T>> {
    let length = file.seek(SeekFrom::End(0))?;
    let count = length.min(65535 + 22) as usize;
    ensure!(count >= 22, reason);
    file.seek(SeekFrom::End(-(count as i64)))?;
    let mut footer = vec![0u8; count];
    file.read_exact(&mut footer)?;
    let eocd = (0..=count - 22)
        .rev()
        .find(|&pos| {
            footer[pos..].starts_with(b"PK\x05\x06")
                && pos + 22 + usize::from(u16::from_le_bytes([footer[pos + 20], footer[pos + 21]]))
                    == count
        })
        .context(reason)?;
    let end = &footer[eocd..eocd + 22];
    ensure!(end[4..8] == [0; 4] && end[8..10] == end[10..12], reason);
    let entries = usize::from(u16::from_le_bytes([end[10], end[11]]));
    let central_size = u64::from(u32::from_le_bytes(end[12..16].try_into()?));
    let central_start = u64::from(u32::from_le_bytes(end[16..20].try_into()?));
    ensure!(
        (1..=max).contains(&entries)
            && central_size <= 64 * 1024 * 1024
            && central_start + central_size == length - count as u64 + eocd as u64,
        reason
    );
    file.rewind()?;
    let archive = ZipArchive::new(file).context(reason)?;
    ensure!(
        archive.len() == entries
            && archive.central_directory_start() == central_start
            && archive.offset() == 0,
        reason
    );
    Ok(archive)
}
pub(super) fn canonical(name: &str) -> bool {
    let bare = name.strip_suffix('/').unwrap_or(name);
    !name.contains(['\\', '\0']) && bare.split('/').all(|part| !matches!(part, "" | "." | ".."))
}
pub(super) fn allowed(method: CompressionMethod) -> bool {
    matches!(
        method,
        CompressionMethod::Stored | CompressionMethod::Deflated
    )
}

#[derive(Debug)]
pub(super) struct Member {
    pub original: String,
    pub snapshot: Snapshot,
    pub dex: Vec<String>,
    pub native: Vec<(String, u64)>,
    pub unpacked: u64,
}
fn standalone_dex(header: &[u8; 44], size: u64) -> bool {
    // DEX 041 containers use a different header and may hold many files.
    header.starts_with(b"dex\n")
        && matches!(
            &header[4..8],
            b"035\0" | b"037\0" | b"038\0" | b"039\0" | b"040\0"
        )
        && (112..=u32::MAX as u64).contains(&size)
        && header[32..36] == (size as u32).to_le_bytes()
        && header[36..40] == 112u32.to_le_bytes()
        && header[40..44] == 0x1234_5678u32.to_le_bytes()
}

pub(crate) fn arm64_shared_object(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x7fELF\x02\x01") && bytes.get(16..20) == Some(&[3, 0, 183, 0])
}

// Some published archives contain an ancillary object which was transcoded
// as UTF-8 with replacements. It cannot be loaded as ELF. Keep the signed
// data byte-for-byte and read-only, only alongside a usable arm64 object.
// Never silently accept another ABI or attempt to repair executable bytes.
fn transcoded_data(bytes: &[u8]) -> bool {
    bytes.len() >= 64
        && bytes.starts_with(b"\x7fELF\x02\x01\x01")
        && bytes.get(16..22) == Some(&[3, 0, 0xef, 0xbf, 0xbd, 0])
        && std::str::from_utf8(bytes).is_ok()
}

fn library_name(name: &str) -> bool {
    let Some(stem) = name.strip_prefix("lib").and_then(|s| s.strip_suffix(".so")) else {
        return false;
    };
    let stem = stem.strip_suffix(".$cso").unwrap_or(stem);
    !stem.is_empty()
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
}

// Some packages ship compressed objects, small descriptors, and an index
// alongside the ELF files. The signed container stays opaque to the host.
// Admit them only as a set; no executable permissions are granted to data.
fn container_data(name: &str, header: &[u8], names: &std::collections::BTreeSet<&str>) -> bool {
    if !names.contains("libcso.meta.so") {
        return false;
    }
    if name == "libcso.meta.so" {
        return names.iter().any(|s| s.ends_with(".$cso.so")) && !header.starts_with(b"\x7fELF");
    }
    if let Some(stem) = name.strip_suffix(".$cso.so") {
        return header.starts_with(b"CSOP") && names.contains(format!("{stem}.so").as_str());
    }
    header.starts_with(b"CSOS")
        && name
            .strip_suffix(".so")
            .is_some_and(|stem| names.contains(format!("{stem}.$cso.so").as_str()))
}

impl Member {
    pub fn inspect(
        original: String,
        snapshot: Snapshot,
        profile: Profile,
        remaining: u64,
    ) -> Result<Self> {
        let mut archive = open(File::open(&snapshot.path)?, APK_ENTRIES, INVALID)?;
        ensure!(
            archive.index_for_name("AndroidManifest.xml").is_some(),
            MISSING
        );
        let mut dex = Vec::new();
        let mut native = Vec::new();
        let mut has_lib = false;
        let mut unpacked = 0u64;
        for index in 0..archive.len() {
            let entry = archive.by_index_raw(index).context(INVALID)?;
            ensure!(
                !entry.encrypted()
                    && allowed(entry.compression())
                    && !entry.name_raw().contains(&0),
                INVALID
            );
            let path = entry.name();
            ensure!(canonical(path), "Noncanonical APK entry");
            unpacked = unpacked.checked_add(entry.size()).context(UNPACKED)?;
            ensure!(unpacked <= remaining, UNPACKED);
            if path.to_ascii_lowercase().ends_with(".dex") {
                dex.push(path.to_owned())
            }
            if profile.is_guest() && path.starts_with("lib/") && path.ends_with(".so") {
                has_lib = true;
                if let Some(name) = path.strip_prefix("lib/arm64-v8a/") {
                    ensure!(library_name(name), "Unsupported native library path");
                    native.push((name.to_owned(), entry.size()));
                }
            }
        }
        ensure!(
            !has_lib || !native.is_empty(),
            "APK does not include arm64-v8a libraries"
        );
        Ok(Self {
            original,
            snapshot,
            dex,
            native,
            unpacked,
        })
    }
    pub fn check_code(&self, kind: &str) -> Result<()> {
        if kind == "base" {
            ensure!(
                self.dex.iter().any(|p| p == "classes.dex"),
                "Corrupt APK or missing standard DEX"
            );
            return Ok(());
        }
        if kind != "code" {
            ensure!(self.dex.is_empty(), "Executable split APK");
            return Ok(());
        }
        let mut expected = vec![String::from("classes.dex")];
        expected.extend((2..=self.dex.len()).map(|n| format!("classes{n}.dex")));
        let mut actual = self.dex.clone();
        expected.sort_unstable();
        actual.sort_unstable();
        ensure!(expected == actual, "Invalid feature DEX");
        let mut apk = open(File::open(&self.snapshot.path)?, APK_ENTRIES, INVALID)?;
        for path in actual {
            let mut header = [0; 4];
            apk.by_name(&path)
                .context(INVALID)?
                .read_exact(&mut header)
                .context("Invalid feature DEX")?;
            ensure!(&header == b"dex\n", "Invalid feature DEX");
        }
        Ok(())
    }
    /// The custom guest needs real ELF files and cannot depend on Android's
    /// PackageInstaller to check content. Verify each CRC into a bounded sink.
    pub fn materialize(
        &self,
        root: &Path,
        base: bool,
        libs: &mut BTreeMap<String, Snapshot>,
    ) -> Result<bool> {
        if base {
            self.check_code("base")?
        }
        let mut archive = open(File::open(&self.snapshot.path)?, APK_ENTRIES, INVALID)?;
        let mut buffer = vec![0u8; 128 * 1024];
        let names: std::collections::BTreeSet<_> =
            self.native.iter().map(|(n, _)| n.as_str()).collect();
        let mut has_elf = false;
        let mut has_transcoded = false;
        // This is a sizing hint only. Scan standard dex entries while
        // checking their CRCs, retaining a short overlap across reads.
        const WEBVIEW: &[u8] = b"Landroid/webkit/WebView;";
        let mut webview = false;
        let error = "Expected little-endian AArch64 shared library";
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).context(INVALID)?;
            let path = entry.name().to_owned();
            let mut left = entry.size();
            if let Some(name) = path
                .strip_prefix("lib/arm64-v8a/")
                .filter(|n| n.ends_with(".so"))
            {
                ensure!(
                    !libs.contains_key(name),
                    "Duplicate split or native library"
                );
                // Some apps store an extra DEX module under an ABI path.
                // Preserve its signed bytes as read-only app data, never as
                // a host library. Only arm64_shared_object grants execute bits.
                let mut header = [0u8; 44];
                entry.read_exact(&mut header[..20]).context(error)?;
                let elf = arm64_shared_object(&header);
                has_elf |= elf;
                let mut check_text = false;
                let prefix = if header.starts_with(b"dex\n") {
                    entry.read_exact(&mut header[20..]).context(error)?;
                    ensure!(standalone_dex(&header, left), error);
                    &header[..]
                } else {
                    if !elf && !container_data(name, &header, &names) {
                        ensure!(left <= 4 << 20 && header[18..20] == [0xef, 0xbf], error);
                        check_text = true;
                    }
                    &header[..20]
                };
                let library = snapshot::copy(
                    prefix.chain(entry),
                    left,
                    &root.join(format!("native-{}.bin", libs.len())),
                )?;
                if check_text {
                    ensure!(transcoded_data(&std::fs::read(&library.path)?), error);
                    has_transcoded = true;
                }
                libs.insert(name.to_owned(), library);
                continue;
            }
            if base && path == "classes.dex" {
                let mut head = [0u8; 4];
                entry.read_exact(&mut head).context(INVALID)?;
                ensure!(&head == b"dex\n", "Corrupt APK or missing standard DEX");
                left = left.checked_sub(4).context(INVALID)?;
            }
            let dex = path.starts_with("classes") && path.ends_with(".dex") && !path.contains('/');
            let mut overlap = 0;
            loop {
                let used = entry.read(&mut buffer[overlap..]).context(INVALID)?;
                if used == 0 {
                    break;
                }
                left = left.checked_sub(used as u64).context(INVALID)?;
                if dex && !webview {
                    let end = overlap + used;
                    webview = memchr::memmem::find(&buffer[..end], WEBVIEW).is_some();
                    overlap = end.min(WEBVIEW.len() - 1);
                    buffer.copy_within(end - overlap..end, 0);
                }
            }
            if left != 0 {
                bail!(INVALID)
            }
        }
        ensure!(!has_transcoded || has_elf, error);
        Ok(webview)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};
    #[test]
    fn only_complete_utf8_data_with_a_replaced_machine_field_is_inert() {
        let mut data = [0u8; 66];
        data[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        data[16..22].copy_from_slice(&[3, 0, 0xef, 0xbf, 0xbd, 0]);
        assert!(transcoded_data(&data));
        assert!(!arm64_shared_object(&data));
        assert!(!transcoded_data(&data[..30]));
        data[65] = 0x80;
        assert!(!transcoded_data(&data));
        data[65] = 0;
        data[18..22].copy_from_slice(&[62, 0, 1, 0]);
        assert!(!transcoded_data(&data));
    }
    #[test]
    fn compressed_objects_stay_paired_and_cannot_change_the_archive_path() {
        for valid in ["libdata.$cso.so", "libdata.so", "libc++_shared.so"] {
            assert!(library_name(valid));
        }
        for invalid in [
            "lib.so",
            "lib.$cso.so",
            "libdata$HOME.so",
            "lib/other.so",
            "libname.so/../libx.so",
        ] {
            assert!(!library_name(invalid));
        }
        let names = ["liba.$cso.so", "liba.so", "libcso.meta.so"]
            .into_iter()
            .collect();
        assert!(container_data("liba.$cso.so", b"CSOP", &names));
        assert!(container_data("liba.so", b"CSOS", &names));
        assert!(!container_data("libb.so", b"CSOS", &names));
        assert!(!container_data("liba.so", b"CSOP", &names));
        assert!(!container_data("libcso.meta.so", b"\x7fELF", &names));
        assert!(!container_data("liba.so", b"CSOS", &Default::default()));
    }

    #[test]
    fn features_require_contiguous_numbered_dex() {
        let tmp = tempfile::tempdir().unwrap();
        for (index, (dexes, ok)) in [
            (vec![], false),
            (vec!["classes2.dex"], false),
            (vec!["classes.dex", "classes3.dex"], false),
            (vec!["classes.dex", "assets/classes.dex"], false),
            (vec!["classes.dex", "classes2.dex"], true),
        ]
        .into_iter()
        .enumerate()
        {
            let path = tmp.path().join(format!("feature-{index}.apk"));
            let mut archive = ZipWriter::new(File::create_new(&path).unwrap());
            let options = SimpleFileOptions::default();
            archive.start_file("AndroidManifest.xml", options).unwrap();
            archive.write_all(b"manifest").unwrap();
            for name in &dexes {
                archive.start_file(*name, options).unwrap();
                archive.write_all(b"dex\n039\0").unwrap()
            }
            let len = archive.finish().unwrap().metadata().unwrap().len();
            let snapshot = Snapshot {
                size: len,
                path,
                sha256: String::new(),
            };
            let item = Member::inspect("test.apk".into(), snapshot, Profile::Guest, 1024).unwrap();
            assert_eq!(item.check_code("code").is_ok(), ok);
            for kind in ["resources", "config"] {
                assert_eq!(item.check_code(kind).is_ok(), dexes.is_empty())
            }
        }
    }
}
