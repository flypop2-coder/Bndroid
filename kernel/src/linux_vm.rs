//! Checked Linux virtual-memory plans, without page-table side effects.
use alloc::vec::Vec;

pub const PAGE: u64 = 4096;
// Keep sparse application mappings outside the native image, stack, MMIO and
// shared kernel arenas, within the existing private level-one table.
pub const ARENA_START: u64 = 0x8_0000_0000;
pub const ARENA_END: u64 = 0x80_0000_0000;
// ART compressed references need an unprivileged window below 4 GiB.
// On a 3 GiB virt guest RAM reaches 4 GiB. Use the portion of the
// first GiB above the device aperture, with a private L2 for each process.
// The MMU checks the actual device descriptors before enabling the range.
const RAM: u64 = crate::memory::RAM_START as u64;
pub const LOW_START: u64 = if crate::memory::LARGE_GUEST {
    // Leave the complete virt device aperture (including the last
    // 0x0a00_0000 virtio slot) below a 2 MiB boundary. The MMU verifies
    // every L2 descriptor before granting this range to any process.
    192 << 20
} else if RAM == 1 << 30 {
    RAM + crate::memory::MANAGED_BYTES as u64
} else {
    1 << 30
};
pub const LOW_END: u64 = if crate::memory::LARGE_GUEST || RAM == 2 << 30 {
    RAM
} else {
    1 << 32
};
const _: () = assert!(LOW_END - LOW_START >= 768 << 20);
const _: () = assert!(LOW_END <= RAM || LOW_START >= RAM + crate::memory::MANAGED_BYTES as u64);
pub const MAX_REGIONS: usize = if cfg!(feature = "apk-demand-paging") {
    8192
} else if cfg!(feature = "framework-runtime") {
    4096
} else if cfg!(feature = "art-runtime") {
    1024
} else {
    128
};
pub const ENOMEM: i64 = 12;
pub const EACCES: i64 = 13;
pub const EEXIST: i64 = 17;
pub const EINVAL: i64 = 22;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protection {
    None,
    Read,
    ReadWrite,
    ReadExecute,
    /// Private anonymous JIT memory. No hardware page ever has both
    /// write and execute permissions. Faults switch one leaf at a time.
    Jit,
}
impl Protection {
    pub fn from_linux(raw: u64) -> Result<Self, i64> {
        match raw {
            0 => Ok(Self::None),
            1 => Ok(Self::Read),
            3 => Ok(Self::ReadWrite),
            #[cfg(feature = "bionic-dynamic-runtime")]
            5 => Ok(Self::ReadExecute),
            // This AArch64 guest does not implement execute-only EPAN.
            #[cfg(feature = "apk-runtime")]
            4 => Ok(Self::ReadExecute),
            #[cfg(feature = "apk-runtime")]
            6 | 7 => Ok(Self::Jit),
            _ => Err(EACCES),
        }
    }
    pub const fn writable(self) -> bool {
        matches!(self, Self::ReadWrite | Self::Jit)
    }
    pub const fn executable(self) -> bool {
        matches!(self, Self::ReadExecute | Self::Jit)
    }
    pub const fn leaf(self, fetch: bool) -> Self {
        match self {
            Self::Jit if fetch => Self::ReadExecute,
            Self::Jit => Self::ReadWrite,
            other => other,
        }
    }
    pub const fn linux_flags(self) -> u64 {
        match self {
            Self::None => 0,
            Self::Read => 1,
            Self::ReadWrite => 3,
            Self::ReadExecute => 5,
            Self::Jit => 7,
        }
    }
    fn permitted(self, shared: bool, backing: Option<FileBacking>) -> bool {
        if self == Self::Jit {
            return !shared && backing.is_none();
        }
        backing.is_none_or(|file| {
            (!self.executable() || file.may_execute)
                && (!shared || !self.writable() || file.may_write)
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileBacking {
    pub available: u64,
    pub offset: u64,
    pub inode: u64,
    pub path: &'static str,
    /// Anonymous mutable file; inode identifies its retained open description.
    pub memory: bool,
    /// Permission at mmap time, retained across later FUTURE_WRITE sealing.
    pub may_write: bool,
    /// Device receive buffers cannot be made executable by mprotect.
    pub may_execute: bool,
}
/// Immutable bytes held by an Android rootfs mapping. Compare identity,
/// never scan an entire font collection while merging split VMAs.
#[derive(Clone, Copy, Eq)]
pub struct DeferredFile(&'static [u8]);

impl core::fmt::Debug for DeferredFile {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DeferredFile")
            .field("len", &self.0.len())
            .finish()
    }
}

impl PartialEq for DeferredFile {
    fn eq(&self, other: &Self) -> bool {
        core::ptr::eq(self.0, other.0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Region {
    pub start: u64,
    pub end: u64,
    pub protection: Protection,
    pub file_backed: bool,
    pub file: Option<FileBacking>,
    pub file_origin: u64,
    pub deferred: Option<DeferredFile>,
    pub shared: bool,
    pub file_page_end: u64,
    pub wipe_on_fork: bool,
    pub dont_fork: bool,
}

#[derive(Debug, Default)]
pub struct Layout {
    pub regions: Vec<Region>,
    // Per-process offset for unconstrained high mappings. Survives changes
    // to VMA metadata, including unmapping the last region.
    offset: u64,
}

pub struct Change {
    pub start: u64,
    pub end: u64,
    pub protection: Option<Protection>,
    pub replace: bool,
    pub layout: Layout,
}

impl Change {
    /// Only defer large, initially read-only mappings of immutable bytes.
    /// The verifier's MAP_POPULATE windows must still be populated eagerly.
    pub fn defer_file(&mut self, bytes: &'static [u8], flags: u64) -> bool {
        if !self.replace
            || self.protection != Some(Protection::Read)
            || self.end - self.start < 1024 * 1024
            || flags & 0x8000 != 0
        {
            return false;
        }
        let Some(region) =
            self.layout.regions.iter_mut().find(|r| {
                r.start == self.start && r.end == self.end && r.file_origin == self.start
            })
        else {
            return false;
        };
        let Some(file) = region.file else {
            return false;
        };
        if file.memory
            || file.may_write
            || file.available == 0
            || file.offset.checked_add(file.available) != Some(bytes.len() as u64)
        {
            return false;
        }
        region.deferred = Some(DeferredFile(bytes));
        true
    }
}

impl Region {
    /// A clean private view borrows the mutable file page read-only. This
    /// survives mprotect changes until the first write to that specific page.
    pub fn private_memory(&self) -> bool {
        !self.shared && self.file.is_some_and(|f| f.memory)
    }

    /// A partial final page is zero-filled by the frame allocator. A whole
    /// page beyond EOF must remain absent, even after a protection change.
    pub fn file_fault_bytes(&self, address: u64) -> Option<&'static [u8]> {
        if !address.is_multiple_of(PAGE)
            || address < self.start
            || address >= self.end
            || address >= self.file_page_end
        {
            return None;
        }
        let data = self.deferred?.0;
        let offset = self
            .file?
            .offset
            .checked_add(address.checked_sub(self.file_origin)?)?;
        let start = usize::try_from(offset).ok()?;
        if start >= data.len() {
            return None;
        }
        Some(&data[start..data.len().min(start + PAGE as usize)])
    }
}

pub fn rounded_length(length: u64) -> Result<u64, i64> {
    if length == 0 {
        return Err(EINVAL);
    }
    length
        .checked_add(PAGE - 1)
        .map(|value| value & !(PAGE - 1))
        .ok_or(ENOMEM)
}

impl Layout {
    /// Use up to 16 GiB of the high arena for mmap base randomization. The
    /// low ART heap has its own placement policy. Fixed mappings stay exact.
    pub fn randomized(seed: u32) -> Self {
        Self {
            offset: (u64::from(seed) & ((1 << 22) - 1)) * PAGE,
            ..Self::default()
        }
    }

    /// Regions produced by all layout edits are sorted and disjoint. A page
    /// lookup must not scan the entire layout for every page in a large map.
    pub fn region_at(&self, address: u64) -> Option<&Region> {
        let next = self.regions.partition_point(|r| r.end <= address);
        self.regions.get(next).filter(|r| r.start <= address)
    }

    /// Preflight the complete discard before any resident page is released.
    /// A private memory file can fault back to the retained file page.
    /// Eager archive mappings cannot reconstruct discarded bytes here.
    pub fn discardable_range(&self, address: u64, length: u64) -> Result<u64, i64> {
        self.reclaim_range(address, length, false)
    }

    /// MADV_FREE on a guest without swap can reclaim pages immediately.
    /// It must never discard private file COW data or shared memory.
    pub fn free_anonymous_range(&self, address: u64, length: u64) -> Result<u64, i64> {
        self.reclaim_range(address, length, true)
    }

    fn reclaim_range(&self, address: u64, length: u64, anonymous: bool) -> Result<u64, i64> {
        let end = checked_range(address, rounded_length(length)?)?;
        let mut cursor = address;
        let first = self.regions.partition_point(|r| r.end <= address);
        for region in &self.regions[first..] {
            if region.start > cursor {
                return Err(ENOMEM);
            }
            if anonymous && (region.shared || region.file_backed || region.file.is_some()) {
                return Err(EINVAL);
            }
            if region.shared
                || (region.file_backed && !region.private_memory() && region.deferred.is_none())
            {
                return Err(38);
            }
            cursor = region.end;
            if cursor >= end {
                return Ok(end);
            }
        }
        Err(ENOMEM)
    }
    pub fn map(
        &self,
        hint: u64,
        length: u64,
        prot: u64,
        flags: u64,
        offset: u64,
    ) -> Result<Change, i64> {
        self.map_with_backing(hint, length, prot, flags, offset, None)
    }

    pub fn map_with_backing(
        &self,
        hint: u64,
        length: u64,
        prot: u64,
        flags: u64,
        offset: u64,
        file_bytes: Option<FileBacking>,
    ) -> Result<Change, i64> {
        const PRIVATE_ANONYMOUS: u64 = 0x22;
        const FIXED: u64 = 0x10;
        const NOREPLACE: u64 = 0x100000;
        const HINTS: u64 = 0x4000 | 0x20000; // NORESERVE, STACK
        const POPULATE: u64 = 0x8000;
        // MAP_POPULATE installs all available file pages. A private
        // mutable view starts with read-only aliases even for PROT_WRITE.
        let hints = if file_bytes.is_some() {
            HINTS | POPULATE
        } else {
            HINTS
        };
        let shared = cfg!(feature = "art-runtime") && flags & 3 == 1;
        let kind = if shared { 0x21 } else { PRIVATE_ANONYMOUS };
        if flags & kind != kind
            || flags & !(kind | FIXED | NOREPLACE | hints) != 0
            || !offset.is_multiple_of(PAGE)
        {
            return Err(EINVAL);
        }
        let protection = Protection::from_linux(prot)?;
        if !protection.permitted(shared, file_bytes) {
            return Err(EACCES);
        }
        let size = rounded_length(length)?;
        let fixed = flags & (FIXED | NOREPLACE) != 0;
        let start = if fixed {
            if !hint.is_multiple_of(PAGE) {
                return Err(EINVAL);
            }
            checked_range(hint, size)?;
            if flags & NOREPLACE != 0 && !self.free(hint, size) {
                return Err(EEXIST);
            }
            hint
        } else {
            let hint = hint & !(PAGE - 1);
            // ART probes the low 4 GiB, including addresses occupied by
            // RAM. Keep the smaller aperture compact so the contiguous
            // region space still fits after smaller advisory allocations.
            let low = cfg!(feature = "art-runtime") && hint != 0 && hint < 1 << 32;
            if !(crate::memory::LARGE_GUEST && low) && self.free(hint, size) {
                hint
            } else if low {
                self.first_fit_in(size, LOW_START, LOW_END)
                    .or_else(|_| self.first_fit(size))?
            } else {
                self.first_fit(size)?
            }
        };
        self.change(start, size, Some(protection), true, file_bytes, shared)
    }

    pub fn protect(&self, address: u64, length: u64, prot: u64) -> Result<Change, i64> {
        let protection = Protection::from_linux(prot)?;
        let size = rounded_length(length)?;
        let end = checked_range(address, size)?;
        if self
            .regions
            .iter()
            .any(|r| r.start < end && address < r.end && !protection.permitted(r.shared, r.file))
        {
            return Err(EACCES);
        }
        let mut cursor = address;
        let first = self.regions.partition_point(|region| region.end <= address);
        for region in &self.regions[first..] {
            if region.start > cursor {
                break;
            }
            if region.end > cursor {
                cursor = region.end;
            }
            if cursor >= end {
                break;
            }
        }
        if cursor < end {
            return Err(ENOMEM);
        }
        self.change(address, size, Some(protection), false, None, false)
    }

    pub fn unmap(&self, address: u64, length: u64) -> Result<Change, i64> {
        self.change(address, rounded_length(length)?, None, true, None, false)
    }

    pub fn advise_fork(&self, address: u64, length: u64, wipe: bool) -> Result<Self, i64> {
        self.advise_inheritance(address, length, Some(wipe), None)
    }
    pub fn advise_dontfork(&self, address: u64, length: u64, dont: bool) -> Result<Self, i64> {
        self.advise_inheritance(address, length, None, Some(dont))
    }
    fn advise_inheritance(
        &self,
        address: u64,
        length: u64,
        wipe: Option<bool>,
        dont: Option<bool>,
    ) -> Result<Self, i64> {
        let size = rounded_length(length)?;
        let end = checked_range(address, size)?;
        let mut regions = Vec::new();
        // A contiguous interval can split only its two boundary regions.
        // Small native services must not each retain the full Framework VMA
        // quota in the shared kernel heap alongside an ART process.
        regions
            .try_reserve_exact(self.regions.len() + 3)
            .map_err(|_| ENOMEM)?;
        let mut cursor = address;
        for &r in &self.regions {
            if r.end <= address || end <= r.start {
                regions.push(r);
                continue;
            }
            if r.start > cursor {
                return Err(ENOMEM);
            }
            if wipe == Some(true) && (r.file_backed || r.shared) {
                return Err(EINVAL);
            }
            if r.start < address {
                regions.push(Region { end: address, ..r });
            }
            regions.push(Region {
                start: r.start.max(address),
                end: r.end.min(end),
                wipe_on_fork: wipe.unwrap_or(r.wipe_on_fork),
                dont_fork: dont.unwrap_or(r.dont_fork),
                ..r
            });
            if end < r.end {
                regions.push(Region { start: end, ..r });
            }
            cursor = r.end;
        }
        if cursor < end {
            return Err(ENOMEM);
        }
        if regions.len() > MAX_REGIONS {
            return Err(ENOMEM);
        }
        Ok(Self {
            regions,
            offset: self.offset,
        })
    }

    fn free(&self, address: u64, size: u64) -> bool {
        checked_range(address, size).is_ok_and(|end| {
            self.regions
                .iter()
                .all(|r| r.end <= address || end <= r.start)
        })
    }

    fn first_fit(&self, size: u64) -> Result<u64, i64> {
        self.first_fit_in(size, ARENA_START + self.offset, ARENA_END)
            .or_else(|_| self.first_fit_in(size, ARENA_START, ARENA_END))
    }

    fn first_fit_in(&self, size: u64, start: u64, limit: u64) -> Result<u64, i64> {
        let mut cursor = start;
        for r in &self.regions {
            if r.end <= cursor {
                continue;
            }
            if r.start >= limit {
                break;
            }
            if cursor
                .checked_add(size)
                .is_some_and(|end| end <= r.start && end <= limit)
            {
                return Ok(cursor);
            }
            cursor = r.end;
        }
        if cursor.checked_add(size).is_some_and(|end| end <= limit) {
            Ok(cursor)
        } else {
            Err(ENOMEM)
        }
    }

    pub fn msync(&self, address: u64, length: u64, flags: u64) -> Result<u64, i64> {
        if !address.is_multiple_of(PAGE) || flags & !7 != 0 || flags & 5 == 5 {
            return Err(EINVAL);
        }
        if length == 0 {
            return Ok(0);
        }
        let end = address.checked_add(rounded_length(length)?).ok_or(ENOMEM)?;
        let mut cursor = address;
        let first = self.regions.partition_point(|region| region.end <= address);
        for region in &self.regions[first..] {
            if region.start > cursor {
                break;
            }
            if region.end > cursor {
                cursor = region.end;
            }
            if cursor >= end {
                return Ok(0);
            }
        }
        Err(ENOMEM)
    }

    fn change(
        &self,
        start: u64,
        size: u64,
        protection: Option<Protection>,
        replace: bool,
        file_bytes: Option<FileBacking>,
        shared: bool,
    ) -> Result<Change, i64> {
        let end = checked_range(start, size)?;
        let mut regions = Vec::new();
        // At most two boundary fragments and one replacement are added.
        // Reserve before planning; the hard region limit still applies below.
        regions
            .try_reserve_exact(self.regions.len() + 3)
            .map_err(|_| ENOMEM)?;
        for &r in &self.regions {
            if r.end <= start || end <= r.start {
                regions.push(r);
                continue;
            }
            if r.start < start {
                regions.push(Region { end: start, ..r });
            }
            if end < r.end {
                regions.push(Region { start: end, ..r });
            }
            if !replace {
                regions.push(Region {
                    start: r.start.max(start),
                    end: r.end.min(end),
                    protection: protection.unwrap(),
                    ..r
                });
            }
        }
        if replace && let Some(protection) = protection {
            regions.push(Region {
                start,
                end,
                protection,
                file_backed: file_bytes.is_some(),
                file: file_bytes,
                file_origin: if file_bytes.is_some() { start } else { 0 },
                deferred: None,
                shared,
                file_page_end: match file_bytes.map(|file| file.available) {
                    Some(0) => start,
                    Some(bytes) => start.checked_add(rounded_length(bytes)?).ok_or(ENOMEM)?,
                    None => 0,
                },
                wipe_on_fork: false,
                dont_fork: false,
            });
        }
        regions.sort_unstable_by_key(|r| r.start);
        let mut index = 1;
        while index < regions.len() {
            if regions[index - 1].end == regions[index].start
                && regions[index - 1].protection == regions[index].protection
                && regions[index - 1].file_backed == regions[index].file_backed
                && regions[index - 1].file == regions[index].file
                && regions[index - 1].file_origin == regions[index].file_origin
                && regions[index - 1].deferred == regions[index].deferred
                && regions[index - 1].shared == regions[index].shared
                && regions[index - 1].file_page_end == regions[index].file_page_end
                && regions[index - 1].wipe_on_fork == regions[index].wipe_on_fork
                && regions[index - 1].dont_fork == regions[index].dont_fork
            {
                regions[index - 1].end = regions[index].end;
                regions.remove(index);
            } else {
                index += 1;
            }
        }
        if regions.len() > MAX_REGIONS {
            return Err(ENOMEM);
        }
        Ok(Change {
            start,
            end,
            protection,
            replace,
            layout: Layout {
                regions,
                offset: self.offset,
            },
        })
    }
}

pub fn checked_range(start: u64, size: u64) -> Result<u64, i64> {
    if !start.is_multiple_of(PAGE) || !size.is_multiple_of(PAGE) {
        return Err(EINVAL);
    }
    let end = start.checked_add(size).ok_or(ENOMEM)?;
    if start >= end
        || !((start >= ARENA_START && end <= ARENA_END)
            || (cfg!(feature = "art-runtime") && start >= LOW_START && end <= LOW_END))
    {
        return Err(ENOMEM);
    }
    Ok(end)
}

/// An interrupt can arrive between two ordinary instructions adjusting
/// SP. AAPCS64 alignment applies at a public interface and when accessing
/// memory through SP. The MMU keeps SCTLR_EL1.SA0 set for the latter.
/// This value never becomes the kernel exception stack.
pub fn user_stack_pointer(sp: u64) -> bool {
    sp != 0 && sp < ARENA_END
}

pub fn is_arena_address(address: u64) -> bool {
    (ARENA_START..ARENA_END).contains(&address)
        || (cfg!(feature = "art-runtime") && (LOW_START..LOW_END).contains(&address))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_sp_may_be_transiently_unaligned_but_must_remain_in_userspace() {
        for i in 0..16 {
            assert!(user_stack_pointer(ARENA_START + PAGE - i));
        }
        for invalid in [0, ARENA_END, u64::MAX] {
            assert!(!user_stack_pointer(invalid));
        }
    }
    #[test]
    fn randomized_first_fit_preserves_fixed_hints_holes_and_large_allocations() {
        let base = ARENA_START + 77 * PAGE;
        let map = Layout::randomized(77).map(0, 2 * PAGE, 3, 0x22, 0).unwrap();
        assert_eq!(map.start, base);
        let layout = map.layout.protect(base, PAGE, 1).unwrap().layout;
        assert_eq!(
            layout.map(0, PAGE, 3, 0x22, 0).unwrap().start,
            base + 2 * PAGE
        );
        for flags in [0x22, 0x32, 0x100022] {
            assert_eq!(
                layout.map(ARENA_START, PAGE, 3, flags, 0).unwrap().start,
                ARENA_START
            );
        }
        let layout = layout.unmap(base, PAGE * 2).unwrap().layout;
        assert_eq!(layout.map(0, PAGE, 3, 0x22, 0).unwrap().start, base);
        assert_eq!(
            layout
                .map(0, ARENA_END - ARENA_START, 3, 0x22, 0)
                .unwrap()
                .start,
            ARENA_START
        );
        let other = Layout::randomized(u32::MAX)
            .map(0, PAGE, 3, 0x22, 0)
            .unwrap();
        assert_ne!(other.start, base);
        assert!(other.start < ARENA_START + (1 << 34));
    }

    #[test]
    fn region_lookup_tracks_splits_holes_and_coalescing() {
        let mapping = Layout::default().map(0, PAGE * 5, 3, 0x22, 0).unwrap();
        let base = mapping.start;
        let split = mapping
            .layout
            .protect(base + PAGE, PAGE * 2, 1)
            .unwrap()
            .layout;
        let hole = split.unmap(base + 2 * PAGE, PAGE).unwrap().layout;
        let joined = hole.map(base + 2 * PAGE, PAGE, 1, 0x32, 0).unwrap().layout;
        assert_eq!(hole.region_at(base + 2 * PAGE), None);
        assert_eq!(joined.region_at(base + PAGE).unwrap().end, base + 3 * PAGE);
        for layout in [&mapping.layout, &split, &hole, &joined] {
            for offset in 0..=5 {
                let end = base + offset * PAGE;
                for address in [end - 1, end, end + 1] {
                    let expected = layout
                        .regions
                        .iter()
                        .find(|r| r.start <= address && address < r.end);
                    assert_eq!(layout.region_at(address), expected);
                }
            }
            assert_eq!(layout.region_at(u64::MAX), None);
        }
    }

    #[test]
    fn small_services_do_not_reserve_the_framework_region_quota() {
        let layout = Layout::default()
            .map(0, PAGE * 3, 3, 0x22, 0)
            .unwrap()
            .layout;
        let inherited = layout
            .advise_dontfork(ARENA_START + PAGE, PAGE, true)
            .unwrap();
        let protected = layout.protect(ARENA_START + PAGE, PAGE, 1).unwrap().layout;
        for state in [&layout, &inherited, &protected] {
            assert!(state.regions.capacity() <= 8);
        }
        assert_eq!(inherited.regions.len(), 3);
        assert!(inherited.regions[1].dont_fork);
        assert_eq!(protected.regions[1].protection, Protection::Read);
        assert_eq!(layout.regions.len(), 1);
        assert_eq!(layout.regions[0].protection, Protection::ReadWrite);
    }
    #[test]
    #[cfg(feature = "art-runtime")]
    fn prefault_immutable_file_windows_preserve_offsets_eof_and_access() {
        let layout = Layout::default();
        let backing = FileBacking {
            offset: PAGE,
            may_execute: false,
            ..file(PAGE + 1)
        };
        let window =
            |prot, offset, file| layout.map_with_backing(0, PAGE * 3, prot, 0x8021, offset, file);
        let mapped = window(1, PAGE, Some(backing)).unwrap();
        let r = mapped.layout.regions[0];
        assert!(r.shared);
        assert_eq!(r.file, Some(backing));
        assert_eq!(r.file_page_end, mapped.start + PAGE * 2);
        for prot in [3, 5] {
            assert_eq!(window(prot, PAGE, Some(backing)).err(), Some(EACCES));
            assert_eq!(
                mapped.layout.protect(mapped.start, PAGE, prot).err(),
                Some(EACCES)
            );
        }
        assert_eq!(window(1, 1, Some(backing)).err(), Some(EINVAL));
        assert_eq!(window(1, 0, None).err(), Some(EINVAL));
        let memory = FileBacking {
            memory: true,
            ..backing
        };
        assert!(window(1, PAGE, Some(memory)).is_ok());
        assert_eq!(window(3, PAGE, Some(memory)).err(), Some(EACCES));
    }

    #[test]
    #[cfg(feature = "art-runtime")]
    fn shared_counter_prefault_preserves_page_bounds_and_protection() {
        let layout = Layout::default();
        let backing = FileBacking {
            may_write: true,
            may_execute: false,
            memory: true,
            ..file(4)
        };
        let map = |len, prot, flags| layout.map_with_backing(0, len, prot, flags, 0, Some(backing));
        let change = map(4, 3, 0x8021).unwrap();
        let region = change.layout.regions[0];
        assert!(region.shared);
        assert_eq!(region.end - region.start, PAGE);
        assert_eq!(region.file_page_end, region.end);
        assert_eq!(region.file, Some(backing));
        let longer = map(PAGE * 2, 3, 0x8021).unwrap();
        assert_eq!(longer.layout.regions[0].file_page_end, longer.start + PAGE);
        assert_eq!(map(4, 5, 0x8021).err(), Some(EACCES));
        let private = map(4, 3, 0x8022).unwrap();
        assert!(private.layout.regions[0].private_memory());
        assert!(!region.private_memory());
        assert_eq!(map(4, 3, 0x18021).err(), Some(EINVAL));
    }

    #[test]
    #[cfg(feature = "art-runtime")]
    fn device_receive_buffers_reject_write_and_execute_after_splitting() {
        let backing = FileBacking {
            memory: true,
            may_write: false,
            may_execute: false,
            ..file(PAGE * 3)
        };
        let mapped = Layout::default()
            .map_with_backing(0, PAGE * 3, 1, 0x21, 0, Some(backing))
            .unwrap();
        let start = mapped.start;
        let split = mapped.layout.protect(start + PAGE, PAGE, 0).unwrap().layout;
        assert_eq!(split.protect(start, PAGE * 3, 3).err().unwrap(), EACCES);
        assert_eq!(split.protect(start + PAGE, PAGE, 5).err().unwrap(), EACCES);
        assert!(split.protect(start + PAGE, PAGE, 1).is_ok());
    }
    #[test]
    #[cfg(feature = "apk-runtime")]
    fn mutable_app_data_can_be_shared_but_cannot_be_made_executable() {
        let data = FileBacking {
            memory: true,
            may_write: true,
            may_execute: false,
            ..file(PAGE * 3)
        };
        let initial = Layout::default();
        assert_eq!(
            initial
                .map_with_backing(0, PAGE, 5, 0x21, 0, Some(data))
                .err(),
            Some(EACCES)
        );
        let mapped = initial
            .map_with_backing(0, PAGE * 3, 3, 0x21, 0, Some(data))
            .unwrap();
        let start = mapped.start;
        let split = mapped.layout.protect(start + PAGE, PAGE, 1).unwrap().layout;
        assert_eq!(split.protect(start + PAGE, PAGE, 5).err(), Some(EACCES));
        assert_eq!(split.protect(start, PAGE * 3, 5).err(), Some(EACCES));
        assert!(split.protect(start, PAGE * 3, 3).is_ok());
    }
    #[test]
    #[cfg(feature = "art-runtime")]
    fn private_immutable_permissions_and_discard_survive_file_splits() {
        let backing = FileBacking {
            memory: true,
            offset: PAGE,
            may_write: false,
            may_execute: false,
            ..file(PAGE * 2)
        };
        let initial = Layout::default();
        let mapped = initial
            .map_with_backing(0, PAGE * 3, 3, 0x8022, PAGE, Some(backing))
            .unwrap();
        let start = mapped.start;
        let split = mapped.layout.protect(start + PAGE, PAGE, 1).unwrap().layout;
        assert_eq!(split.regions.len(), 3);
        for region in &split.regions {
            assert!(region.private_memory());
            assert_eq!(region.file_origin, start);
            assert_eq!(region.file_page_end, start + PAGE * 2);
            assert_eq!(region.file, Some(backing));
        }
        assert_eq!(
            split.discardable_range(start, PAGE * 3),
            Ok(start + PAGE * 3)
        );
        assert!(split.protect(start, PAGE * 3, 3).is_ok());
        assert_eq!(split.protect(start, PAGE, 5).err(), Some(EACCES));
        let shared = split
            .map_with_backing(start + PAGE, PAGE, 1, 0x31, PAGE, Some(backing))
            .unwrap();
        assert_eq!(shared.layout.discardable_range(start, PAGE * 3), Err(38));
        assert_eq!(
            shared.layout.free_anonymous_range(start, PAGE * 3),
            Err(EINVAL)
        );
        assert_eq!(
            shared.layout.protect(start, PAGE * 3, 3).err(),
            Some(EACCES)
        );
        assert!(shared.layout.region_at(start).unwrap().private_memory());
        assert!(
            !shared
                .layout
                .region_at(start + PAGE)
                .unwrap()
                .private_memory()
        );
    }

    #[test]
    #[cfg(feature = "art-runtime")]
    fn memfd_mapping_rights_and_inheritance_survive_splits() {
        let backing = FileBacking {
            memory: true,
            may_write: true,
            ..file(PAGE * 3)
        };
        let mapped = Layout::default()
            .map_with_backing(0, PAGE * 3, 3, 0x21, 0, Some(backing))
            .unwrap();
        let start = mapped.start;
        let protected = mapped.layout.protect(start + PAGE, PAGE, 1).unwrap().layout;
        let advised = protected.advise_dontfork(start, PAGE * 2, true).unwrap();
        assert!(
            advised
                .regions
                .iter()
                .take(2)
                .all(|r| r.dont_fork && r.file.unwrap().may_write)
        );
        assert!(!advised.regions.last().unwrap().dont_fork);
        assert!(advised.protect(start, PAGE * 3, 3).is_ok());
        assert_eq!(advised.protect(start, PAGE, 7).err(), Some(EACCES));
        let sealed = Layout::default()
            .map_with_backing(
                0,
                PAGE,
                1,
                0x21,
                0,
                Some(FileBacking {
                    may_write: false,
                    ..backing
                }),
            )
            .unwrap();
        assert_eq!(
            sealed.layout.protect(sealed.start, PAGE, 3).err(),
            Some(EACCES)
        );
        assert_eq!(advised.advise_fork(start, PAGE, true).err(), Some(EINVAL));
    }
    #[test]
    fn discard_preflight_rejects_holes_shared_backing_and_overflow_without_changes() {
        let layout = Layout::default().map(0, PAGE * 3, 3, 0x22, 0).unwrap();
        let start = layout.start;
        let guarded = layout.layout.protect(start + PAGE, PAGE, 0).unwrap().layout;
        assert_eq!(
            guarded.discardable_range(start, PAGE * 3),
            Ok(start + PAGE * 3)
        );
        let hole = guarded.unmap(start + PAGE, PAGE).unwrap().layout;
        assert_eq!(
            guarded.free_anonymous_range(start, PAGE * 3 - 1),
            Ok(start + PAGE * 3)
        );
        assert_eq!(hole.free_anonymous_range(start, PAGE * 3), Err(ENOMEM));
        assert_eq!(hole.discardable_range(start, PAGE * 3), Err(ENOMEM));
        assert_eq!(hole.discardable_range(start + 1, PAGE), Err(EINVAL));
        assert_eq!(hole.discardable_range(start, u64::MAX), Err(ENOMEM));
        #[cfg(feature = "art-runtime")]
        {
            let shared = Layout::default().map(0, PAGE, 3, 0x21, 0).unwrap();
            assert_eq!(shared.layout.discardable_range(shared.start, PAGE), Err(38));
        }
        let file = Layout::default()
            .map_with_backing(0, PAGE, 1, 0x22, 0, Some(file(PAGE)))
            .unwrap();
        assert_eq!(file.layout.discardable_range(file.start, PAGE), Err(38));
        assert_eq!(
            file.layout.free_anonymous_range(file.start, PAGE),
            Err(EINVAL)
        );
    }
    #[test]
    fn region_limit_failure_preserves_existing_mappings_and_recovers_after_unmap() {
        let mut layout = Layout::default();
        for n in 0..MAX_REGIONS {
            layout = layout
                .map(ARENA_START + n as u64 * PAGE * 2, PAGE, 3, 0x100022, 0)
                .unwrap()
                .layout;
        }
        let extra = ARENA_START + MAX_REGIONS as u64 * PAGE * 2;
        let before = layout.regions.clone();
        assert_eq!(layout.map(extra, PAGE, 3, 0x100022, 0).err(), Some(ENOMEM));
        assert_eq!(layout.regions, before);
        layout = layout.unmap(ARENA_START, PAGE).unwrap().layout;
        let restored = layout.map(extra, PAGE, 3, 0x100022, 0).unwrap().layout;
        assert_eq!(restored.regions.len(), MAX_REGIONS);
        assert_eq!(restored.regions.last().unwrap().start, extra);
    }
    #[test]
    fn split_file_mappings_keep_their_original_offset_identity() {
        let backing = FileBacking {
            available: PAGE * 9,
            offset: PAGE * 3,
            inode: 5,
            path: "system/data",
            memory: false,
            may_write: false,
            may_execute: true,
        };
        let mapped = Layout::default()
            .map_with_backing(0, PAGE * 3, 3, 0x22, PAGE * 3, Some(backing))
            .unwrap();
        let split = mapped
            .layout
            .protect(mapped.start + PAGE, PAGE, 1)
            .unwrap()
            .layout;
        let middle = split.regions[1];
        assert_eq!(
            middle.file.unwrap().offset + middle.start - middle.file_origin,
            PAGE * 4
        );
        let trimmed = split.unmap(mapped.start, PAGE).unwrap().layout;
        assert_eq!(trimmed.regions[0].file.unwrap().inode, 5);
        assert_eq!(trimmed.regions[0].file_origin, mapped.start);
        #[cfg(feature = "art-runtime")]
        {
            let shared = Layout::default()
                .map_with_backing(0, PAGE, 1, 0x21, 0, Some(backing))
                .unwrap();
            assert_eq!(
                shared.layout.protect(shared.start, PAGE, 3).err(),
                Some(EACCES)
            );
            assert_eq!(
                shared
                    .layout
                    .protect(shared.start, PAGE, 0)
                    .unwrap()
                    .layout
                    .protect(shared.start, PAGE, 3)
                    .err(),
                Some(EACCES)
            );
        }
    }
    fn file(bytes: u64) -> FileBacking {
        FileBacking {
            available: bytes,
            offset: 0,
            inode: 1,
            path: "system/test",
            memory: false,
            may_write: false,
            may_execute: true,
        }
    }
    #[test]
    #[cfg(feature = "apk-ram-3g")]
    fn large_heap_spaces_stay_below_four_gib_without_crossing_ram() {
        if !crate::memory::LARGE_GUEST {
            return;
        }
        let mut layout = Layout::default();
        for mib in [32, 224, 224, 224, 64, 32] {
            let change = layout.map(0x7000_0000, mib << 20, 0, 0x22, 0).unwrap();
            assert!(change.start >= LOW_START && change.end <= LOW_END);
            layout = change.layout;
        }
        assert!(layout.map(LOW_START - PAGE, PAGE, 0, 0x32, 0).is_err());
        assert!(layout.map(LOW_END, PAGE, 0, 0x32, 0).is_err());
    }

    #[test]
    #[cfg(feature = "art-runtime")]
    fn low_arena_never_selects_kernel_tables_or_changes_high_first_fit() {
        let low = Layout::default()
            .map(0x10000000, PAGE * 3, 3, 0x22, 0)
            .unwrap();
        assert_eq!(low.start, LOW_START);
        let high = low.layout.map(0, PAGE, 3, 0x22, 0).unwrap();
        assert_eq!(high.start, ARENA_START);
        assert_eq!(
            high.layout.map(0x10000000, PAGE, 3, 0x22, 0).unwrap().start,
            LOW_START + PAGE * 3
        );
        for address in [
            0,
            0x09000000,
            crate::memory::KERNEL_START as u64,
            LOW_START - PAGE,
            LOW_END,
            0x200000000,
        ] {
            assert_eq!(
                high.layout.map(address, PAGE, 3, 0x32, 0).err(),
                Some(ENOMEM)
            );
        }
        assert_eq!(
            high.layout.map(LOW_END - PAGE, PAGE * 2, 3, 0x32, 0).err(),
            Some(ENOMEM)
        );
        let protected = high
            .layout
            .protect(LOW_START + PAGE, PAGE, 1)
            .unwrap()
            .layout;
        assert!(
            protected
                .regions
                .iter()
                .any(|r| r.start == LOW_START + PAGE && r.protection == Protection::Read)
        );
    }
    #[test]
    #[cfg(feature = "art-runtime")]
    fn shared_policy_survives_splits_and_msync_detects_holes() {
        let layout = Layout::default()
            .map(LOW_START, PAGE * 3, 3, 0x21, 0)
            .unwrap()
            .layout;
        assert!(layout.regions[0].shared);
        assert_eq!(
            layout.advise_fork(LOW_START, PAGE, true).err(),
            Some(EINVAL)
        );
        assert_eq!(layout.msync(LOW_START, PAGE * 3, 4), Ok(0));
        assert_eq!(layout.msync(LOW_START, PAGE, 5), Err(EINVAL));
        assert_eq!(layout.msync(LOW_START + 1, PAGE, 0), Err(EINVAL));
        assert_eq!(
            layout.msync(crate::memory::KERNEL_START as u64, PAGE, 0),
            Err(ENOMEM)
        );
        let split = layout.protect(LOW_START + PAGE, PAGE, 0).unwrap().layout;
        assert!(split.regions.iter().all(|r| r.shared));
        assert_eq!(split.msync(LOW_START, PAGE * 3, 0), Ok(0));
        let hole = split.unmap(LOW_START + PAGE, PAGE).unwrap().layout;
        assert_eq!(hole.msync(LOW_START, PAGE * 3, 0), Err(ENOMEM));
        let replaced = layout
            .map(LOW_START + PAGE, PAGE, 3, 0x32, 0)
            .unwrap()
            .layout;
        assert_eq!(replaced.regions.len(), 3);
        assert!(!replaced.regions[1].shared);
        assert_eq!(
            layout
                .map_with_backing(0, PAGE, 3, 0x21, 0, Some(file(PAGE)))
                .err(),
            Some(EACCES)
        );
    }
    #[test]
    fn fork_advice_preserves_backing_and_survives_protection_changes() {
        let layout = Layout::default()
            .map(0, PAGE * 3, 3, 0x22, 0)
            .unwrap()
            .layout;
        let advised = layout.advise_fork(ARENA_START + PAGE, PAGE, true).unwrap();
        assert_eq!(advised.regions.len(), 3);
        assert!(advised.regions[1].wipe_on_fork);
        let protected = advised.protect(ARENA_START, PAGE * 3, 1).unwrap().layout;
        assert_eq!(protected.regions.len(), 3);
        assert!(protected.regions[1].wipe_on_fork);
        assert!(!protected.regions[0].wipe_on_fork);
        let file = protected
            .map_with_backing(ARENA_START + PAGE, PAGE, 1, 0x32, 0, Some(file(PAGE)))
            .unwrap()
            .layout;
        assert!(file.regions[1].file_backed);
        assert!(!file.regions[1].wipe_on_fork);
        assert_eq!(
            file.advise_fork(ARENA_START + PAGE, PAGE, true).err(),
            Some(EINVAL)
        );
        assert_eq!(
            layout.advise_fork(ARENA_START, PAGE * 4, true).err(),
            Some(ENOMEM)
        );
    }
    #[test]
    fn sparse_file_preserves_offsets_across_split_and_replacement() {
        static BYTES: [u8; 8201] = {
            let mut bytes = [0; 8201];
            bytes[4096] = 42;
            bytes[8192] = 77;
            bytes
        };
        let backing = FileBacking {
            offset: PAGE,
            ..file(BYTES.len() as u64 - PAGE)
        };
        let mut plan = Layout::default()
            .map_with_backing(0, 1024 * 1024, 1, 0x22, PAGE, Some(backing))
            .unwrap();
        assert!(plan.defer_file(&BYTES, 2));
        let a = plan.start;
        let b = a + PAGE;
        let split = plan.layout.protect(b, PAGE, 3).unwrap().layout;
        assert_eq!(
            split.region_at(a).unwrap().file_fault_bytes(a).unwrap()[0],
            42
        );
        let last = split.region_at(b).unwrap();
        assert_eq!(last.protection, Protection::ReadWrite);
        assert_eq!(last.file_fault_bytes(b), Some(&BYTES[8192..]));
        assert_eq!(last.file_fault_bytes(a), None);
        assert_eq!(last.file_fault_bytes(b + 1), None);
        assert_eq!(
            split
                .region_at(b + PAGE)
                .unwrap()
                .file_fault_bytes(b + PAGE),
            None
        );
        let merged = split.protect(b, PAGE, 1).unwrap().layout;
        assert_eq!(merged.regions.len(), 1);
        let replaced = merged.map(a, PAGE, 3, 0x32, 0).unwrap().layout;
        assert_eq!(replaced.region_at(a).unwrap().file_fault_bytes(a), None);
        assert_eq!(
            replaced.region_at(b).unwrap().file_fault_bytes(b).unwrap()[0],
            77
        );
        let unmapped = replaced.unmap(b, PAGE).unwrap().layout;
        assert!(unmapped.region_at(b).is_none());
    }

    #[test]
    fn eager_files_and_non_file_regions_cannot_defer() {
        static BYTES: [u8; 4096] = [0; 4096];
        for (length, prot, flags, source) in [
            (PAGE, 1, 0x22, Some(file(PAGE))),
            (1 << 20, 1, 0x8022, Some(file(PAGE))),
            (1 << 20, 3, 0x22, Some(file(PAGE))),
            (1 << 20, 1, 0x22, None),
            (1 << 20, 1, 0x22, Some(file(PAGE - 1))),
            (
                1 << 20,
                1,
                0x22,
                Some(FileBacking {
                    memory: true,
                    ..file(PAGE)
                }),
            ),
        ] {
            let mut plan = Layout::default()
                .map_with_backing(0, length, prot, flags, 0, source)
                .unwrap();
            assert!(!plan.defer_file(&BYTES, flags));
            assert!(plan.layout.regions[0].deferred.is_none());
        }
    }

    #[test]
    fn sparse_reservation_and_protection_split_merge() {
        let layout = Layout::default()
            .map(0, 1 << 38, 0, 0x4022, 0)
            .unwrap()
            .layout;
        assert_eq!(
            layout.regions[0],
            Region {
                start: ARENA_START,
                end: ARENA_START + (1 << 38),
                protection: Protection::None,
                file_backed: false,
                file: None,
                file_origin: 0,
                deferred: None,
                shared: false,
                file_page_end: 0,
                wipe_on_fork: false,
                dont_fork: false,
            }
        );
        let split = layout.protect(ARENA_START + PAGE, 7, 3).unwrap().layout;
        assert_eq!(split.regions.len(), 3);
        assert_eq!(split.regions[1].protection, Protection::ReadWrite);
        let merged = split.protect(ARENA_START + PAGE, PAGE, 0).unwrap().layout;
        assert_eq!(merged.regions, layout.regions);
    }
    #[test]
    fn fixed_replacement_and_hole_unmap_preserve_neighbors() {
        let layout = Layout::default()
            .map(0, PAGE * 5, 3, 0x22, 0)
            .unwrap()
            .layout;
        assert_eq!(
            layout.map(ARENA_START, PAGE, 1, 0x100022, 0).err(),
            Some(EEXIST)
        );
        let replacement = layout.map(ARENA_START + PAGE, PAGE, 1, 0x32, 0).unwrap();
        assert!(replacement.replace);
        assert_eq!(replacement.layout.regions.len(), 3);
        let hole = replacement
            .layout
            .unmap(ARENA_START + PAGE, PAGE * 2)
            .unwrap()
            .layout;
        assert_eq!(hole.regions.len(), 2);
        assert_eq!(hole.protect(ARENA_START, PAGE * 5, 1).err(), Some(ENOMEM));
        assert!(hole.unmap(ARENA_START + PAGE, PAGE * 2).is_ok());
    }
    #[cfg(feature = "apk-runtime")]
    #[test]
    fn jit_leaves_alternate_only_in_anonymous_private_regions() {
        let layout = Layout::default()
            .map(0, 2 * PAGE, 7, 0x22, 0)
            .unwrap()
            .layout;
        let p = layout.regions[0].protection;
        assert_eq!(p.leaf(false), Protection::ReadWrite);
        assert_eq!(p.leaf(true), Protection::ReadExecute);
        assert_eq!(p.linux_flags(), 7);
        let rx = layout.protect(ARENA_START, PAGE, 5).unwrap().layout;
        assert_eq!(
            rx.regions[0].protection.leaf(false),
            Protection::ReadExecute
        );
        assert_eq!(
            rx.protect(ARENA_START, PAGE, 7).unwrap().layout.regions,
            layout.regions
        );
        let file = FileBacking {
            available: PAGE,
            offset: 0,
            inode: 1,
            path: "code",
            memory: false,
            may_execute: true,
            may_write: true,
        };
        for flags in [0x21, 0x22] {
            assert_eq!(
                layout
                    .map_with_backing(0, PAGE, 7, flags, 0, Some(file))
                    .err(),
                Some(EACCES)
            );
        }
        assert_eq!(layout.map(0, PAGE, 7, 0x21, 0).err(), Some(EACCES));
        let mixed = layout
            .map_with_backing(ARENA_START + PAGE, PAGE, 3, 0x32, 0, Some(file))
            .unwrap()
            .layout;
        assert_eq!(mixed.protect(ARENA_START, 2 * PAGE, 7).err(), Some(EACCES));
        assert_eq!(mixed.regions[1].protection, Protection::ReadWrite);
    }
    #[test]
    fn rejects_overflows_kernel_addresses_and_unsupported_rights() {
        let layout = Layout::default();
        for (address, length, flags) in [
            (crate::memory::RAM_START as u64, PAGE, 0x32),
            (ARENA_END, PAGE, 0x32),
            (ARENA_START, u64::MAX, 0x22),
            (ARENA_START + 1, PAGE, 0x32),
        ] {
            assert!(layout.map(address, length, 3, flags, 0).is_err());
        }
        #[cfg(not(feature = "apk-runtime"))]
        assert_eq!(layout.map(0, PAGE, 7, 0x22, 0).err(), Some(EACCES));
        if !cfg!(feature = "art-runtime") {
            assert_eq!(layout.map(0, PAGE, 3, 0x21, 0).err(), Some(EINVAL));
        }
        assert_eq!(layout.map(0, 0, 3, 0x22, 0).err(), Some(EINVAL));
        assert_eq!(layout.map(0, PAGE, 3, 0x22, 1).err(), Some(EINVAL));
    }
    #[test]
    fn hints_fall_back_and_released_holes_are_reused() {
        let initial = Layout::default()
            .map(ARENA_END + PAGE, PAGE * 2, 3, 0x22, 0)
            .unwrap();
        assert_eq!(initial.start, ARENA_START);
        let next = initial.layout.map(ARENA_START, PAGE, 3, 0x22, 0).unwrap();
        assert_eq!(next.start, ARENA_START + PAGE * 2);
        let hole = next.layout.unmap(ARENA_START + PAGE, PAGE).unwrap().layout;
        assert_eq!(
            hole.map(0, PAGE, 3, 0x22, 0).unwrap().start,
            ARENA_START + PAGE
        );
    }
}
