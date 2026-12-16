//! Bounded formatting of process-owned Linux proc snapshots.
pub mod smaps;
pub mod task;
use alloc::vec::Vec;
use core::fmt::{self, Write};
pub use smaps::Snapshot;

// Framework permits four times the ART VMA count. Its real shutdown map scan
// exceeds 128 KiB even with ample free heap; retain a proportional text bound.
pub const MAX_SNAPSHOT: usize = if cfg!(feature = "framework-runtime") {
    512 * 1024
} else {
    128 * 1024
};
/// Linux exposes a new RFC 4122 version 4 UUID once per boot, shared by
/// all processes. It is independent of process IDs and host identities.
pub fn boot_id(mut random: [u8; 16]) -> [u8; 37] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    random[6] = (random[6] & 15) | 0x40;
    random[8] = (random[8] & 63) | 0x80;
    let mut text = [b'-'; 37];
    let mut n = 0;
    for (i, byte) in random.into_iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            n += 1;
        }
        text[n] = HEX[(byte >> 4) as usize];
        text[n + 1] = HEX[(byte & 15) as usize];
        n += 2;
    }
    text[36] = b'\n';
    text
}

pub struct Text(Vec<u8>);
impl Text {
    pub fn new() -> Self {
        Self(Vec::new())
    }
    pub fn finish(self) -> Vec<u8> {
        self.0
    }
    pub fn bytes_written(&self) -> usize {
        self.0.len()
    }
}
impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}
impl Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if self
            .0
            .len()
            .checked_add(text.len())
            .is_none_or(|n| n > MAX_SNAPSHOT)
        {
            return Err(fmt::Error);
        }
        self.0.try_reserve(text.len()).map_err(|_| fmt::Error)?;
        self.0.extend_from_slice(text.as_bytes());
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Stat,
    Status,
    Statm,
    Maps,
    Smaps,
    Rollup,
    Comm,
}
impl View {
    pub fn parse(path: &str) -> Option<Self> {
        match path {
            "proc/self/comm" => Some(Self::Comm),
            "proc/self/stat" => Some(Self::Stat),
            "proc/self/statm" => Some(Self::Statm),
            "proc/self/status" => Some(Self::Status),
            "proc/self/maps" => Some(Self::Maps),
            "proc/self/smaps" => Some(Self::Smaps),
            "proc/self/smaps_rollup" => Some(Self::Rollup),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct Breakdown {
    pub shared_pages: u64,
    pub file_pages: u64,
    pub code_bytes: u64,
    pub data_bytes: u64,
    pub stack_bytes: u64,
}

pub fn meminfo(total: u64, free: u64) -> Result<Vec<u8>, i64> {
    let mut text = Text::new();
    // The guest has no swap or separately reclaimable system page cache.
    for (field, bytes) in [
        ("MemTotal:", total),
        ("MemFree:", free),
        ("MemAvailable:", free),
        ("Buffers:", 0),
        ("Cached:", 0),
        ("SwapCached:", 0),
        ("SwapTotal:", 0),
        ("SwapFree:", 0),
    ] {
        writeln!(text, "{field:<15} {:>8} kB", bytes / 1024).map_err(|_| 12)?;
    }
    Ok(text.finish())
}

impl Stat {
    fn comm<'a>(&self, buf: &'a mut [u8; 16]) -> Result<&'a str, i64> {
        *buf = self.name;
        for byte in buf.iter_mut() {
            if *byte != 0 && !byte.is_ascii_graphic() && *byte != b' ' {
                *byte = b'?';
            }
        }
        let n = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
        core::str::from_utf8(&buf[..n]).map_err(|_| 22)
    }

    pub fn command(&self) -> Result<Vec<u8>, i64> {
        let length = self
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.name.len());
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(length + 1).map_err(|_| 12)?;
        bytes.extend_from_slice(&self.name[..length]);
        bytes.push(b'\n');
        Ok(bytes)
    }
    pub fn statm(&self, memory: &Breakdown) -> Result<Vec<u8>, i64> {
        let page = crate::memory::PAGE_SIZE as u64;
        let mut text = Text::new();
        writeln!(
            text,
            "{} {} {} {} 0 {} 0",
            self.virtual_bytes / page,
            self.resident_pages,
            memory.shared_pages + memory.file_pages,
            memory.code_bytes / page,
            (memory.data_bytes + memory.stack_bytes) / page
        )
        .map_err(|_| 12)?;
        Ok(text.finish())
    }

    pub fn status(
        &self,
        memory: &Breakdown,
        owner: crate::linux_launch::Credentials,
    ) -> Result<Vec<u8>, i64> {
        let mut text = Text::new();
        let mut buf = [0; 16];
        writeln!(text, "Name:\t{}", self.comm(&mut buf)?).map_err(|_| 12)?;
        writeln!(text, "Umask:\t{:04o}", self.umask).map_err(|_| 12)?;
        let state = if self.state == 'S' {
            "S (sleeping)"
        } else {
            "R (running)"
        };
        writeln!(
            text,
            "State:\t{state}\nTgid:\t{}\nPid:\t{}\nPPid:\t{}\nTracerPid:\t0",
            self.tgid, self.pid, self.parent
        )
        .map_err(|_| 12)?;
        for (key, value) in [("Uid", owner.uid), ("Gid", owner.gid)] {
            writeln!(text, "{key}:\t{value}\t{value}\t{value}\t{value}").map_err(|_| 12)?;
        }
        let page = crate::memory::PAGE_SIZE as u64;
        let anonymous = self
            .resident_pages
            .saturating_sub(memory.file_pages + memory.shared_pages);
        for (key, bytes) in [
            ("VmSize", self.virtual_bytes),
            ("VmHWM", self.peak_pages * page),
            ("VmRSS", self.resident_pages * page),
            ("RssAnon", anonymous * page),
            ("RssFile", memory.file_pages * page),
            ("RssShmem", memory.shared_pages * page),
            ("VmData", memory.data_bytes),
            ("VmStk", memory.stack_bytes),
            ("VmExe", self.code_end.saturating_sub(self.code_start)),
            ("VmSwap", 0),
        ] {
            writeln!(text, "{key}:\t{:>8} kB", bytes / 1024).map_err(|_| 12)?;
        }
        writeln!(
            text,
            "Threads:\t{}\nSigBlk:\t{:016x}\nCpus_allowed:\t1\nCpus_allowed_list:\t0\nMems_allowed:\t1\nMems_allowed_list:\t0",
            self.threads, self.blocked_signals
        )
        .map_err(|_| 12)?;
        writeln!(
            text,
            "NoNewPrivs:\t{}\nSeccomp:\t{}\nSeccomp_filters:\t{}",
            u8::from(self.no_new_privs),
            if self.filters > 0 { 2 } else { 0 },
            self.filters
        )
        .map_err(|_| 12)?;
        writeln!(
            text,
            "voluntary_ctxt_switches:\t{}\nnonvoluntary_ctxt_switches:\t{}",
            self.usage.voluntary, self.usage.involuntary
        )
        .map_err(|_| 12)?;
        Ok(text.finish())
    }
}

pub struct Stat {
    pub tgid: u32,
    pub pid: u32,
    pub parent: u32,
    pub name: [u8; 16],
    pub state: char,
    pub user_ticks: u64,
    pub kernel_ticks: u64,
    pub usage: crate::linux_abi::Usage,
    pub peak_pages: u64,
    pub umask: u32,
    pub no_new_privs: bool,
    pub filters: u32,
    pub nice: i8,
    pub threads: u64,
    pub start_ticks: u64,
    pub virtual_bytes: u64,
    pub resident_pages: u64,
    pub resident_limit: u64,
    pub code_start: u64,
    pub code_end: u64,
    pub stack_start: u64,
    pub blocked_signals: u64,
}
impl Stat {
    pub fn text(&self) -> Result<Vec<u8>, i64> {
        let mut text = Text::new();
        let mut name = [0; 16];
        let comm = self.comm(&mut name)?;
        write!(text, "{} ({}) {}", self.pid, comm, self.state).map_err(|_| 12)?;
        let mut fields = [0u64; 49]; // fields 4..52, inclusive.
        for (field, value) in [
            (4, self.parent as u64),
            (5, self.tgid as u64),
            (6, self.tgid as u64),
            (10, self.usage.minor),
            (14, self.user_ticks),
            (15, self.kernel_ticks),
            (18, (20 + i32::from(self.nice)) as u64),
            (20, self.threads),
            (22, self.start_ticks),
            (23, self.virtual_bytes),
            (24, self.resident_pages),
            (25, self.resident_limit),
            (26, self.code_start),
            (27, self.code_end),
            (28, self.stack_start),
            (32, self.blocked_signals),
        ] {
            fields[field - 4] = value;
        }
        for (index, value) in fields.into_iter().enumerate() {
            if index + 4 == 19 {
                write!(text, " {}", self.nice).map_err(|_| 12)?;
            } else {
                write!(text, " {value}").map_err(|_| 12)?;
            }
        }
        writeln!(text).map_err(|_| 12)?;
        Ok(text.finish())
    }
}

#[derive(Clone, Copy)]
pub struct Map<'a> {
    pub start: u64,
    pub end: u64,
    pub read: bool,
    pub write: bool,
    pub execute: bool,
    pub shared: bool,
    pub offset: u64,
    pub inode: u64,
    pub name: &'a str,
}
impl Map<'_> {
    pub fn append(&self, text: &mut Text) -> Result<(), i64> {
        if self.start >= self.end
            || !self.start.is_multiple_of(4096)
            || !self.end.is_multiple_of(4096)
        {
            return Err(22);
        }
        write!(
            text,
            "{:x}-{:x} {}{}{}{} {:08x} {} {}",
            self.start,
            self.end,
            if self.read { 'r' } else { '-' },
            if self.write { 'w' } else { '-' },
            if self.execute { 'x' } else { '-' },
            if self.shared { 's' } else { 'p' },
            self.offset,
            if self.inode == 0 { "00:00" } else { "00:01" },
            self.inode
        )
        .map_err(|_| 12)?;
        if !self.name.is_empty() {
            write!(
                text,
                " {}{}",
                if self.name.starts_with('[') || self.name.starts_with('/') {
                    ""
                } else {
                    "/"
                },
                self.name
            )
            .map_err(|_| 12)?;
        }
        writeln!(text).map_err(|_| 12)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boot_uuid_sets_only_version_and_variant_bits() {
        assert_eq!(&boot_id([0; 16]), b"00000000-0000-4000-8000-000000000000\n");
        assert_eq!(
            &boot_id([255; 16]),
            b"ffffffff-ffff-4fff-bfff-ffffffffffff\n"
        );
    }
    #[test]
    fn device_maps_preserve_an_absolute_path() {
        let mut text = Text::new();
        Map {
            start: 0x1000,
            end: 0x2000,
            read: true,
            write: false,
            execute: false,
            shared: true,
            offset: 0,
            inode: 9,
            name: "/dev/hwbinder",
        }
        .append(&mut text)
        .unwrap();
        assert!(text.finish().ends_with(b" /dev/hwbinder\n"));
    }
    #[test]
    #[cfg(feature = "framework-runtime")]
    fn framework_maps_exceed_the_art_text_bound_without_truncating() {
        let mut text = Text::new();
        for i in 0..2063u64 {
            Map {
                start: 0x800000000 + i * 8192,
                end: 0x800001000 + i * 8192,
                read: true,
                write: false,
                execute: false,
                shared: false,
                offset: i * 4096,
                inode: i + 100,
                name: "apex/com.android.art/lib64/libart.so",
            }
            .append(&mut text)
            .unwrap();
        }
        let bytes = text.finish();
        assert!(bytes.len() > 128 * 1024 && bytes.len() < MAX_SNAPSHOT);
        assert_eq!(bytes.iter().filter(|b| **b == b'\n').count(), 2063);
        assert!(bytes.ends_with(b" /apex/com.android.art/lib64/libart.so\n"));
    }
    #[test]
    fn stat_field_positions_and_parenthesized_names_follow_proc_abi() {
        let mut name = [0; 16];
        name[..9].copy_from_slice(b"a ) name!");
        let stat = Stat {
            tgid: 42,
            pid: 42,
            parent: 1,
            name,
            state: 'R',
            user_ticks: 17,
            kernel_ticks: 23,
            usage: crate::linux_abi::Usage {
                minor: 12,
                ..crate::linux_abi::Usage::EMPTY
            },
            peak_pages: 12,
            umask: 0o022,
            no_new_privs: true,
            filters: 1,
            nice: 7,
            threads: 4,
            start_ticks: 8,
            virtual_bytes: 0x100000,
            resident_pages: 9,
            resident_limit: 0x200000,
            code_start: 0x2000,
            code_end: 0x3000,
            stack_start: 0x7000,
            blocked_signals: 0x20,
        };
        let bytes = stat.text().unwrap();
        let line = core::str::from_utf8(&bytes).unwrap();
        assert!(line.starts_with("42 (a ) name!) R "));
        let fields: alloc::vec::Vec<_> = line
            .rsplit_once(") ")
            .unwrap()
            .1
            .split_whitespace()
            .collect();
        assert_eq!(fields.len(), 50);
        for (number, expected) in [
            (4, "1"),
            (10, "12"),
            (14, "17"),
            (15, "23"),
            (18, "27"),
            (19, "7"),
            (20, "4"),
            (22, "8"),
            (24, "9"),
            (28, "28672"),
            (32, "32"),
        ] {
            assert_eq!(fields[number - 3], expected);
        }
        let thread = Stat { pid: 1051, ..stat };
        let status = thread
            .status(
                &Breakdown::default(),
                crate::linux_launch::Credentials::APPLICATION,
            )
            .unwrap();
        let text = core::str::from_utf8(&status).unwrap();
        assert!(text.contains("Tgid:\t42\nPid:\t1051\nPPid:\t1"));
        assert!(text.contains("Cpus_allowed_list:\t0\n"));
        assert!(thread.command().unwrap().ends_with(b"\n"));
        assert!(
            thread
                .text()
                .unwrap()
                .starts_with(b"1051 (a ) name!) R 1 42 42 ")
        );
        let bytes = Stat { nice: -2, ..stat }.text().unwrap();
        let fields: alloc::vec::Vec<_> = core::str::from_utf8(&bytes)
            .unwrap()
            .rsplit_once(") ")
            .unwrap()
            .1
            .split_whitespace()
            .collect();
        assert_eq!(&fields[15..18], &["18", "-2", "4"]);
    }
    #[test]
    fn maps_encode_effective_rights_file_offsets_and_snapshot_bound() {
        let mut text = Text::new();
        Map {
            start: 0x1000,
            end: 0x3000,
            read: true,
            write: false,
            execute: false,
            shared: true,
            offset: 0x4000,
            inode: 29,
            name: "system/lib64/libc.so",
        }
        .append(&mut text)
        .unwrap();
        assert_eq!(
            text.finish(),
            b"1000-3000 r--s 00004000 00:01 29 /system/lib64/libc.so\n"
        );
        let mut text = Text::new();
        let huge = alloc::vec![b'x'; MAX_SNAPSHOT];
        text.write_str(core::str::from_utf8(&huge).unwrap())
            .unwrap();
        assert!(text.write_str("x").is_err());
        assert_eq!(text.finish().len(), MAX_SNAPSHOT);
    }
}
