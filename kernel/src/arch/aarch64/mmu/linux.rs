//! Sparse Linux mappings with private or retained anonymous-file backing.
//! User addresses cannot select kernel tables or the native image/stack window.
use super::*;
mod resident;
use bndroid_kernel::linux_vm::{
    self, Change, EACCES, EINVAL, ENOMEM, Layout as VmLayout, Protection,
};
use resident::Resident;

use bndroid_kernel::linux_pages;
// File-backed aliases require translation metadata but no new physical
// pages. The page allocator enforces the independent ownership budget.
const MAX_PAGES: usize = if memory::LARGE_GUEST {
    672 * 1024
} else if cfg!(feature = "apk-demand-paging") {
    384 * 1024
} else {
    linux_pages::MAX_PAGES
};
const MAX_TABLES: usize = if memory::LARGE_GUEST {
    3072
} else if cfg!(feature = "apk-demand-paging") {
    2048
} else if cfg!(feature = "apk-runtime") {
    768
} else if cfg!(feature = "framework-runtime") {
    512
} else {
    256
};
static LIVE_TABLES: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "art-runtime")]
static DISCARDED_PAGES: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "art-runtime")]
static DEMAND_ZERO_PAGES: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "art-runtime")]
static DEMAND_FILE_PAGES: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "art-runtime")]
static COW_PAGES: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "art-runtime")]
static COW_USERCOPY: AtomicU64 = AtomicU64::new(0);

pub struct LinuxMemorySnapshot {
    pub pages: u64,
    pub tables: u64,
    pub peak_pages: u64,
    pub reclaimed_pages: u64,
    #[cfg(feature = "art-runtime")]
    pub discarded_pages: u64,
    #[cfg(feature = "art-runtime")]
    pub demand_zero_pages: u64,
    #[cfg(feature = "art-runtime")]
    pub demand_file_pages: u64,
    #[cfg(feature = "art-runtime")]
    pub cow_pages: u64,
    #[cfg(feature = "art-runtime")]
    pub cow_usercopy: u64,
}
pub fn linux_memory_snapshot() -> LinuxMemorySnapshot {
    let (pages, peak_pages, reclaimed_pages) = linux_pages::snapshot();
    LinuxMemorySnapshot {
        pages,
        tables: LIVE_TABLES.load(Ordering::Acquire),
        peak_pages,
        reclaimed_pages,
        #[cfg(feature = "art-runtime")]
        discarded_pages: DISCARDED_PAGES.load(Ordering::Acquire),
        #[cfg(feature = "art-runtime")]
        demand_zero_pages: DEMAND_ZERO_PAGES.load(Ordering::Acquire),
        #[cfg(feature = "art-runtime")]
        demand_file_pages: DEMAND_FILE_PAGES.load(Ordering::Acquire),
        #[cfg(feature = "art-runtime")]
        cow_pages: COW_PAGES.load(Ordering::Acquire),
        #[cfg(feature = "art-runtime")]
        cow_usercopy: COW_USERCOPY.load(Ordering::Acquire),
    }
}

// Physical frames are page aligned. Keep ownership in the low bit to
// fit the mapping records and their temporary copies in the bounded heap.
struct Frame(usize);
impl Frame {
    fn private(page: linux_pages::Page) -> Self {
        Self(page.into_address() | 1)
    }
    #[cfg(feature = "art-runtime")]
    fn shared(frame: PhysFrame) -> Self {
        Self(frame.start_address())
    }
    fn start_address(&self) -> usize {
        self.0 & !1
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        if self.0 & 1 != 0 {
            // This token was transferred by private(), never copied, and is
            // released only after the owning mapping has invalidated its PTE.
            drop(unsafe { linux_pages::Page::from_address(self.start_address()) });
        }
    }
}
struct Page {
    address: usize,
    frame: Frame,
    // Resident permission, after selecting one side of any JIT mapping.
    // A clean private file page remains read-only until the first store.
    protection: Protection,
    cow: bool,
}
const _: () = assert!(core::mem::size_of::<Page>() == 24);
struct Table {
    key: usize,
    level: u8,
    frame: OwnedFrame,
}

#[derive(Default)]
pub(super) struct LinuxMappings {
    layout: VmLayout,
    pages: Resident,
    tables: Vec<Table>,
    #[cfg(feature = "art-runtime")]
    memories: Vec<bndroid_kernel::linux_fd::FileRef>,
}

#[derive(Default)]
struct Prepared {
    pages: Vec<Page>,
    tables: Vec<Table>,
}
#[derive(Clone, Copy)]
enum Source<'a> {
    File(&'static [u8]),
    #[cfg(feature = "art-runtime")]
    Memory(&'a bndroid_kernel::linux_memfd::MemoryFile),
    #[cfg(feature = "art-runtime")]
    Move {
        start: usize,
        end: usize,
    },
}
impl Drop for Prepared {
    fn drop(&mut self) {
        for page in self.pages.drain(..) {
            drop(page);
        }
        for table in self.tables.drain(..) {
            release_destroyed_address_space_frame(table.frame, "unpublished Linux table");
        }
    }
}

impl LinuxMappings {
    fn resident(&self, address: usize) -> Option<&Page> {
        self.pages.get(address)
    }

    #[cfg(feature = "art-runtime")]
    fn retain_memories(&mut self) {
        for opened in &self.memories {
            let inode = opened.memory().unwrap().inode();
            if let Some(mapping) =
                bndroid_kernel::linux_binder::with(|r| r.mapping_for_inode(inode))
            {
                let end = mapping.base + mapping.length;
                let mut cursor = mapping.base;
                for region in &self.layout.regions {
                    if region.end <= cursor {
                        continue;
                    }
                    if region.start > cursor
                        || !region.file.is_some_and(|f| {
                            f.memory
                                && f.inode == inode
                                && f.offset + cursor - region.file_origin == cursor - mapping.base
                        })
                    {
                        break;
                    }
                    cursor = region.end;
                    if cursor >= end {
                        break;
                    }
                }
                if cursor < end {
                    bndroid_kernel::linux_binder::with(|r| r.unmap_inode(inode));
                }
            }
        }
        self.memories.retain(|opened| {
            let inode = opened.memory().unwrap().inode();
            self.layout
                .regions
                .iter()
                .any(|r| r.file.is_some_and(|f| f.memory && f.inode == inode))
        });
    }

    #[cfg(feature = "art-runtime")]
    fn update_memory_aliases(
        &mut self,
        asid: u8,
        memory: &bndroid_kernel::linux_memfd::MemoryFile,
        length: u64,
    ) {
        if !self
            .memories
            .iter()
            .any(|f| f.memory().is_some_and(|m| m.inode() == memory.inode()))
        {
            return;
        }
        let eof = length.div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
        // Collect only the affected file spans. A resize should not
        // scan unrelated pages of a large application.
        let truncated = |r: &linux_vm::Region| {
            let file = r.file.filter(|f| f.memory && f.inode == memory.inode())?;
            let from = r
                .file_origin
                .saturating_add(eof.saturating_sub(file.offset))
                .max(r.start);
            (from < r.end).then_some(from as usize..r.end as usize)
        };
        for span in self.layout.regions.iter().filter_map(truncated) {
            for page in self.pages.range(span) {
                unsafe {
                    ptr::write_volatile(self.leaf(page.address).unwrap(), 0);
                }
            }
        }
        unsafe {
            invalidate_asid(asid);
        }
        for span in self.layout.regions.iter().filter_map(truncated) {
            self.pages.discard(span);
        }
        for region in &mut self.layout.regions {
            if let Some(file) = region.file.as_mut()
                && file.memory
                && file.inode == memory.inode()
            {
                file.available = length.saturating_sub(file.offset);
                region.file_page_end = region.file_origin
                    + file.available.div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
            }
        }
    }

    // Only an L3 leaf changed. Preserve translations for unrelated ART,
    // DEX and heap pages belonging to this same process.
    #[cfg(feature = "art-runtime")]
    unsafe fn invalidate_leaf(asid: u8, address: usize) {
        let operand =
            (u64::from(asid) << TTBR_ASID_SHIFT) | ((address as u64 >> 12) & ((1 << 44) - 1));
        unsafe {
            asm!(
                "dsb ishst",
                "tlbi vale1is, {operand}",
                "dsb ish",
                "isb",
                operand = in(reg) operand,
                options(nostack, preserves_flags)
            );
        }
        ADDRESS_SPACE_TLB_INVALIDATION_COUNT.fetch_add(1, Ordering::Relaxed);
    }

    /// Only an anonymous private page can change JIT mode. Keep its VMA
    /// intact and switch the leaf with break-before-make so no CPU can
    /// retain a writable translation while executing generated code.
    #[cfg(feature = "apk-runtime")]
    #[inline(never)]
    fn switch_jit(&mut self, asid: u8, address: usize, fetch: bool) -> bool {
        let Some(region) = self.layout.region_at(address as u64) else {
            return false;
        };
        if region.protection != Protection::Jit || region.file_backed || region.shared {
            return false;
        }
        let Some(page) = self.pages.get(address) else {
            return false;
        };
        if page.cow || page.protection != Protection::Jit.leaf(!fetch) {
            return false;
        }
        let Some(leaf) = self.leaf(address) else {
            return false;
        };
        let Ok(_guard) = PageTableGuard::acquire() else {
            return false;
        };
        assert_eq!(unsafe { ptr::read_volatile(leaf) }, page_descriptor(page));
        unsafe {
            ptr::write_volatile(leaf, 0);
            Self::invalidate_leaf(asid, address);
        }
        if fetch {
            crate::userboot::synchronize_instruction_cache(page.frame.start_address(), PAGE_SIZE);
        }
        let page = self.pages.get_mut(address).expect("resident JIT page");
        page.protection = Protection::Jit.leaf(fetch);
        unsafe {
            ptr::write_volatile(leaf, page_descriptor(page));
            Self::invalidate_leaf(asid, address);
        }
        true
    }

    /// Break just one clean MAP_PRIVATE alias on an L3 write fault.
    /// The retained file still owns the source frame. No VMA split, heap
    /// growth or file lock is needed, including inside copy_to_user.
    #[cfg(feature = "art-runtime")]
    #[inline(never)]
    fn copy_on_write(&mut self, asid: u8, address: usize, usercopy: bool) -> Result<bool, i64> {
        let Some(page) = self.pages.get(address) else {
            return Ok(false);
        };
        if !page.cow || page.protection != Protection::ReadWrite {
            return Ok(false);
        }
        let Some(region) = self.layout.region_at(address as u64) else {
            return Ok(false);
        };
        if region.shared
            || !region.file.is_some_and(|f| f.memory || !f.may_write)
            || region.protection != Protection::ReadWrite
            || address as u64 >= region.file_page_end
        {
            return Ok(false);
        }
        let leaf = self.leaf(address).ok_or(ENOMEM)?;
        let _guard = PageTableGuard::acquire().map_err(|_| ENOMEM)?;
        assert_eq!(unsafe { ptr::read_volatile(leaf) }, page_descriptor(page));
        // Allocation failure must leave the old mapping intact. IRQ masking
        // serializes guest writes, truncations and unmaps on this CPU.
        let copy = Frame::private(linux_pages::Page::allocate()?);
        unsafe {
            ptr::copy_nonoverlapping(
                page.frame.start_address() as *const u8,
                copy.start_address() as *mut u8,
                PAGE_SIZE,
            );
            ptr::write_volatile(leaf, 0);
            Self::invalidate_leaf(asid, address);
        }
        let page = self.pages.get_mut(address).expect("resident COW page");
        page.frame = copy;
        page.cow = false;
        unsafe {
            ptr::write_volatile(leaf, page_descriptor(page));
            Self::invalidate_leaf(asid, address);
        }
        COW_PAGES.fetch_add(1, Ordering::Relaxed);
        if usercopy {
            COW_USERCOPY.fetch_add(1, Ordering::Relaxed);
        }
        Ok(true)
    }

    #[cfg(feature = "art-runtime")]
    fn demand_memory(
        &mut self,
        l1: &OwnedFrame,
        asid: u8,
        address: usize,
        write: bool,
        execute: bool,
    ) -> Result<bool, i64> {
        let Some(region) = self.layout.region_at(address as u64) else {
            return Ok(false);
        };
        if !region.file.is_some_and(|f| f.memory)
            || self.resident(address).is_some()
            || address as u64 >= region.file_page_end
            || region.protection == Protection::None
            || write && region.protection != Protection::ReadWrite
            || execute && region.protection != Protection::ReadExecute
        {
            return Ok(false);
        }
        let protection = region.protection.linux_flags();
        let change = self
            .layout
            .protect(address as u64, PAGE_SIZE as u64, protection)?;
        self.apply(l1, asid, change, None)?;
        Ok(true)
    }

    #[cfg(feature = "art-runtime")]
    fn discard(
        &mut self,
        asid: u8,
        address: u64,
        length: u64,
        anonymous: bool,
    ) -> Result<u64, i64> {
        if length == 0 {
            return if address.is_multiple_of(linux_vm::PAGE) {
                Ok(0)
            } else {
                Err(EINVAL)
            };
        }
        let end = if anonymous {
            self.layout.free_anonymous_range(address, length)?
        } else {
            self.layout.discardable_range(address, length)?
        };
        let guard = PageTableGuard::acquire().map_err(|_| ENOMEM)?;
        let span = address as usize..end as usize;
        for page in self.pages.range(span.clone()) {
            let leaf = self
                .leaf(page.address)
                .expect("resident page has a private table");
            assert_eq!(unsafe { ptr::read_volatile(leaf) }, page_descriptor(page));
            unsafe {
                ptr::write_volatile(leaf, 0);
            }
        }
        // Remove all translations before any physical frame can be reused.
        unsafe {
            invalidate_asid(asid);
        }
        drop(guard);
        DISCARDED_PAGES.fetch_add(self.pages.discard(span) as u64, Ordering::Relaxed);
        // Keep the VMA and its rights. Future faults restore a zero page,
        // immutable archive data or a clean view of the retained file.
        Ok(0)
    }

    #[cfg(feature = "art-runtime")]
    #[inline(never)]
    fn demand_private(
        &mut self,
        asid: u8,
        address: usize,
        write: bool,
        execute: bool,
    ) -> Result<bool, i64> {
        if self.resident(address).is_some() {
            return Ok(false);
        }
        let Some(region) = self.layout.region_at(address as u64) else {
            return Ok(false);
        };
        let protection = region.protection.leaf(execute);
        let bytes = region.file_fault_bytes(address as u64);
        if ((region.file_backed || region.shared) && bytes.is_none())
            || protection == Protection::None
            || write && protection != Protection::ReadWrite
            || execute && protection != Protection::ReadExecute
        {
            return Ok(false);
        }
        if self.pages.len() >= MAX_PAGES {
            return Err(ENOMEM);
        }
        // The original mapping owns all required tables even when its
        // anonymous pages were discarded or file pages have not been read.
        let Some(leaf) = self.leaf(address) else {
            return Ok(false);
        };
        #[cfg(feature = "apk-runtime")]
        if protection == Protection::Read
            && region.deferred.is_some()
            && let Some(physical) = bytes.and_then(crate::linux_rootfs::immutable_page)
            && self.borrow_run(asid, address, physical, *region, leaf)?
        {
            return Ok(true);
        }
        self.pages.reserve_fault(address, 1)?;
        let guard = PageTableGuard::acquire().map_err(|_| ENOMEM)?;
        assert_eq!(unsafe { ptr::read_volatile(leaf) }, 0);
        #[cfg(feature = "apk-runtime")]
        let borrowed = bytes
            .filter(|_| !write)
            .and_then(crate::linux_rootfs::immutable_page);
        #[cfg(not(feature = "apk-runtime"))]
        let borrowed: Option<usize> = None;
        let frame = if let Some(physical) = borrowed {
            // No ownership tag: the initrd outlives every user mapping.
            Frame(physical)
        } else {
            let owned = Frame::private(linux_pages::Page::allocate()?);
            if let Some(source) = bytes {
                unsafe {
                    ptr::copy_nonoverlapping(
                        source.as_ptr(),
                        owned.start_address() as *mut u8,
                        source.len(),
                    );
                }
            }
            owned
        };
        if protection == Protection::ReadExecute {
            crate::userboot::synchronize_instruction_cache(frame.start_address(), PAGE_SIZE);
        }
        let page = Page {
            address,
            frame,
            protection,
            // A later mprotect can grant logical write access. The leaf
            // must remain read-only until a private copy has been installed.
            cow: borrowed.is_some(),
        };
        unsafe {
            ptr::write_volatile(leaf, page_descriptor(&page));
            Self::invalidate_leaf(asid, address);
        }
        self.pages.insert(page);
        drop(guard);
        if bytes.is_some() {
            DEMAND_FILE_PAGES.fetch_add(1, Ordering::Relaxed);
        } else {
            DEMAND_ZERO_PAGES.fetch_add(1, Ordering::Relaxed);
        }
        Ok(true)
    }
    // Batch sequential reads of page-aligned immutable data. Stay in the
    // same L3 and VMA, stop at any resident or partial page, and fall back
    // to an ordinary single fault if speculative metadata cannot fit.
    #[cfg(feature = "apk-runtime")]
    fn borrow_run(
        &mut self,
        asid: u8,
        address: usize,
        physical: usize,
        region: linux_vm::Region,
        leaf: *mut u64,
    ) -> Result<bool, i64> {
        const READ_AHEAD: usize = 32;
        let limit = READ_AHEAD
            .min(MAX_PAGES - self.pages.len())
            .min((LEVEL_2_BLOCK_SIZE - address % LEVEL_2_BLOCK_SIZE) / PAGE_SIZE);
        let mut count = 1;
        while count < limit {
            let delta = count * PAGE_SIZE;
            let next = address + delta;
            if region
                .file_fault_bytes(next as u64)
                .and_then(crate::linux_rootfs::immutable_page)
                != Some(physical + delta)
                || self.resident(next).is_some()
            {
                break;
            }
            count += 1;
        }
        if count == 1 || self.pages.reserve_fault(address, count).is_err() {
            return Ok(false);
        }
        let _guard = PageTableGuard::acquire().map_err(|_| ENOMEM)?;
        for i in 0..count {
            let offset = i * PAGE_SIZE;
            let page = Page {
                address: address + offset,
                frame: Frame(physical + offset),
                protection: Protection::Read,
                cow: true,
            };
            // Each PTE is inside this one already-owned L3. The original
            // file outlives the guest, and mprotect still needs COW.
            unsafe {
                let slot = leaf.add(i);
                assert_eq!(ptr::read_volatile(slot), 0);
                ptr::write_volatile(slot, page_descriptor(&page));
            }
            self.pages.insert(page);
        }
        unsafe { invalidate_asid(asid) };
        DEMAND_FILE_PAGES.fetch_add(count as u64, Ordering::Relaxed);
        Ok(true)
    }

    #[cfg(feature = "art-runtime")]
    fn remap(&mut self, l1: &OwnedFrame, asid: u8, arguments: [u64; 5]) -> Result<u64, i64> {
        let [address, old_length, new_length, flags, destination] = arguments;
        if flags & !7 != 0 {
            return Err(EINVAL);
        }
        let fixed = flags & 2 != 0;
        if fixed && flags & 1 == 0 {
            return Err(EINVAL);
        }
        if flags & 4 != 0 {
            return Err(38);
        } // DONTUNMAP needs separate retained-source fault semantics.
        let old = linux_vm::rounded_length(old_length)?;
        let new = linux_vm::rounded_length(new_length)?;
        let old_end = linux_vm::checked_range(address, old)?;
        if fixed {
            let end = linux_vm::checked_range(destination, new)?;
            if destination < old_end && address < end {
                return Err(EINVAL);
            }
        }
        let region = *self
            .layout
            .regions
            .iter()
            .find(|r| r.start <= address && old_end <= r.end)
            .ok_or(EINVAL)?;
        if region.file_backed || region.shared {
            return Err(38);
        }
        if !fixed && old == new {
            return Ok(address);
        }
        if !fixed && new < old {
            let change = self.layout.unmap(address + new, old - new)?;
            self.apply(l1, asid, change, None)?;
            return Ok(address);
        }
        let protection = region.protection.linux_flags();
        if !fixed {
            let mut growth = self.layout.map(old_end, new - old, protection, 0x100022, 0);
            if let Ok(change) = growth.as_mut()
                && region.wipe_on_fork
            {
                change.layout = change.layout.advise_fork(old_end, new - old, true)?;
            }
            if let Ok(change) = growth.as_mut()
                && region.dont_fork
            {
                change.layout = change.layout.advise_dontfork(old_end, new - old, true)?;
            }
            if let Ok(change) = growth {
                self.apply(l1, asid, change, None)?;
                return Ok(address);
            }
            if flags & 1 == 0 {
                return Err(ENOMEM);
            }
        }
        let hint = if fixed {
            destination
        } else if address < linux_vm::LOW_END {
            linux_vm::LOW_START
        } else {
            0
        };
        let mut change =
            self.layout
                .map(hint, new, protection, if fixed { 0x32 } else { 0x22 }, 0)?;
        let result = change.start;
        change.layout = change.layout.unmap(address, old)?.layout;
        if region.wipe_on_fork {
            change.layout = change.layout.advise_fork(result, new, true)?;
        }
        if region.dont_fork {
            change.layout = change.layout.advise_dontfork(result, new, true)?;
        }
        // Both layout changes, all destination pages/copies and metadata are
        // prepared before either address changes. Allocation failure leaves
        // the old mapping and contents intact; no rollback allocation occurs.
        self.apply(
            l1,
            asid,
            change,
            Some(Source::Move {
                start: address as usize,
                end: old_end as usize,
            }),
        )?;
        Ok(result)
    }
    pub(super) fn map(&mut self, l1: &OwnedFrame, asid: u8, args: [u64; 6]) -> Result<u64, i64> {
        let change = self
            .layout
            .map(args[0], args[1], args[2], args[3], args[5])?;
        let start = change.start;
        self.apply(l1, asid, change, None)?;
        Ok(start)
    }

    pub(super) fn protect(
        &mut self,
        l1: &OwnedFrame,
        asid: u8,
        address: u64,
        length: u64,
        protection: u64,
    ) -> Result<u64, i64> {
        if length == 0 {
            return if address.is_multiple_of(linux_vm::PAGE) {
                Ok(0)
            } else {
                Err(EINVAL)
            };
        }
        let result = self
            .layout
            .protect(address, length, protection)
            .and_then(|change| self.apply(l1, asid, change, None));
        #[cfg(feature = "art-runtime")]
        if let Err(error) = result {
            crate::kprintln!(
                "LINUX_MPROTECT_FAILED address={:#x} length={} protection={} errno={} regions={} pages={} tables={}",
                address,
                length,
                protection,
                error,
                self.layout.regions.len(),
                self.pages.len(),
                self.tables.len()
            );
        }
        result?;
        Ok(0)
    }

    pub(super) fn unmap(
        &mut self,
        l1: &OwnedFrame,
        asid: u8,
        address: u64,
        length: u64,
    ) -> Result<u64, i64> {
        let change = self.layout.unmap(address, length)?;
        self.apply(l1, asid, change, None)?;
        Ok(0)
    }

    fn apply(
        &mut self,
        l1: &OwnedFrame,
        asid: u8,
        change: Change,
        source: Option<Source<'_>>,
    ) -> Result<(), i64> {
        assert!(crate::arch::aarch64::irq_is_masked());
        let start = change.start as usize;
        let end = change.end as usize;
        let target = start..end;
        // The remap preflight has rejected overlapping source/destination.
        let moved = match source {
            #[cfg(feature = "art-runtime")]
            Some(Source::Move { start, end }) => start..end,
            _ => 0..0,
        };
        let replacing = if change.replace { target.clone() } else { 0..0 };
        let removals = self.pages.count(&replacing) + self.pages.count(&moved);
        let remaining = self.pages.len() - removals;
        let mut pending = Prepared::default();
        if change.protection.is_some_and(|p| p != Protection::None) || source.is_some() {
            let count = (end - start) / PAGE_SIZE;
            if count > MAX_PAGES {
                return Err(ENOMEM);
            }
            // Reserving the entire stack for each worker, and the entire
            // Java heap before its first write, competes with DEX loading.
            // Keep the VMA and leaf tables, reuse resident pages, and let
            // demand_private supply a zeroed page on the first access.
            let lazy_zero = cfg!(feature = "apk-demand-paging")
                && source.is_none()
                && count >= 16
                && matches!(
                    change.protection,
                    Some(Protection::Read | Protection::ReadWrite | Protection::Jit)
                );
            if !lazy_zero
                && !(change.replace
                    && change
                        .layout
                        .region_at(change.start)
                        .is_some_and(|r| r.deferred.is_some()))
            {
                pending.pages.try_reserve_exact(count).map_err(|_| ENOMEM)?;
            }
            pending
                .tables
                .try_reserve_exact(MAX_TABLES)
                .map_err(|_| ENOMEM)?;
            // Walk each L2/L3 key once, including tables just prepared for
            // this mapping. A large APK spans tens of thousands of leaves.
            let mut prepared = [None; 2];
            for address in (start..end).step_by(PAGE_SIZE) {
                let region = change.layout.region_at(address as u64).ok_or(ENOMEM)?;
                if region.file_backed && address as u64 >= region.file_page_end {
                    continue;
                }
                if !change.replace && self.resident(address).is_some() {
                    continue;
                }
                for (slot, (level, key)) in prepared
                    .iter_mut()
                    .zip([(2, address >> 30), (3, address >> 21)])
                {
                    if slot.replace(key) == Some(key) {
                        continue;
                    }
                    // Addresses ascend, so the per-level keys cannot
                    // repeat after the prepared-key check above.
                    if self.table(level, key).is_some() {
                        continue;
                    }
                    if self.tables.len() + pending.tables.len() >= MAX_TABLES {
                        return Err(ENOMEM);
                    }
                    let frame = memory::allocate_frame().map_err(|_| ENOMEM)?;
                    unsafe {
                        zero_table(&frame);
                    }
                    pending.tables.push(Table { level, key, frame });
                }
                // Reserve page tables at map time. Faults can only fill a
                // validated leaf. Preserve any private edits on mprotect.
                if region.deferred.is_some() || (lazy_zero && !region.file_backed && !region.shared)
                {
                    continue;
                }
                #[cfg(feature = "art-runtime")]
                let previous = match source {
                    Some(Source::Move {
                        start: from,
                        end: until,
                    }) => {
                        let old = from + address - start;
                        if old < until {
                            self.resident(old)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                #[cfg(feature = "art-runtime")]
                if matches!(source, Some(Source::Move { .. }))
                    && previous.is_none()
                    && change.protection == Some(Protection::None)
                {
                    continue;
                }
                if remaining + pending.pages.len() >= MAX_PAGES {
                    return Err(ENOMEM);
                }
                // MAP_POPULATE needs every leaf installed immediately, not a
                // second physical copy of each immutable APK or ELF page.
                // The image stays pinned. Keep even writable private mappings
                // read-only until the first store, as for a deferred fault.
                #[cfg(feature = "apk-runtime")]
                if let Some(Source::File(bytes)) = source
                    && let Some(full) = bytes.get(address - start..address - start + PAGE_SIZE)
                    && let Some(physical) = crate::linux_rootfs::immutable_page(full)
                {
                    pending.pages.push(Page {
                        address,
                        frame: Frame(physical),
                        protection: change.protection.unwrap().leaf(false),
                        cow: !region.shared,
                    });
                    continue;
                }
                #[cfg(feature = "art-runtime")]
                let shared = region.file.filter(|file| file.memory).map(|file| {
                    let memory = match source {
                        Some(Source::Memory(memory)) if memory.inode() == file.inode => memory,
                        _ => self
                            .memories
                            .iter()
                            .filter_map(|f| f.memory())
                            .find(|m| m.inode() == file.inode)
                            .expect("retained memfd mapping"),
                    };
                    memory
                        .page(file.offset + address as u64 - region.file_origin)
                        .expect("resident memfd page below EOF")
                });
                #[cfg(feature = "art-runtime")]
                let frame = match shared {
                    Some(frame) => Frame::shared(frame),
                    None => Frame::private(linux_pages::Page::allocate()?),
                };
                #[cfg(not(feature = "art-runtime"))]
                let frame = Frame::private(linux_pages::Page::allocate()?);
                if let Some(Source::File(bytes)) = source {
                    let offset = address - start;
                    let count = bytes.len().saturating_sub(offset).min(PAGE_SIZE);
                    if count != 0 {
                        unsafe {
                            ptr::copy_nonoverlapping(
                                bytes.as_ptr().add(offset),
                                frame.start_address() as *mut u8,
                                count,
                            );
                        }
                    }
                }
                #[cfg(feature = "art-runtime")]
                if let Some(old) = previous {
                    unsafe {
                        ptr::copy_nonoverlapping(
                            old.frame.start_address() as *const u8,
                            frame.start_address() as *mut u8,
                            PAGE_SIZE,
                        );
                    }
                }
                pending.pages.push(Page {
                    address,
                    frame,
                    protection: change.protection.unwrap().leaf(false),
                    cow: region.private_memory(),
                });
            }
        }
        // Reserve every metadata mutation before publishing any descriptor.
        self.tables
            .try_reserve(pending.tables.len())
            .map_err(|_| ENOMEM)?;
        let mut removed = Vec::new();
        removed.try_reserve_exact(removals).map_err(|_| ENOMEM)?;
        self.pages.reserve_map(&pending.pages, &replacing)?;
        let guard = PageTableGuard::acquire().map_err(|_| ENOMEM)?;
        let added_tables = pending.tables.len() as u64;
        for page in self
            .pages
            .range(target.clone())
            .chain(self.pages.range(moved.clone()))
        {
            assert_eq!(
                unsafe { ptr::read_volatile(self.leaf(page.address).unwrap()) },
                page_descriptor(page)
            );
        }
        // Break old mappings before releasing/reusing frames or rights.
        for page in self
            .pages
            .range(target.clone())
            .chain(self.pages.range(moved.clone()))
        {
            unsafe {
                ptr::write_volatile(self.leaf(page.address).unwrap(), 0);
            }
        }
        unsafe {
            invalidate_asid(asid);
        }
        self.pages.remove(replacing, &mut removed);
        self.pages.remove(moved, &mut removed);
        // L2 parents precede their L3 children in the prepared list.
        for table in pending.tables.drain(..) {
            let entry = if table.level == 2 {
                unsafe {
                    (*(l1.start_address() as *mut PageTable))
                        .0
                        .as_mut_ptr()
                        .add(table.key)
                }
            } else {
                let parent = self.table(2, table.key >> 9).expect("prepared L2 parent");
                unsafe {
                    (*(parent as *mut PageTable))
                        .0
                        .as_mut_ptr()
                        .add(table.key & 511)
                }
            };
            assert_eq!(unsafe { ptr::read_volatile(entry) }, 0);
            unsafe {
                publish_new_hierarchy(
                    entry,
                    table.frame.start_address() as u64 | DESCRIPTOR_TABLE_OR_PAGE,
                );
            }
            let index = self
                .tables
                .binary_search_by_key(&(table.level, table.key), |t| (t.level, t.key))
                .expect_err("duplicate translation table");
            self.tables.insert(index, table);
        }
        for page in pending.pages.drain(..) {
            self.pages.insert(page);
        }
        if let Some(protection) = change.protection {
            self.pages.protect(target.clone(), protection.leaf(false));
        }
        for page in self.pages.range(target) {
            if page.protection == Protection::ReadExecute {
                crate::userboot::synchronize_instruction_cache(
                    page.frame.start_address(),
                    PAGE_SIZE,
                );
            }
            unsafe {
                ptr::write_volatile(self.leaf(page.address).unwrap(), page_descriptor(page));
            }
        }
        unsafe {
            invalidate_asid(asid);
        }
        drop(guard);
        LIVE_TABLES.fetch_add(added_tables, Ordering::AcqRel);
        self.layout = change.layout;
        drop(removed);
        if removals != 0 {
            self.pages.trim();
        }
        #[cfg(feature = "art-runtime")]
        self.retain_memories();
        Ok(())
    }

    fn table(&self, level: u8, key: usize) -> Option<usize> {
        self.tables
            .binary_search_by_key(&(level, key), |t| (t.level, t.key))
            .ok()
            .map(|i| self.tables[i].frame.start_address())
    }

    fn leaf(&self, address: usize) -> Option<*mut u64> {
        let table = self.table(3, address >> 21)?;
        Some(unsafe {
            (*(table as *mut PageTable))
                .0
                .as_mut_ptr()
                .add((address >> 12) & 511)
        })
    }

    pub(super) fn access(&self, address: usize) -> Option<UserPageAccess> {
        // A kernel copy can write a JIT page in read/execute mode. Check
        // the VMA first and let the guarded copy fault switch the leaf.
        #[cfg(feature = "apk-runtime")]
        if self
            .layout
            .region_at(address as u64)
            .is_some_and(|r| r.protection == Protection::Jit)
        {
            return Some(UserPageAccess::ReadWrite);
        }
        let protection = self.resident(address).map(|page| page.protection);
        #[cfg(feature = "art-runtime")]
        let protection = protection.or_else(|| {
            self.layout
                .region_at(address as u64)
                .filter(|r| {
                    (!r.file_backed && !r.shared)
                        || ((r.deferred.is_some() || r.file.is_some_and(|f| f.memory))
                            && (address as u64) < r.file_page_end)
                })
                .map(|r| r.protection)
        });
        protection.and_then(|protection| match protection {
            Protection::None => None,
            Protection::Read => Some(UserPageAccess::ReadOnly),
            Protection::ReadWrite | Protection::Jit => Some(UserPageAccess::ReadWrite),
            Protection::ReadExecute => Some(UserPageAccess::ReadExecute),
        })
    }

    pub(super) fn verify(&self, l1: &OwnedFrame) -> bool {
        // A private L2 can cover the upper part of slot zero. The rest
        // contains immutable device descriptors with kernel-only leaves.
        let low_parent = memory::LARGE_GUEST && self.table(2, 0).is_some();
        for key in (0..ENTRY_COUNT).filter(|key| {
            (low_parent && *key == 0) || linux_vm::is_arena_address((*key as u64) << 30)
        }) {
            let expected = self
                .table(2, key)
                .map_or(0, |address| address as u64 | DESCRIPTOR_TABLE_OR_PAGE);
            if unsafe { ptr::read_volatile((l1.start_address() as *const u64).add(key)) }
                != expected
            {
                return false;
            }
        }
        for table in &self.tables {
            for index in 0..ENTRY_COUNT {
                let expected = if low_parent
                    && table.level == 2
                    && table.key == 0
                    && index < linux_vm::LOW_START as usize / LEVEL_2_BLOCK_SIZE
                {
                    // SAFETY: the boot device map is sealed before any process starts.
                    unsafe { (*LEVEL_2_DEVICES.0.get()).0[index] }
                } else if table.level == 2 {
                    self.table(3, (table.key << 9) + index)
                        .map_or(0, |address| address as u64 | DESCRIPTOR_TABLE_OR_PAGE)
                } else {
                    let address = (table.key << 21) + index * PAGE_SIZE;
                    self.resident(address).map_or(0, page_descriptor)
                };
                if unsafe {
                    ptr::read_volatile((table.frame.start_address() as *const u64).add(index))
                } != expected
                {
                    return false;
                }
            }
        }
        true
    }

    pub(super) unsafe fn detach(&self, l1: &OwnedFrame) {
        for table in &self.tables {
            if table.level == 2 {
                unsafe {
                    ptr::write_volatile((l1.start_address() as *mut u64).add(table.key), 0);
                }
            }
        }
    }

    pub(super) fn release(mut self) {
        LIVE_TABLES.fetch_sub(self.tables.len() as u64, Ordering::AcqRel);
        drop(self.pages);
        for table in self.tables.drain(..) {
            release_destroyed_address_space_frame(table.frame, "Linux private table");
        }
    }

    pub(super) fn disjoint_from(&self, other: &Self, image: &[OwnedUserPage]) -> bool {
        if self.pages.len() == 0 {
            return true;
        }
        // Identity-mapped RAM is bounded. Avoid comparing hundreds of
        // thousands of resident pages pairwise while IRQs are masked.
        // Retained memfd aliases may overlap only with other aliases.
        let mut occupied = Vec::new();
        let words = (EARLY_RAM_END - EARLY_RAM_START) / PAGE_SIZE / 64;
        if occupied.try_reserve_exact(words).is_err() {
            return false;
        }
        occupied.resize(words, 0u64);
        for address in image.iter().map(|p| p.frame.start_address()).chain(
            other
                .pages
                .iter()
                .filter(|p| p.frame.0 & 1 != 0)
                .map(|p| p.frame.start_address()),
        ) {
            let index = (address - EARLY_RAM_START) / PAGE_SIZE;
            occupied[index / 64] |= 1 << (index % 64);
        }
        // user_frames_are_disjoint also checks the reverse direction.
        self.pages.iter().all(|page| {
            let index = (page.frame.start_address() - EARLY_RAM_START) / PAGE_SIZE;
            occupied[index / 64] & (1 << (index % 64)) == 0
        })
    }
    pub(super) fn table_count(&self) -> usize {
        self.tables.len()
    }
}

fn page_descriptor(page: &Page) -> u64 {
    match page.protection {
        Protection::None => 0,
        Protection::Jit => unreachable!("JIT pages require a selected leaf mode"),
        Protection::Read => user_ro_nx_page_descriptor(page.frame.start_address()).unwrap(),
        Protection::ReadWrite if page.cow => {
            user_ro_nx_page_descriptor(page.frame.start_address()).unwrap()
        }
        Protection::ReadWrite => user_rw_nx_page_descriptor(page.frame.start_address()).unwrap(),
        Protection::ReadExecute => user_ro_x_page_descriptor(page.frame.start_address()).unwrap(),
    }
}

impl UserAddressSpace {
    #[cfg(feature = "apk-runtime")]
    pub fn prepare_linux_mmap(&mut self, seed: u32) -> Result<(), AddressSpaceError> {
        assert!(self.linux.layout.regions.is_empty() && self.linux.tables.is_empty());
        self.linux.layout = VmLayout::randomized(seed);
        if !memory::LARGE_GUEST {
            return Ok(());
        }

        // Slot zero contains devices at its lower end. Never add user
        // descriptors to the shared boot hierarchy. Copy its L2 once while
        // this address space is still unpublished, retaining the device L3s.
        const FIRST: usize = linux_vm::LOW_START as usize / LEVEL_2_BLOCK_SIZE;
        const _: () = assert!(linux_vm::LOW_START.is_multiple_of(LEVEL_2_BLOCK_SIZE as u64));
        self.linux
            .tables
            .try_reserve_exact(1)
            .map_err(|_| AddressSpaceError::OutOfMemory)?;
        let _guard = PageTableGuard::acquire().map_err(|_| AddressSpaceError::Busy)?;
        // SAFETY: boot tables are immutable. The L1 is owned by self, its
        // ASID was invalidated at creation and has not been run yet.
        let devices = unsafe { &*LEVEL_2_DEVICES.0.get() };
        let entry = self.level_1.start_address() as *mut u64;
        if unsafe { ptr::read_volatile(entry) } != table_descriptor(devices)
            || devices.0[FIRST..].iter().any(|&d| d != 0)
            || current_translation_context() == self.translation
        {
            return Err(AddressSpaceError::KernelHierarchyCorrupt);
        }
        let frame = memory::allocate_frame().map_err(|_| AddressSpaceError::OutOfMemory)?;
        // SAFETY: initialize the entire new L2 before publishing its
        // physical address. Every slot available to userspace starts empty.
        unsafe {
            ptr::copy_nonoverlapping(devices, frame.start_address() as *mut PageTable, 1);
            asm!("dsb ishst", options(nostack, preserves_flags));
            ptr::write_volatile(entry, table_descriptor_address(frame.start_address()));
            asm!("dsb ishst", options(nostack, preserves_flags));
        }
        self.linux.tables.push(Table {
            level: 2,
            key: 0,
            frame,
        });
        LIVE_TABLES.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    #[cfg(feature = "art-runtime")]
    pub fn linux_resize_memory_file<'a>(
        memory: &bndroid_kernel::linux_memfd::MemoryFile,
        length: u64,
        spaces: impl Iterator<Item = &'a mut UserAddressSpace>,
    ) -> Result<u64, i64> {
        let prepared = memory.prepare_resize(length)?;
        let guard = PageTableGuard::acquire().map_err(|_| ENOMEM)?;
        // Every address space withdraws stale translations before any backing
        // frame can be freed. Allocation and lock failure precede all changes.
        for space in spaces {
            space
                .linux
                .update_memory_aliases(space.asid(), memory, length);
        }
        unsafe {
            memory.commit_resize(prepared);
        }
        drop(guard);
        Ok(0)
    }
    #[cfg(feature = "art-runtime")]
    pub fn linux_memfd_may_write(&self, inode: u64) -> bool {
        self.linux.layout.regions.iter().any(|r| {
            r.shared
                && r.file
                    .is_some_and(|f| f.memory && f.inode == inode && f.may_write)
        })
    }
    #[cfg(feature = "art-runtime")]
    pub fn linux_shared_futex(&self, address: u64) -> Option<(u64, u64)> {
        let regions = &self.linux.layout.regions;
        let r = regions.get(regions.partition_point(|r| r.end <= address))?;
        if !r.shared || address < r.start || address.checked_add(4)? > r.end {
            return None;
        }
        let file = r.file.filter(|f| f.memory)?;
        Some((file.inode, file.offset + address - r.file_origin))
    }
    #[cfg(feature = "art-runtime")]
    pub fn linux_mmap_memory(
        &mut self,
        args: [u64; 6],
        opened: &bndroid_kernel::linux_fd::FileRef,
    ) -> Result<u64, i64> {
        self.linux_mmap_backing(args, opened, None)
    }
    #[cfg(feature = "art-runtime")]
    pub fn linux_mmap_binder(
        &mut self,
        mut args: [u64; 6],
        opened: &bndroid_kernel::linux_fd::FileRef,
        path: &'static str,
    ) -> Result<u64, i64> {
        // Binder accepts MAP_PRIVATE but its receive pool is kernel-owned;
        // userspace can never write it, obtain a COW view, or execute it.
        if args[2] != 1 || args[5] != 0 || !matches!(args[3] & 3, 1 | 2) {
            return Err(EACCES);
        }
        args[3] = (args[3] & !3) | 1;
        self.linux_mmap_backing(args, opened, Some(path))
    }
    #[cfg(feature = "art-runtime")]
    fn linux_mmap_backing(
        &mut self,
        args: [u64; 6],
        opened: &bndroid_kernel::linux_fd::FileRef,
        device_path: Option<&'static str>,
    ) -> Result<u64, i64> {
        let memory = opened.memory().ok_or(19)?;
        if args[5] > i64::MAX as u64 || !args[5].is_multiple_of(PAGE_SIZE as u64) {
            return Err(EINVAL);
        }
        if !matches!(args[3] & 3, 1 | 2) || args[3] & 0x20 != 0 {
            return Err(EINVAL);
        }
        // Only a shared writer modifies the file. A private writable
        // mapping needs a readable fd, even when the inode is sealed.
        if args[3] & 3 == 1 && args[2] & 2 != 0 {
            if !opened.writable() {
                return Err(EACCES);
            }
            if !memory.may_write() {
                return Err(1);
            }
        }
        let mut change = self.linux.layout.map_with_backing(
            args[0],
            args[1],
            args[2],
            args[3] | 0x20,
            args[5],
            Some(linux_vm::FileBacking {
                available: memory.len().saturating_sub(args[5]),
                offset: args[5],
                inode: memory.inode(),
                path: device_path.unwrap_or("memfd:anonymous (deleted)"),
                memory: true,
                may_write: device_path.is_none() && opened.writable() && memory.may_write(),
                may_execute: device_path.is_none() && opened.executable_backing(),
            }),
        )?;
        if device_path.is_some() || !opened.executable_backing() {
            for region in &mut change.layout.regions {
                if region.file.is_some_and(|f| f.inode == memory.inode()) {
                    region.dont_fork = true;
                }
            }
        }
        let start = change.start;
        if !self
            .linux
            .memories
            .iter()
            .any(|f| f.memory().unwrap().inode() == memory.inode())
        {
            self.linux.memories.try_reserve(1).map_err(|_| ENOMEM)?;
            self.linux.memories.push(opened.clone());
        }
        let result = self.linux.apply(
            &self.level_1,
            self.asid(),
            change,
            Some(Source::Memory(memory)),
        );
        self.linux.retain_memories();
        result?;
        Ok(start)
    }
    // Only external frames can alias other app mappings. Account each
    // present virtual page; never count a reserved but unfaulted region.
    #[cfg(feature = "apk-runtime")]
    pub fn linux_shared_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.linux
            .pages
            .iter()
            .filter(|p| p.frame.0 & 1 == 0)
            .map(|p| p.frame.start_address().wrapping_sub(memory::RAM_START) / PAGE_SIZE)
    }

    #[cfg(feature = "apk-runtime")]
    pub fn linux_resident_pages(&self) -> usize {
        self.mappings.pages.len() + self.linux.pages.len()
    }

    #[cfg(feature = "art-runtime")]
    pub fn linux_peak_pages(&self) -> u64 {
        (self.mappings.pages.len() + self.linux.pages.peak()) as u64
    }
    #[cfg(feature = "art-runtime")]
    pub fn linux_demand_fault(&mut self, esr: u64, address: u64, _user_pc: Option<u64>) -> bool {
        let class = (esr >> 26) & 63;
        if !matches!(class, 0x20 | 0x24 | 0x25) || esr & ((1 << 7) | (1 << 9) | (1 << 10)) != 0 {
            return false;
        }
        let page = address as usize & !(PAGE_SIZE - 1);
        // A user cache maintenance instruction (e.g. dc civac over a
        // fresh JIT range) can fault on a missing translation. CM sets
        // WnR but never writes bytes. It must not break COW or grant RW.
        let write = class != 0x20 && esr & ((1 << 6) | (1 << 8)) == (1 << 6);
        match esr & 63 {
            #[cfg(feature = "apk-runtime")]
            0x0f if class == 0x20 => return self.linux.switch_jit(self.asid(), page, true),
            0x0f if write => {
                // A store into its own instruction page cannot be retried
                // under W^X. Refuse it instead of trapping indefinitely.
                #[cfg(feature = "apk-runtime")]
                if !_user_pc.is_some_and(|pc| pc as usize & !(PAGE_SIZE - 1) == page)
                    && self.linux.switch_jit(self.asid(), page, false)
                {
                    return true;
                }
                return self
                    .linux
                    .copy_on_write(self.asid(), page, class == 0x25)
                    .unwrap_or(false);
            }
            4..=7 => {}
            _ => return false,
        }
        if self
            .linux
            .demand_memory(&self.level_1, self.asid(), page, write, class == 0x20)
            .unwrap_or(false)
        {
            return true;
        }
        self.linux
            .demand_private(self.asid(), page, write, class == 0x20)
            .unwrap_or(false)
    }
    #[cfg(feature = "art-runtime")]
    pub fn linux_file_eof(&self, address: u64) -> bool {
        self.linux.layout.regions.iter().any(|r| {
            r.file_backed && r.start <= address && address < r.end && address >= r.file_page_end
        })
    }
    #[cfg(feature = "art-runtime")]
    pub fn linux_user_mapped(&self, address: u64) -> bool {
        self.mappings
            .pages
            .iter()
            .any(|page| page.virtual_address as u64 == address & !(PAGE_SIZE as u64 - 1))
            || self
                .linux
                .layout
                .regions
                .iter()
                .any(|region| region.start <= address && address < region.end)
    }
    #[cfg(feature = "art-runtime")]
    pub fn linux_signal_trampoline(&mut self) -> Result<u64, i64> {
        // mov x8, #139; svc #0; brk #0. Owned RX mapping, never a writable
        // stack trampoline or a shared privileged kernel page.
        static CODE: [u8; 12] = [0x68, 0x11, 0x80, 0xd2, 1, 0, 0, 0xd4, 0, 0, 0x20, 0xd4];
        self.linux_mmap_file(
            [0, PAGE_SIZE as u64, 5, 2, 0, 0],
            bndroid_kernel::linux_fs::Node {
                path: "[bndroid-sigreturn]",
                data: &CODE,
                kind: bndroid_kernel::linux_fs::Kind::File,
                mode: 0o555,
                inode: 0,
            },
        )
    }
    #[cfg(feature = "art-runtime")]
    pub fn linux_mremap(&mut self, r: &[u64; 31]) -> Result<u64, i64> {
        self.linux
            .remap(&self.level_1, self.asid(), r[..5].try_into().unwrap())
    }
    #[cfg(feature = "art-runtime")]
    pub fn linux_proc_snapshot(
        &self,
        stat: &mut bndroid_kernel::linux_proc::Stat,
        view: bndroid_kernel::linux_proc::View,
        owner: bndroid_kernel::linux_launch::Credentials,
    ) -> Result<bndroid_kernel::linux_proc::Snapshot, i64> {
        use bndroid_kernel::linux_proc::{
            Breakdown, Map, View,
            smaps::{self, Mappings, Resident},
        };
        let detailed = view == View::Smaps;
        let list = matches!(view, View::Maps | View::Smaps);
        let mut low = u64::MAX;
        let mut high = 0;
        let failure = |stage: &str, bytes: usize, error: i64| {
            crate::kprintln!(
                "LINUX_PROC_SNAPSHOT_FAILED stage={} bytes={} limit={} regions={} native_pages={} heap_free={} errno={}",
                stage,
                bytes,
                bndroid_kernel::linux_proc::MAX_SNAPSHOT,
                self.linux.layout.regions.len(),
                self.mappings.pages.len(),
                crate::kernel_heap::stats().map_or(0, |s| s.free_bytes),
                error
            );
            error
        };
        let mut rows: Vec<(Map, Resident)> = Vec::new();
        if list {
            rows.try_reserve_exact(self.mappings.pages.len() + self.linux.layout.regions.len())
                .map_err(|_| failure("rows", 0, ENOMEM))?;
        }
        let mut memory = Breakdown::default();
        let layout = &self.mappings.metadata.layout;
        stat.resident_pages = (self.mappings.pages.len() + self.linux.pages.len()) as u64;
        stat.peak_pages = self.linux_peak_pages();
        stat.resident_limit = ((MAX_PAGES + self.mappings.pages.len()) * PAGE_SIZE) as u64;
        for page in &self.mappings.pages {
            let start = page.virtual_address as u64;
            let end = start + PAGE_SIZE as u64;
            if page.access == UserPageAccess::ReadExecute {
                stat.code_start = if stat.code_start == 0 {
                    start
                } else {
                    stat.code_start.min(start)
                };
                stat.code_end = stat.code_end.max(end);
            }
            if !list {
                low = low.min(start);
                high = high.max(end);
                stat.virtual_bytes += PAGE_SIZE as u64;
                if page.access == UserPageAccess::ReadExecute {
                    memory.code_bytes += PAGE_SIZE as u64;
                } else if page.access == UserPageAccess::ReadWrite {
                    if (layout.stack_start..layout.stack_end).contains(&page.virtual_address) {
                        memory.stack_bytes += PAGE_SIZE as u64;
                    } else {
                        memory.data_bytes += PAGE_SIZE as u64;
                    }
                }
                continue;
            }
            rows.push((
                Map {
                    start,
                    end,
                    read: page.access != UserPageAccess::NoAccess,
                    write: page.access == UserPageAccess::ReadWrite,
                    execute: page.access == UserPageAccess::ReadExecute,
                    shared: false,
                    offset: 0,
                    inode: 0,
                    name: if page.virtual_address >= layout.stack_start
                        && page.virtual_address < layout.stack_end
                    {
                        "[stack]"
                    } else {
                        "[bndroid-loader]"
                    },
                },
                Resident {
                    pages: 1,
                    anonymous: 1,
                },
            ));
        }
        for region in &self.linux.layout.regions {
            if !list {
                low = low.min(region.start);
                high = high.max(region.end);
                let bytes = region.end - region.start;
                stat.virtual_bytes += bytes;
                if view == View::Stat {
                    continue;
                }
                if region.protection.writable() && !region.shared {
                    memory.data_bytes += bytes;
                }
                if let Some(file) = region.file {
                    let span = region.start as usize..region.end as usize;
                    // Clean immutable mappings and shared memory have
                    // external frames. Count a COW copy as anonymous.
                    let count = self
                        .linux
                        .pages
                        .range(span)
                        .filter(|p| p.frame.0 & 1 == 0)
                        .count() as u64;
                    if file.memory {
                        memory.shared_pages += count;
                    } else {
                        memory.file_pages += count;
                    }
                }
                continue;
            }
            let (offset, inode, name) = region.file.map_or((0, 0, ""), |file| {
                (
                    file.offset + region.start - region.file_origin,
                    file.inode,
                    if file.memory && !file.path.starts_with("/dev/") {
                        self.linux
                            .memories
                            .iter()
                            .filter_map(|f| f.memory())
                            .find(|m| m.inode() == file.inode)
                            .expect("retained memfd proc name")
                            .proc_name()
                    } else {
                        file.path
                    },
                )
            });
            let mut rss = Resident::default();
            if detailed {
                for page in self
                    .linux
                    .pages
                    .range(region.start as usize..region.end as usize)
                {
                    rss.pages += 1;
                    rss.anonymous += u32::from(region.file.is_none() || page.frame.0 & 1 != 0);
                }
            }
            rows.push((
                Map {
                    start: region.start,
                    end: region.end,
                    read: region.protection != Protection::None,
                    write: region.protection.writable(),
                    execute: region.protection.executable(),
                    shared: region.shared,
                    offset,
                    inode,
                    name,
                },
                rss,
            ));
        }
        match view {
            View::Comm => return stat.command().map(Into::into),
            View::Stat => return stat.text().map(Into::into),
            View::Status => return stat.status(&memory, owner).map(Into::into),
            View::Statm => return stat.statm(&memory).map(Into::into),
            View::Rollup => {
                return smaps::rollup(
                    low,
                    high,
                    stat.resident_pages,
                    stat.resident_pages
                        .saturating_sub(memory.file_pages + memory.shared_pages),
                );
            }
            View::Maps | View::Smaps => rows.sort_unstable_by_key(|(row, _)| row.start),
        }
        // Merge adjacent native pages only when their effective rights/name
        // agree. Sparse mappings already retain their file offset identity.
        let mut text = Mappings::new(view);
        let mut previous: Option<(Map, Resident)> = None;
        for (row, rss) in rows {
            if let Some((p, count)) = previous.as_mut() {
                if p.end == row.start
                    && p.read == row.read
                    && p.write == row.write
                    && p.execute == row.execute
                    && p.shared == row.shared
                    && p.name == row.name
                    && p.inode == row.inode
                    && ((p.inode == 0 && p.offset == row.offset)
                        || p.offset.checked_add(p.end - p.start) == Some(row.offset))
                {
                    p.end = row.end;
                    count.add(rss);
                    continue;
                }
                text.append(p, *count)
                    .map_err(|e| failure("text", text.header_bytes(), e))?;
            }
            previous = Some((row, rss));
        }
        if let Some((row, rss)) = previous {
            text.append(&row, rss)
                .map_err(|e| failure("text", text.header_bytes(), e))?;
        }
        if text.header_bytes() > 128 * 1024 {
            crate::kprintln!(
                "LINUX_PROC_SNAPSHOT_OK bytes={} limit={} regions={} smaps={}",
                text.header_bytes(),
                bndroid_kernel::linux_proc::MAX_SNAPSHOT,
                self.linux.layout.regions.len(),
                detailed as u8
            );
        }
        Ok(text.finish())
    }
    /// Query only the calling address space. Looking at sparse anonymous
    /// mappings must not fault pages in. Immutable archive pages and the
    /// current in-memory file extent already reside in physical RAM.
    #[cfg(feature = "art-runtime")]
    pub fn linux_residency(&self, start: u64, length: u64, bytes: &mut [u8]) -> Result<(), i64> {
        self.linux_msync(start, length, 0)?;
        if bytes.len() as u64 != length.div_ceil(linux_vm::PAGE) {
            return Err(EINVAL);
        }
        for (i, byte) in bytes.iter_mut().enumerate() {
            let address = start + i as u64 * linux_vm::PAGE;
            *byte = u8::from(match self.linux.layout.region_at(address) {
                None => true, // validated fixed image or stack
                Some(r) => {
                    self.linux.resident(address as usize).is_some()
                        || r.file_backed && address < r.file_page_end
                }
            });
        }
        Ok(())
    }

    #[cfg(feature = "art-runtime")]
    pub fn linux_msync(&self, address: u64, length: u64, flags: u64) -> Result<u64, i64> {
        // Writable shared mappings already alias charged guest pages. This
        // profile has no persistent writeback. Still reject unmapped holes
        // and privileged identity mappings visible only to the kernel.
        let result = self.linux.layout.msync(address, length, flags);
        if result != Err(ENOMEM) {
            return result;
        }
        let end = address
            .checked_add(linux_vm::rounded_length(length)?)
            .ok_or(ENOMEM)?;
        if end > INIT_USER_WINDOW_END as u64 || address < INIT_USER_WINDOW_START as u64 {
            return Err(ENOMEM);
        }
        for page in (address..end).step_by(PAGE_SIZE) {
            if !self
                .mappings
                .pages
                .iter()
                .any(|entry| entry.virtual_address as u64 == page)
            {
                return Err(ENOMEM);
            }
        }
        Ok(0)
    }
    #[cfg(feature = "bionic-dynamic-runtime")]
    pub fn linux_madvise(&mut self, address: u64, length: u64, advice: u64) -> Result<u64, i64> {
        #[cfg(feature = "art-runtime")]
        if matches!(advice, 4 | 8) {
            return self
                .linux
                .discard(self.asid(), address, length, advice == 8);
        }
        #[cfg(feature = "art-runtime")]
        if matches!(advice, 0..=3 | 14..=17) {
            // Prefetch, huge page and dump hints do not alter guest pages.
            // This kernel uses 4 KiB leaves and never produces core dumps.
            // Validate the whole user-owned range, including inaccessible VMAs.
            return self.linux_msync(address, length, 0);
        }
        #[cfg(feature = "art-runtime")]
        if matches!(advice, 10 | 11) {
            self.linux.layout = self
                .linux
                .layout
                .advise_dontfork(address, length, advice == 10)?;
            return Ok(0);
        }
        if !matches!(advice, 18 | 19) {
            return Err(EINVAL);
        }
        self.linux.layout = self
            .linux
            .layout
            .advise_fork(address, length, advice == 18)?;
        Ok(0)
    }

    #[cfg(feature = "bionic-dynamic-runtime")]
    pub fn linux_executable(&self, address: usize) -> bool {
        let page = address & !(PAGE_SIZE - 1);
        self.mappings
            .pages
            .iter()
            .any(|p| p.virtual_address == page && p.access == UserPageAccess::ReadExecute)
            || self
                .linux
                .layout
                .region_at(page as u64)
                .is_some_and(|r| r.protection == Protection::Jit)
            || self.linux.access(page) == Some(UserPageAccess::ReadExecute)
    }
    #[cfg(feature = "bionic-dynamic-runtime")]
    pub fn linux_mmap_file(
        &mut self,
        args: [u64; 6],
        node: bndroid_kernel::linux_fs::Node<'static>,
    ) -> Result<u64, i64> {
        let bytes = node.data;
        if args[5] > i64::MAX as u64 {
            return Err(EINVAL);
        }
        let shared = cfg!(feature = "art-runtime") && args[3] & 3 == 1;
        if args[3] & 0x20 != 0
            || (args[3] & 3 != 2 && !shared)
            || !args[5].is_multiple_of(PAGE_SIZE as u64)
        {
            return Err(EINVAL);
        }
        if shared && args[2] & 2 != 0 {
            return Err(EACCES);
        }
        let length = linux_vm::rounded_length(args[1])?;
        let available = (bytes.len() as u64).saturating_sub(args[5]);
        // Linux permits overmapping EOF. Keep complete pages beyond the file
        // absent, including on later mprotect, instead of exposing zero pages.
        // Access is contained as a user fault until SIGBUS delivery exists.
        let change = self.linux.layout.map_with_backing(
            args[0],
            args[1],
            args[2],
            args[3] | 0x20,
            args[5],
            Some(linux_vm::FileBacking {
                available,
                offset: args[5],
                path: node.path,
                inode: node.inode,
                memory: false,
                may_write: false,
                may_execute: node.mode & 0o111 != 0,
            }),
        )?;
        #[cfg(feature = "apk-runtime")]
        let change = {
            let mut plan = change;
            plan.defer_file(bytes, args[3]);
            plan
        };
        let start = change.start;
        let count = length.min(available) as usize;
        self.linux.apply(
            &self.level_1,
            self.asid(),
            change,
            Some(Source::File(
                &bytes[(args[5] as usize).min(bytes.len())
                    ..(args[5] as usize).min(bytes.len()) + count],
            )),
        )?;
        Ok(start)
    }

    pub fn linux_mmap(&mut self, args: [u64; 6]) -> Result<u64, i64> {
        self.linux.map(&self.level_1, self.asid(), args)
    }
    #[cfg(feature = "apk-runtime")]
    pub fn linux_fault_details(&self, address: u64, pc: u64) {
        let memory = linux_memory_snapshot();
        let page = address as usize & !(PAGE_SIZE - 1);
        let region = self.linux.layout.region_at(address);
        let code = self.linux.layout.region_at(pc);
        crate::kprintln!(
            "APK_FAULT_MAPPING address={:#x} access={:?} resident={} file={} pc_file={} pc_offset={:#x} pages={} peak={} tables={} regions={} heap_free={}",
            address,
            region.map(|r| r.protection),
            self.linux.resident(page).is_some() as u8,
            region.and_then(|r| r.file).map_or("anonymous", |f| f.path),
            code.and_then(|r| r.file).map_or("anonymous", |f| f.path),
            code.and_then(|r| r.file.map(|f| f.offset + pc - r.file_origin))
                .unwrap_or(0),
            memory.pages,
            memory.peak_pages,
            self.linux.tables.len(),
            self.linux.layout.regions.len(),
            crate::kernel_heap::stats().map_or(0, |s| s.free_bytes)
        );
    }
    #[cfg(any(feature = "linux-syscall-trace", feature = "apk-runtime"))]
    pub fn linux_mapping_usage(&self) -> (usize, usize, usize) {
        (
            self.linux.pages.len(),
            self.linux.tables.len(),
            self.linux.layout.regions.len(),
        )
    }
    pub fn linux_munmap(&mut self, address: u64, length: u64) -> Result<u64, i64> {
        self.linux
            .unmap(&self.level_1, self.asid(), address, length)
    }
    pub fn linux_mprotect(
        &mut self,
        address: u64,
        length: u64,
        protection: u64,
    ) -> Result<u64, i64> {
        if address >= linux_vm::ARENA_START || linux_vm::is_arena_address(address) {
            return self
                .linux
                .protect(&self.level_1, self.asid(), address, length, protection);
        }
        // Bionic protects RELRO and temporarily unlocks its mutable globals.
        // ART also installs a real inaccessible guard inside its initial stack.
        // Only originally writable pages can change; code/rodata stay immutable.
        if !(matches!(protection, 1 | 3) || cfg!(feature = "art-runtime") && protection == 0)
            || !address.is_multiple_of(PAGE_SIZE as u64)
        {
            return Err(EACCES);
        }
        let size = linux_vm::rounded_length(length)?;
        let end = address.checked_add(size).ok_or(ENOMEM)?;
        for page in (address..end).step_by(PAGE_SIZE) {
            if !self
                .mappings
                .metadata
                .layout
                .vmas
                .iter()
                .flatten()
                .any(|vma| {
                    (vma.kind == UserVmaKind::Load
                        || cfg!(feature = "art-runtime") && vma.kind == UserVmaKind::Stack)
                        && vma.access == UserPageAccess::ReadWrite
                        && vma.start as u64 <= page
                        && page < vma.end as u64
                })
            {
                return Err(ENOMEM);
            }
        }
        let guard = PageTableGuard::acquire().map_err(|_| ENOMEM)?;
        for page in &self.mappings.pages {
            if address <= page.virtual_address as u64 && (page.virtual_address as u64) < end {
                let table =
                    user_level_3_table_mut(&self.user_level_3, page.virtual_address).unwrap();
                let leaf = unsafe {
                    (*table)
                        .0
                        .as_mut_ptr()
                        .add((page.virtual_address >> 12) & 511)
                };
                assert_eq!(
                    unsafe { ptr::read_volatile(leaf) },
                    user_leaf_descriptor(page).unwrap()
                );
                unsafe {
                    ptr::write_volatile(leaf, 0);
                }
            }
        }
        unsafe {
            invalidate_asid(self.asid());
        }
        for page in &mut self.mappings.pages {
            if address <= page.virtual_address as u64 && (page.virtual_address as u64) < end {
                page.access = match protection {
                    #[cfg(feature = "art-runtime")]
                    0 => UserPageAccess::NoAccess,
                    1 => UserPageAccess::ReadOnly,
                    _ => UserPageAccess::ReadWrite,
                };
                let table =
                    user_level_3_table_mut(&self.user_level_3, page.virtual_address).unwrap();
                unsafe {
                    ptr::write_volatile(
                        (*table)
                            .0
                            .as_mut_ptr()
                            .add((page.virtual_address >> 12) & 511),
                        user_leaf_descriptor(page).unwrap(),
                    );
                }
            }
        }
        unsafe {
            invalidate_asid(self.asid());
        }
        drop(guard);
        Ok(0)
    }
}
