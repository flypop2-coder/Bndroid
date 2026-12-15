use super::walk::Event;
use super::{
    Fdt, FdtError, MAX_RESERVED_REGIONS, MemoryRegion, ReservedRegions, dt_string_equals,
    is_memory_node_name, memory_region_from_u64,
};
use crate::PAGE_SIZE;
use core::ops::Range;

const INVALID: FdtError = FdtError::InvalidMemoryLayout;

pub struct PhysicalMemory {
    pub banks: ReservedRegions,
    pub fixed: ReservedRegions,
    pub pools: usize,
    pub pool_bytes: usize,
}

pub struct BootMemory {
    pub span: MemoryRegion,
    pub reserved: ReservedRegions,
    unmapped: ReservedRegions,
    initrd: Option<MemoryRegion>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MapCoverage {
    None,
    Partial,
    Full,
}

impl BootMemory {
    pub fn initrd(&self) -> Option<MemoryRegion> {
        self.initrd
    }

    // Holes and no-map regions are rounded out to full pages. Partial
    // coverage requires a finer translation table, even inside a large bank.
    pub fn coverage(&self, start: usize, size: usize) -> MapCoverage {
        let Some(end) = start.checked_add(size) else {
            return MapCoverage::None;
        };
        if size == 0 || start >= self.span.end() || end <= self.span.start {
            return MapCoverage::None;
        }
        let mut partial = start < self.span.start || end > self.span.end();
        for region in &self.unmapped {
            if start >= region.start && end <= region.end() {
                return MapCoverage::None;
            }
            partial |= start < region.end() && end > region.start;
        }
        if !partial {
            MapCoverage::Full
        } else if size <= PAGE_SIZE {
            MapCoverage::None
        } else {
            MapCoverage::Partial
        }
    }
}

fn word(bytes: &[u8]) -> Result<usize, FdtError> {
    let n = match bytes.len() {
        4 => u32::from_be_bytes(bytes.try_into().unwrap()) as u64,
        8 => u64::from_be_bytes(bytes.try_into().unwrap()),
        _ => return Err(FdtError::UnsupportedCells),
    };
    usize::try_from(n).map_err(|_| FdtError::AddressTooLarge)
}

#[derive(Clone, Copy, Default)]
struct Cells {
    address: Option<usize>,
    size: Option<usize>,
}

impl Cells {
    fn property(&mut self, key: &[u8], data: &[u8]) -> Result<(), FdtError> {
        let field = match key {
            b"#address-cells" => &mut self.address,
            b"#size-cells" => &mut self.size,
            _ => return Ok(()),
        };
        let count = word(data)?;
        if data.len() != 4 || !matches!(count, 1 | 2) || field.replace(count * 4).is_some() {
            return Err(FdtError::UnsupportedCells);
        }
        Ok(())
    }

    fn widths(self) -> (usize, usize) {
        (self.address.unwrap_or(8), self.size.unwrap_or(4))
    }

    fn size(self, data: &[u8]) -> Result<usize, FdtError> {
        if data.len() != self.widths().1 {
            return Err(FdtError::UnsupportedCells);
        }
        word(data)
    }

    fn regions(
        self,
        data: &[u8],
        mut apply: impl FnMut(MemoryRegion) -> Result<(), FdtError>,
    ) -> Result<(), FdtError> {
        let (addr, len) = self.widths();
        let tuple = addr + len;
        if data.is_empty() || !data.len().is_multiple_of(tuple) {
            return Err(FdtError::UnsupportedCells);
        }
        if data.len() / tuple > MAX_RESERVED_REGIONS {
            return Err(FdtError::TooManyReservedRegions);
        }
        for chunk in data.chunks_exact(tuple) {
            let (a, n) = chunk.split_at(addr);
            let region = memory_region_from_u64(word(a)? as u64, word(n)? as u64)?;
            if addr == 4 && region.end() as u64 > 1 << 32 {
                return Err(FdtError::AddressTooLarge);
            }
            apply(region)?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Node<'a> {
    status: Option<&'a [u8]>,
    reg: Option<&'a [u8]>,
    size: Option<&'a [u8]>,
    alignment: Option<&'a [u8]>,
    ranges: Option<&'a [u8]>,
    no_map: bool,
    reusable: bool,
}

impl<'a> Node<'a> {
    fn property(&mut self, key: &[u8], data: &'a [u8]) -> Result<(), FdtError> {
        let duplicate = match key {
            b"status" => self.status.replace(data).is_some(),
            b"reg" => self.reg.replace(data).is_some(),
            b"size" => self.size.replace(data).is_some(),
            b"alignment" => self.alignment.replace(data).is_some(),
            b"alloc-ranges" => self.ranges.replace(data).is_some(),
            b"no-map" => !data.is_empty() || core::mem::replace(&mut self.no_map, true),
            b"reusable" => !data.is_empty() || core::mem::replace(&mut self.reusable, true),
            _ => false,
        };
        if duplicate { Err(INVALID) } else { Ok(()) }
    }

    fn enabled(&self) -> bool {
        self.status
            .is_none_or(|s| dt_string_equals(s, b"ok") || dt_string_equals(s, b"okay"))
    }
}

#[derive(Clone, Copy)]
struct Pool<'a> {
    size: usize,
    alignment: usize,
    ranges: Option<&'a [u8]>,
    no_map: bool,
}

impl Pool<'_> {
    const EMPTY: Self = Self {
        size: 0,
        alignment: 0,
        ranges: None,
        no_map: false,
    };

    fn place(
        self,
        cells: Cells,
        banks: &ReservedRegions,
        reserved: &ReservedRegions,
        kernel: MemoryRegion,
    ) -> Result<MemoryRegion, FdtError> {
        let mut best = None;
        let mut search = |allowed: MemoryRegion| {
            if allowed.size == 0 {
                return Err(INVALID);
            }
            for bank in banks {
                let lo = allowed.start.max(bank.start);
                let mut hi = allowed.end().min(bank.end());
                while let Some(candidate) = hi.checked_sub(self.size) {
                    let start = candidate & !(self.alignment - 1);
                    if start < lo || best.is_some_and(|previous| start <= previous) {
                        break;
                    }
                    let overlap = reserved
                        .iter()
                        .chain(core::iter::once(&kernel))
                        .filter(|r| start < r.end() && start + self.size > r.start)
                        .map(|r| r.start)
                        .min();
                    match overlap {
                        Some(bound) => hi = bound,
                        None => {
                            best = Some(start);
                            break;
                        }
                    }
                }
            }
            Ok(())
        };
        if let Some(ranges) = self.ranges {
            cells.regions(ranges, search)?;
        } else {
            search(MemoryRegion {
                start: 0,
                size: usize::MAX,
            })?;
        }
        Ok(MemoryRegion {
            start: best.ok_or(FdtError::ReservationUnavailable)?,
            size: self.size,
        })
    }
}

struct Inventory<'a> {
    banks: ReservedRegions,
    reserved: ReservedRegions,
    no_map: ReservedRegions,
    pools: [Pool<'a>; MAX_RESERVED_REGIONS],
    count: usize,
    cells: Cells,
    initrd: [Option<usize>; 2],
}

impl<'a> Inventory<'a> {
    fn reserve(&mut self, region: MemoryRegion, no_map: bool) -> Result<(), FdtError> {
        self.reserved.push(region)?;
        if no_map {
            self.no_map.push(region)?;
        }
        Ok(())
    }

    fn child(&mut self, node: &Node<'a>) -> Result<(), FdtError> {
        if !node.enabled() {
            return Ok(());
        }
        if node.no_map && node.reusable {
            return Err(INVALID);
        }
        if let Some(reg) = node.reg {
            return self
                .cells
                .regions(reg, |region| self.reserve(region, node.no_map));
        }
        let Some(size) = node.size else {
            // Nodes describing an IOMMU address only have no physical allocation.
            if node.no_map || node.alignment.is_some() || node.ranges.is_some() || node.reusable {
                return Err(INVALID);
            }
            return Ok(());
        };
        let size = self.cells.size(size)?;
        let alignment = node
            .alignment
            .map(|b| self.cells.size(b))
            .transpose()?
            .unwrap_or(PAGE_SIZE);
        if size == 0 || !alignment.is_power_of_two() {
            return Err(INVALID);
        }
        let pool = self
            .pools
            .get_mut(self.count)
            .ok_or(FdtError::TooManyReservedRegions)?;
        *pool = Pool {
            size: size
                .checked_next_multiple_of(PAGE_SIZE)
                .ok_or(FdtError::AddressTooLarge)?,
            alignment: alignment.max(PAGE_SIZE),
            ranges: node.ranges,
            no_map: node.no_map,
        };
        self.count += 1;
        Ok(())
    }

    fn sort_banks(&mut self) -> Result<(), FdtError> {
        let banks = &mut self.banks;
        banks.regions[..banks.len].sort_unstable_by_key(|bank| bank.start);
        let mut count = 0;
        for i in 0..banks.len {
            let next = banks.regions[i];
            if count > 0 {
                let prev = &mut banks.regions[count - 1];
                if next.start < prev.end() {
                    return Err(INVALID);
                }
                if next.start == prev.end() {
                    prev.size += next.size;
                    continue;
                }
            }
            banks.regions[count] = next;
            count += 1;
        }
        banks.len = count;
        Ok(())
    }
}

impl Fdt<'_> {
    fn inventory(&self) -> Result<Inventory<'_>, FdtError> {
        let mut inv = Inventory {
            banks: ReservedRegions::new(),
            reserved: ReservedRegions::new(),
            no_map: ReservedRegions::new(),
            pools: [Pool::EMPTY; MAX_RESERVED_REGIONS],
            count: 0,
            cells: Cells::default(),
            initrd: [None; 2],
        };
        self.header_reservations(&mut inv.reserved)?;
        let mut branch: &[u8] = b"";
        let mut parent = Node::default();
        let mut child = Node::default();
        let mut reserved_cells = Cells::default();
        let (mut reserved, mut ranges) = (false, false);
        self.walk(|depth, event| {
            match (depth, event) {
                (0, Event::Property(key, bytes)) => inv.cells.property(key, bytes)?,
                (1, Event::Begin(name)) => {
                    branch = name;
                    parent = Node::default();
                    if name == b"reserved-memory" && core::mem::replace(&mut reserved, true) {
                        return Err(INVALID);
                    }
                }
                (1, Event::Property(key, bytes)) if branch == b"reserved-memory" => match key {
                    b"ranges" if !bytes.is_empty() || core::mem::replace(&mut ranges, true) => {
                        return Err(INVALID);
                    }
                    b"status" => parent.property(key, bytes)?,
                    _ => reserved_cells.property(key, bytes)?,
                },
                (1, Event::Property(key, bytes)) if branch == b"chosen" => {
                    if matches!(key, b"linux,initrd-start" | b"linux,initrd-end") {
                        let slot = usize::from(key == b"linux,initrd-end");
                        if inv.initrd[slot].replace(word(bytes)?).is_some() {
                            return Err(INVALID);
                        }
                    }
                }
                (1, Event::Property(key, bytes)) if is_memory_node_name(branch) => {
                    parent.property(key, bytes)?;
                }
                (1, Event::End) if is_memory_node_name(branch) && parent.enabled() => {
                    inv.cells
                        .regions(parent.reg.ok_or(FdtError::MissingMemory)?, |r| {
                            inv.banks.push(r)
                        })?;
                }
                (2, event) if branch == b"reserved-memory" && parent.enabled() => match event {
                    Event::Begin(_) => child = Node::default(),
                    Event::Property(key, bytes) => child.property(key, bytes)?,
                    Event::End => inv.child(&child)?,
                },
                _ => {}
            }
            Ok(())
        })?;
        // Reserved memory is expressed in physical addresses, with no bus
        // translation. Never use a child decoded with different cell widths.
        if reserved && (!ranges || inv.cells.widths() != reserved_cells.widths()) {
            return Err(INVALID);
        }
        inv.sort_banks()?;
        Ok(inv)
    }

    pub fn physical_memory(&self) -> Result<PhysicalMemory, FdtError> {
        let inv = self.inventory()?;
        let pool_bytes = inv.pools[..inv.count]
            .iter()
            .try_fold(0usize, |sum, pool| {
                sum.checked_add(pool.size).ok_or(FdtError::AddressTooLarge)
            })?;
        Ok(PhysicalMemory {
            banks: inv.banks,
            fixed: inv.reserved,
            pools: inv.count,
            pool_bytes,
        })
    }

    pub fn memory_region(&self) -> Result<MemoryRegion, FdtError> {
        self.inventory()?
            .banks
            .as_slice()
            .first()
            .copied()
            .ok_or(FdtError::MissingMemory)
    }

    pub fn reserved_regions(&self) -> Result<ReservedRegions, FdtError> {
        let inv = self.inventory()?;
        if inv.count != 0 {
            return Err(FdtError::DynamicReservedMemoryUnsupported);
        }
        Ok(inv.reserved)
    }

    pub fn boot_memory(
        &self,
        window: Range<usize>,
        image: Range<usize>,
    ) -> Result<BootMemory, FdtError> {
        let mut inv = self.inventory()?;
        let mut span = None::<MemoryRegion>;
        let mut contains_kernel = false;
        for bank in &inv.banks {
            let start = bank.start.max(window.start);
            let end = bank.end().min(window.end);
            if start >= end {
                continue;
            }
            contains_kernel |= image.start >= start && image.end <= end;
            if let Some(prev) = &mut span {
                inv.reserved.push_range(prev.end()..start)?;
                inv.no_map.push_range(prev.end()..start)?;
                prev.size = end - prev.start;
            } else {
                span = Some(MemoryRegion {
                    start,
                    size: end - start,
                });
            }
        }
        let span = span.ok_or(FdtError::MissingMemory)?;
        if !contains_kernel || image.is_empty() {
            return Err(INVALID);
        }
        let kernel = MemoryRegion {
            start: image.start,
            size: image.len(),
        };
        let dtb = self.range();
        inv.reserved.push_range(dtb.clone())?;
        let initrd = match inv.initrd {
            [None, None] | [Some(0), Some(0)] => None,
            [Some(start), Some(end)] if start < end && (start >= dtb.end || end <= dtb.start) => {
                let base = start & !(PAGE_SIZE - 1);
                let limit = end.checked_next_multiple_of(PAGE_SIZE).ok_or(INVALID)?;
                if base < span.start
                    || limit > span.end()
                    || inv.no_map.iter().any(|r| r.start < limit && base < r.end())
                {
                    return Err(INVALID);
                }
                inv.reserved.push_range(base..limit)?;
                Some(MemoryRegion {
                    start,
                    size: end - start,
                })
            }
            _ => return Err(INVALID),
        };
        if inv
            .reserved
            .iter()
            .any(|r| r.start < image.end && image.start < r.end())
            || inv
                .no_map
                .iter()
                .any(|r| r.start < dtb.end && dtb.start < r.end())
        {
            return Err(INVALID);
        }

        // Allocate after collecting *all* static reservations, independently
        // of device-tree order. Prefer constrained, aligned pools first.
        inv.pools[..inv.count].sort_unstable_by_key(|r| {
            (
                r.ranges.is_none(),
                core::cmp::Reverse((r.alignment, r.size)),
            )
        });
        for i in 0..inv.count {
            let pool = inv.pools[i];
            let region = pool.place(inv.cells, &inv.banks, &inv.reserved, kernel)?;
            inv.reserve(region, pool.no_map)?;
        }
        Ok(BootMemory {
            span,
            reserved: inv.reserved,
            unmapped: inv.no_map,
            initrd,
        })
    }
}
