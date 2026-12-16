//! Index resident metadata by L3 range. A low-address heap fault should
//! never move the metadata for the APKs and libraries mapped above it.
//! All fallible storage operations precede descriptor changes.
use super::{ENOMEM, LEVEL_2_BLOCK_SIZE, MAX_TABLES, PAGE_SIZE, Page, Protection};
use alloc::vec::Vec;
use core::ops::Range;

const SPAN: usize = LEVEL_2_BLOCK_SIZE;

#[derive(Default)]
pub(super) struct Resident {
    buckets: Vec<Bucket>,
    count: usize,
    peak: usize,
}

struct Bucket {
    key: usize,
    pages: Vec<Page>,
}

impl Bucket {
    fn range(&self, span: &Range<usize>) -> Range<usize> {
        let seek = |address| self.pages.partition_point(|p| p.address < address);
        seek(span.start)..seek(span.end)
    }
}

impl Resident {
    #[cfg(feature = "art-runtime")]
    pub fn peak(&self) -> usize {
        self.peak
    }
    pub fn len(&self) -> usize {
        self.count
    }

    fn lookup(&self, address: usize) -> Result<usize, usize> {
        self.buckets
            .binary_search_by_key(&(address / SPAN), |b| b.key)
    }

    fn overlapping(&self, span: &Range<usize>) -> Range<usize> {
        if span.is_empty() {
            return 0..0;
        }
        self.buckets.partition_point(|b| b.key < span.start / SPAN)
            ..self
                .buckets
                .partition_point(|b| b.key <= (span.end - 1) / SPAN)
    }

    pub fn get(&self, address: usize) -> Option<&Page> {
        let pages = &self.buckets[self.lookup(address).ok()?].pages;
        pages
            .binary_search_by_key(&address, |p| p.address)
            .ok()
            .map(|i| &pages[i])
    }

    #[cfg(feature = "art-runtime")]
    pub fn get_mut(&mut self, address: usize) -> Option<&mut Page> {
        let index = self.lookup(address).ok()?;
        let pages = &mut self.buckets[index].pages;
        let pos = pages.binary_search_by_key(&address, |p| p.address).ok()?;
        Some(&mut pages[pos])
    }

    pub fn iter(&self) -> impl Iterator<Item = &Page> {
        self.buckets.iter().flat_map(|b| &b.pages)
    }

    pub fn range(&self, span: Range<usize>) -> impl Iterator<Item = &Page> {
        self.buckets[self.overlapping(&span)]
            .iter()
            .flat_map(move |b| &b.pages[b.range(&span)])
    }

    pub fn count(&self, span: &Range<usize>) -> usize {
        self.buckets[self.overlapping(span)]
            .iter()
            .map(|b| b.range(span).len())
            .sum()
    }

    fn reserve(&mut self, address: usize, add: usize, replace: &Range<usize>) -> Result<(), i64> {
        let index = match self.lookup(address) {
            Ok(i) => i,
            Err(i) => {
                if self.buckets.len() >= MAX_TABLES {
                    return Err(ENOMEM);
                }
                self.buckets.try_reserve(1).map_err(|_| ENOMEM)?;
                self.buckets.insert(
                    i,
                    Bucket {
                        key: address / SPAN,
                        pages: Vec::new(),
                    },
                );
                i
            }
        };
        let bucket = &mut self.buckets[index];
        let extra = add.saturating_sub(bucket.range(replace).len());
        if bucket.pages.len() + extra > SPAN / PAGE_SIZE {
            return Err(ENOMEM);
        }
        bucket.pages.try_reserve(extra).map_err(|_| ENOMEM)
    }

    #[cfg(feature = "art-runtime")]
    pub fn reserve_fault(&mut self, address: usize, count: usize) -> Result<(), i64> {
        // A fault has a pre-existing translation table. At most one
        // bucket per L3 can ever be needed, even on allocation failure.
        self.reserve(address, count, &(0..0))
    }

    pub fn reserve_map(&mut self, pages: &[Page], replace: &Range<usize>) -> Result<(), i64> {
        for part in pages.chunk_by(|a, b| a.address / SPAN == b.address / SPAN) {
            if let Err(error) = self.reserve(part[0].address, part.len(), replace) {
                self.trim();
                return Err(error);
            }
        }
        Ok(())
    }

    pub fn insert(&mut self, page: Page) {
        let bucket = self.lookup(page.address).expect("reserved resident bucket");
        let pages = &mut self.buckets[bucket].pages;
        let position = pages
            .binary_search_by_key(&page.address, |p| p.address)
            .expect_err("duplicate page");
        assert!(pages.len() < pages.capacity());
        pages.insert(position, page);
        self.count += 1;
        self.peak = self.peak.max(self.count);
    }

    pub fn protect(&mut self, span: Range<usize>, protection: Protection) {
        let active = self.overlapping(&span);
        for b in &mut self.buckets[active] {
            let range = b.range(&span);
            for page in &mut b.pages[range] {
                page.protection = protection;
            }
        }
    }

    // Drain into a pre-reserved vector so frame reclamation takes place
    // after TLB invalidation and outside the page-table critical section.
    pub fn remove(&mut self, span: Range<usize>, removed: &mut Vec<Page>) {
        let active = self.overlapping(&span);
        for b in &mut self.buckets[active] {
            let range = b.range(&span);
            self.count -= range.len();
            removed.extend(b.pages.drain(range));
        }
    }

    #[cfg(feature = "art-runtime")]
    pub fn discard(&mut self, span: Range<usize>) -> usize {
        let before = self.count;
        let active = self.overlapping(&span);
        for b in &mut self.buckets[active] {
            let range = b.range(&span);
            self.count -= range.len();
            drop(b.pages.drain(range));
        }
        self.trim();
        before - self.count
    }

    pub fn trim(&mut self) {
        self.buckets.retain(|b| !b.pages.is_empty());
    }
}
