//! Keep only the map headers and page counts. The Linux text expansion is
//! several MiB on large apps, and each open description needs a stable view.
use super::{Map, Text, View};
use alloc::vec::Vec;
use core::fmt::Write;

const KIB: u32 = (crate::memory::PAGE_SIZE / 1024) as u32;
const LINE: usize = 28;
const FIELDS: [&[u8]; 8] = [
    b"Size:",
    b"KernelPageSize:",
    b"MMUPageSize:",
    b"Rss:",
    b"Anonymous:",
    b"AnonHugePages:",
    b"Swap:",
    b"Locked:",
];
const DETAIL: usize = FIELDS.len() * LINE;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct Resident {
    pub pages: u32,
    pub anonymous: u32,
}
impl Resident {
    pub fn add(&mut self, other: Self) {
        self.pages += other.pages;
        self.anonymous += other.anonymous;
    }
}

struct Record {
    header_end: u32,
    size_kib: u32,
    rss: Resident,
}

impl Record {
    // Linux aligns the decimal kB values at column 24. All guest spans fit
    // in 9 digits. The base pages are 4 KiB, without THP, swap or mlock.
    fn render(&self, bytes: &mut [u8; DETAIL]) {
        let values = [
            self.size_kib,
            KIB,
            KIB,
            self.rss.pages * KIB,
            self.rss.anonymous * KIB,
            0,
            0,
            0,
        ];
        for ((line, label), mut n) in bytes.chunks_exact_mut(LINE).zip(FIELDS).zip(values) {
            line[..label.len()].copy_from_slice(label);
            line[label.len()..24].fill(b' ');
            line[24..].copy_from_slice(b" kB\n");
            for c in line[label.len()..24].iter_mut().rev() {
                *c = b'0' + (n % 10) as u8;
                n /= 10;
                if n == 0 {
                    break;
                }
            }
        }
    }
}

pub struct Snapshot {
    headers: Vec<u8>,
    records: Vec<Record>,
}

impl From<Vec<u8>> for Snapshot {
    fn from(headers: Vec<u8>) -> Self {
        Self {
            headers,
            records: Vec::new(),
        }
    }
}

impl Snapshot {
    pub(crate) fn capacity(&self) -> usize {
        self.headers.capacity() + self.records.capacity() * core::mem::size_of::<Record>()
    }
    pub fn bytes(&self) -> Option<&[u8]> {
        self.records.is_empty().then_some(&self.headers)
    }
    pub fn read_at(
        &self,
        offset: u64,
        count: usize,
        mut copy: impl FnMut(&[u8]) -> Result<(), i64>,
    ) -> Result<usize, i64> {
        let length = self.headers.len() + self.records.len() * DETAIL;
        if offset >= length as u64 || count == 0 {
            return Ok(0);
        }
        let start = offset as usize;
        let end = start + count.min(length - start);
        if self.records.is_empty() {
            copy(&self.headers[start..end])?;
            return Ok(end - start);
        }
        let mut copied = 0;
        let mut emit = |pos: usize, bytes: &[u8]| {
            let left = start.saturating_sub(pos).min(bytes.len());
            let right = end.saturating_sub(pos).min(bytes.len());
            if left < right {
                copy(&bytes[left..right])?;
                copied += right - left;
            }
            Ok::<(), i64>(())
        };
        // Find the first block that intersects the requested byte range.
        let mut lo = 0;
        let mut hi = self.records.len();
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.records[mid].header_end as usize + (mid + 1) * DETAIL <= start {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut header_start = if lo == 0 {
            0
        } else {
            self.records[lo - 1].header_end as usize
        };
        let mut detail = [0; DETAIL];
        for (i, row) in self.records.iter().enumerate().skip(lo) {
            let header_end = row.header_end as usize;
            let pos = header_start + i * DETAIL;
            if pos >= end {
                break;
            }
            let result = emit(pos, &self.headers[header_start..header_end]).and_then(|()| {
                let pos = header_end + i * DETAIL;
                if pos < end {
                    row.render(&mut detail);
                    emit(pos, &detail)?;
                }
                Ok(())
            });
            if let Err(error) = result {
                return if copied > 0 { Ok(copied) } else { Err(error) };
            }
            header_start = header_end;
        }
        Ok(copied)
    }
}

pub struct Mappings {
    view: View,
    text: Text,
    records: Vec<Record>,
}

impl Mappings {
    pub fn new(view: View) -> Self {
        Self {
            view,
            text: Text::new(),
            records: Vec::new(),
        }
    }
    pub fn header_bytes(&self) -> usize {
        self.text.bytes_written()
    }
    pub fn append(&mut self, map: &Map<'_>, rss: Resident) -> Result<(), i64> {
        map.append(&mut self.text)?;
        if self.view == View::Smaps {
            let size_kib = u32::try_from((map.end - map.start) / 1024).map_err(|_| 75)?;
            if rss.anonymous > rss.pages || rss.pages > size_kib / KIB {
                return Err(22);
            }
            self.records.try_reserve(1).map_err(|_| 12)?;
            self.records.push(Record {
                header_end: self.header_bytes() as u32,
                size_kib,
                rss,
            });
        }
        Ok(())
    }
    pub fn finish(self) -> Snapshot {
        Snapshot {
            headers: self.text.finish(),
            records: self.records,
        }
    }
}

pub fn rollup(start: u64, end: u64, resident: u64, anonymous: u64) -> Result<Snapshot, i64> {
    let mut text = Text::new();
    if start < end {
        writeln!(text, "{start:x}-{end:x} ---p 00000000 00:00 0 [rollup]").map_err(|_| 12)?;
        for (key, pages) in [
            ("Rss:", resident),
            ("Anonymous:", anonymous),
            ("AnonHugePages:", 0),
            ("Swap:", 0),
            ("Locked:", 0),
        ] {
            writeln!(text, "{key:<15}{:>9} kB", pages * u64::from(KIB)).map_err(|_| 12)?;
        }
    }
    Ok(text.finish().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_reads_seek_and_partial_copy_keep_header_boundaries() {
        let mut list = Mappings::new(View::Smaps);
        let mut row = Map {
            start: 0x1000,
            end: 0x3000,
            read: true,
            write: true,
            execute: false,
            shared: false,
            offset: 0,
            inode: 0,
            name: "[stack]",
        };
        list.append(
            &row,
            Resident {
                pages: 2,
                anonymous: 2,
            },
        )
        .unwrap();
        row.start = 0x4000;
        row.end = 0x14000;
        row.name = "/data/app/main.apk";
        row.inode = 15;
        list.append(
            &row,
            Resident {
                pages: 3,
                anonymous: 1,
            },
        )
        .unwrap();
        let snapshot = list.finish();
        let mut whole = Vec::new();
        let n = snapshot
            .read_at(0, usize::MAX, |b| {
                whole.extend_from_slice(b);
                Ok(())
            })
            .unwrap();
        let text = core::str::from_utf8(&whole).unwrap();
        assert!(
            text.starts_with(
                "1000-3000 rw-p 00000000 00:00 0 [stack]\nSize:                  8 kB\n"
            )
        );
        assert!(text.contains("/data/app/main.apk\nSize:                 64 kB\n"));
        assert!(text.contains("Rss:                  12 kB\nAnonymous:             4 kB\n"));
        assert!(text.ends_with("Locked:                0 kB\n"));
        for start in 0..=n {
            let mut part = Vec::new();
            let size = snapshot
                .read_at(start as u64, 79, |s| {
                    part.extend_from_slice(s);
                    Ok(())
                })
                .unwrap();
            assert_eq!(size, 79.min(n - start));
            assert_eq!(part, whole[start..start + size]);
        }
        assert_eq!(snapshot.read_at(u64::MAX, 10, |_| panic!()), Ok(0));
        assert_eq!(snapshot.read_at(0, usize::MAX, |_| Err(14)), Err(14));
        let mut first = true;
        assert_eq!(
            snapshot.read_at(0, usize::MAX, |_| {
                if core::mem::take(&mut first) {
                    Ok(())
                } else {
                    Err(14)
                }
            }),
            Ok(text.lines().next().unwrap().len() + 1)
        );
        let summary = rollup(0x1000, 0x14000, 5, 3).unwrap();
        let text = core::str::from_utf8(summary.bytes().unwrap()).unwrap();
        assert!(
            text.contains(" [rollup]\nRss:                  20 kB\nAnonymous:            12 kB\n")
        );
    }
}
