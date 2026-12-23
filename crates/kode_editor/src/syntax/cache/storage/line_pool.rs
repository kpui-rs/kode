// @author kongweiguang

//! Page-grouped syntax line storage with incremental budget and LRU accounting.

use super::{CachedLine, LINE_PAGE_LINES};
use std::collections::{BTreeMap, BTreeSet};
use std::mem::size_of;

#[derive(Debug)]
struct CacheEntry {
    line: u64,
    value: CachedLine,
    payload_bytes: usize,
}

#[derive(Debug)]
struct CachedPage {
    last_used: u64,
    bytes: usize,
    entries: Vec<CacheEntry>,
}

impl CachedPage {
    /// Reserves one page's line slots once so inserts never trigger per-line growth.
    fn new(last_used: u64) -> Option<Self> {
        let mut entries = Vec::new();
        if entries.try_reserve_exact(LINE_PAGE_LINES as usize).is_err() {
            return None;
        }
        let bytes = super::PAGE_HEADER_CHARGE
            .saturating_add(entries.capacity().saturating_mul(size_of::<CacheEntry>()));
        Some(Self {
            last_used,
            bytes,
            entries,
        })
    }
}

/// Sorted line records grouped into bounded 64-line pages with a direct LRU index.
#[derive(Debug, Default)]
pub(in crate::syntax::cache) struct SparseLinePool {
    pages: BTreeMap<u64, CachedPage>,
    lru: BTreeSet<(u64, u64)>,
    total_bytes: usize,
    line_count: usize,
    budget: usize,
}

impl SparseLinePool {
    /// Creates an empty pool without allocating page slots.
    pub(in crate::syntax::cache) const fn new() -> Self {
        Self {
            pages: BTreeMap::new(),
            lru: BTreeSet::new(),
            total_bytes: 0,
            line_count: 0,
            budget: 0,
        }
    }

    /// Returns one cached line through a page lookup and a bounded local binary search.
    pub(in crate::syntax::cache) fn get(&self, line: u64) -> Option<&CachedLine> {
        let page = self.pages.get(&(line / LINE_PAGE_LINES))?;
        let index = page
            .entries
            .binary_search_by_key(&line, |entry| entry.line)
            .ok()?;
        page.entries.get(index).map(|entry| &entry.value)
    }

    /// Returns mutable payload for revision stamps and in-place span rebasing.
    pub(in crate::syntax::cache) fn get_mut(&mut self, line: u64) -> Option<&mut CachedLine> {
        let page = self.pages.get_mut(&(line / LINE_PAGE_LINES))?;
        let index = page
            .entries
            .binary_search_by_key(&line, |entry| entry.line)
            .ok()?;
        page.entries.get_mut(index).map(|entry| &mut entry.value)
    }

    /// Reconciles a line's nested capacities after an in-place edit changed its span vectors.
    pub(in crate::syntax::cache) fn refresh_line_bytes(&mut self, line: u64) {
        let page_id = line / LINE_PAGE_LINES;
        let Some(page) = self.pages.get_mut(&page_id) else {
            return;
        };
        let Ok(index) = page.entries.binary_search_by_key(&line, |entry| entry.line) else {
            return;
        };
        let entry = &mut page.entries[index];
        let previous = entry.payload_bytes;
        let current = entry.value.dynamic_bytes();
        entry.payload_bytes = current;
        page.bytes = page.bytes.saturating_sub(previous).saturating_add(current);
        self.total_bytes = self
            .total_bytes
            .saturating_sub(previous)
            .saturating_add(current);
    }

    /// Inserts one line after evicting least-recently-used pages until its charge fits.
    pub(in crate::syntax::cache) fn insert(
        &mut self,
        line: u64,
        value: CachedLine,
        stamp: u64,
        budget: usize,
    ) -> bool {
        let payload_bytes = value.dynamic_bytes();
        if payload_bytes.saturating_add(size_of::<CacheEntry>()) > budget {
            return false;
        }
        self.budget = budget;
        let _ = self.take(line);
        let page_id = line / LINE_PAGE_LINES;
        let mut new_page = None;
        if !self.pages.contains_key(&page_id) {
            new_page = CachedPage::new(stamp);
            if new_page.is_none() {
                return false;
            }
        }
        loop {
            let page_charge = self.pages.get(&page_id).map_or_else(
                || new_page.as_ref().map_or(usize::MAX, |page| page.bytes),
                |_| 0,
            );
            let needed = page_charge.saturating_add(payload_bytes);
            if self.total_bytes.saturating_add(needed) <= budget {
                break;
            }
            if !self.evict_oldest_page() {
                return false;
            }
            if !self.pages.contains_key(&page_id) && new_page.is_none() {
                new_page = CachedPage::new(stamp);
                if new_page.is_none() {
                    return false;
                }
            }
        }
        if let Some(mut page) = new_page {
            page.entries.push(CacheEntry {
                line,
                value,
                payload_bytes,
            });
            page.bytes = page.bytes.saturating_add(payload_bytes);
            self.total_bytes = self.total_bytes.saturating_add(page.bytes);
            self.line_count = self.line_count.saturating_add(1);
            self.lru.insert((stamp, page_id));
            self.pages.insert(page_id, page);
            return self.total_bytes <= budget;
        }
        let Some(page) = self.pages.get_mut(&page_id) else {
            return false;
        };
        let index = page
            .entries
            .binary_search_by_key(&line, |entry| entry.line)
            .unwrap_or_else(|index| index);
        page.entries.insert(
            index,
            CacheEntry {
                line,
                value,
                payload_bytes,
            },
        );
        page.bytes = page.bytes.saturating_add(payload_bytes);
        self.total_bytes = self.total_bytes.saturating_add(payload_bytes);
        self.line_count = self.line_count.saturating_add(1);
        self.lru.remove(&(page.last_used, page_id));
        page.last_used = stamp;
        self.lru.insert((stamp, page_id));
        self.total_bytes <= budget
    }

    /// Removes one line and transfers its owned span buffers to the caller.
    pub(in crate::syntax::cache) fn take(&mut self, line: u64) -> Option<CachedLine> {
        let page_id = line / LINE_PAGE_LINES;
        let page = self.pages.get_mut(&page_id)?;
        let index = page
            .entries
            .binary_search_by_key(&line, |entry| entry.line)
            .ok()?;
        let entry = page.entries.remove(index);
        page.bytes = page.bytes.saturating_sub(entry.payload_bytes);
        self.total_bytes = self.total_bytes.saturating_sub(entry.payload_bytes);
        self.line_count = self.line_count.saturating_sub(1);
        if page.entries.is_empty()
            && let Some(removed) = self.pages.remove(&page_id)
        {
            self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            self.lru.remove(&(removed.last_used, page_id));
        }
        Some(entry.value)
    }

    /// Stamps retained lines from a convergence boundary through the ordered page range.
    pub(in crate::syntax::cache) fn stamp_from(
        &mut self,
        line: u64,
        revision: kode_buffer::DocumentRevision,
    ) {
        let first_page = line / LINE_PAGE_LINES;
        for (_, page) in self.pages.range_mut(first_page..) {
            for entry in &mut page.entries {
                if entry.line >= line {
                    entry.value.stamp_revision(revision);
                }
            }
        }
    }

    /// Shifts line identities and byte bases after a completed line-map splice.
    pub(in crate::syntax::cache) fn apply_splice(
        &mut self,
        old_start: u64,
        old_end: u64,
        inserted_lines: u64,
        byte_start: kode_buffer::ByteOffset,
        byte_end: kode_buffer::ByteOffset,
        inserted_bytes: u64,
    ) {
        let removed_lines = old_end.saturating_sub(old_start);
        let line_delta = i128::from(inserted_lines) - i128::from(removed_lines);
        let byte_delta =
            i128::from(inserted_bytes) - i128::from(byte_end.0.saturating_sub(byte_start.0));
        let budget = self.budget;
        let old_pages = std::mem::take(&mut self.pages);
        self.lru.clear();
        self.total_bytes = 0;
        self.line_count = 0;
        for (_, page) in old_pages {
            for mut entry in page.entries {
                if (old_start..old_end).contains(&entry.line) {
                    continue;
                }
                if entry.line >= old_end {
                    entry.line = super::shift_u64(entry.line, line_delta);
                    if let Ok(delta) = i64::try_from(byte_delta) {
                        entry.value.shift_base(delta);
                    }
                }
                let _ = self.insert(entry.line, entry.value, page.last_used, budget);
            }
        }
    }

    /// Moves one complete page while preserving line payload allocations and applying its new stamp.
    pub(in crate::syntax::cache) fn move_page_to(
        &mut self,
        page_id: u64,
        target: &mut Self,
        stamp: u64,
        budget: usize,
    ) {
        let Some(page) = self.remove_page(page_id) else {
            return;
        };
        for entry in page.entries {
            let _ = target.insert(entry.line, entry.value, stamp, budget);
        }
    }

    /// Returns cached line numbers in ascending order without constructing a dense line map.
    pub(in crate::syntax::cache) fn line_numbers(&self) -> impl Iterator<Item = u64> + '_ {
        self.pages
            .values()
            .flat_map(|page| page.entries.iter().map(|entry| entry.line))
    }

    /// Returns page identifiers in ascending order for viewport routing.
    pub(in crate::syntax::cache) fn page_ids(&self) -> Vec<u64> {
        self.pages.keys().copied().collect()
    }

    /// Returns the incrementally maintained charged allocation total.
    pub(in crate::syntax::cache) const fn bytes(&self) -> usize {
        self.total_bytes
    }

    /// Returns the page count without scanning cached lines.
    pub(in crate::syntax::cache) fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Returns the line count without scanning cached pages.
    pub(in crate::syntax::cache) const fn line_count(&self) -> usize {
        self.line_count
    }

    /// Drops all page payloads and resets the pool's accounting.
    pub(in crate::syntax::cache) fn clear(&mut self) {
        self.pages.clear();
        self.lru.clear();
        self.total_bytes = 0;
        self.line_count = 0;
        self.budget = 0;
    }

    /// Removes an empty or populated page from the pool and returns its owned allocation.
    fn remove_page(&mut self, page_id: u64) -> Option<CachedPage> {
        let page = self.pages.remove(&page_id)?;
        self.lru.remove(&(page.last_used, page_id));
        self.total_bytes = self.total_bytes.saturating_sub(page.bytes);
        self.line_count = self.line_count.saturating_sub(page.entries.len());
        Some(page)
    }

    /// Evicts the oldest page directly through the ordered LRU index.
    fn evict_oldest_page(&mut self) -> bool {
        let Some((stamp, page_id)) = self.lru.first().copied() else {
            return false;
        };
        let Some(page) = self.pages.remove(&page_id) else {
            self.lru.remove(&(stamp, page_id));
            return false;
        };
        self.lru.remove(&(page.last_used, page_id));
        self.total_bytes = self.total_bytes.saturating_sub(page.bytes);
        self.line_count = self.line_count.saturating_sub(page.entries.len());
        true
    }
}
