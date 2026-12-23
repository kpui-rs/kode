// @author kongweiguang

//! Page-grouped checkpoints with bounded growth and lazy suffix byte shifts.

use super::{
    CHECKPOINT_BUDGET, CHECKPOINT_PAGE_LINES, CachedLine, shift_offset, shift_offset_by, shift_u64,
};
use crate::LexerState;
use kode_buffer::{ByteOffset, DocumentRevision};
use std::collections::BTreeMap;
use std::mem::size_of;

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::syntax::cache) struct Checkpoint {
    pub(in crate::syntax::cache) line: u64,
    pub(in crate::syntax::cache) line_base: ByteOffset,
    pub(in crate::syntax::cache) source_len: u64,
    pub(in crate::syntax::cache) source_hash: u64,
    pub(in crate::syntax::cache) state_in: LexerState,
    pub(in crate::syntax::cache) state_out: LexerState,
    pub(in crate::syntax::cache) syntax_generation: u64,
    pub(in crate::syntax::cache) revision: DocumentRevision,
    pub(in crate::syntax::cache) lookahead_base: ByteOffset,
    pub(in crate::syntax::cache) lookahead_len: u64,
    pub(in crate::syntax::cache) lookahead_hash: u64,
    pub(in crate::syntax::cache) lookahead_state_in: LexerState,
    pub(in crate::syntax::cache) lookahead_valid: bool,
}

#[derive(Debug)]
struct CheckpointPage {
    bytes: usize,
    byte_shift: i128,
    entries: Vec<Checkpoint>,
}

impl CheckpointPage {
    /// Reserves one sparse checkpoint group to avoid single-item capacity growth.
    fn new() -> Option<Self> {
        let mut entries = Vec::new();
        if entries
            .try_reserve_exact((CHECKPOINT_PAGE_LINES / 64) as usize)
            .is_err()
        {
            return None;
        }
        let bytes = super::CHECKPOINT_PAGE_HEADER_CHARGE
            .saturating_add(entries.capacity().saturating_mul(size_of::<Checkpoint>()));
        Some(Self {
            bytes,
            byte_shift: 0,
            entries,
        })
    }
}

/// Sparse checkpoints stored in 4,096-line groups under an independent 2-MiB cap.
#[derive(Debug, Default)]
pub(in crate::syntax::cache) struct CheckpointPool {
    pages: BTreeMap<u64, CheckpointPage>,
    total_bytes: usize,
}

impl CheckpointPool {
    /// Creates an empty checkpoint pool without reserving from document size.
    pub(in crate::syntax::cache) const fn new() -> Self {
        Self {
            pages: BTreeMap::new(),
            total_bytes: 0,
        }
    }

    /// Records one sample with amortized page capacity and evicts the oldest samples by budget.
    pub(in crate::syntax::cache) fn push(&mut self, checkpoint: Checkpoint) {
        let page_id = checkpoint.line / CHECKPOINT_PAGE_LINES;
        let mut page_growth = 0_usize;
        let is_new_page = !self.pages.contains_key(&page_id);
        if is_new_page {
            let Some(mut page) = CheckpointPage::new() else {
                return;
            };
            page.entries.push(checkpoint);
            page_growth = page.bytes;
            self.pages.insert(page_id, page);
        } else if let Some(page) = self.pages.get_mut(&page_id) {
            materialize_page(page);
            match page
                .entries
                .binary_search_by_key(&checkpoint.line, |entry| entry.line)
            {
                Ok(index) => {
                    page.entries[index] = checkpoint;
                    return;
                }
                Err(index) => {
                    let old_bytes = page.bytes;
                    if page.entries.len() == page.entries.capacity()
                        && page.entries.try_reserve(1).is_err()
                    {
                        return;
                    }
                    page.entries.insert(index, checkpoint);
                    page.bytes = super::CHECKPOINT_PAGE_HEADER_CHARGE.saturating_add(
                        page.entries
                            .capacity()
                            .saturating_mul(size_of::<Checkpoint>()),
                    );
                    page_growth = page.bytes.saturating_sub(old_bytes);
                }
            }
        }
        self.total_bytes = self.total_bytes.saturating_add(page_growth);
        while self.total_bytes > CHECKPOINT_BUDGET {
            if !self.evict_oldest_checkpoint() {
                break;
            }
        }
    }

    /// Updates a sampled line's lookahead proof after its adjacent source line is tokenized.
    pub(in crate::syntax::cache) fn set_lookahead(&mut self, line: u64, next: &CachedLine) {
        let next_base = next
            .segments
            .first()
            .map_or(ByteOffset::ZERO, |segment| segment.line_base);
        self.set_lookahead_record(
            line,
            next_base,
            next.source_len,
            next.source_hash,
            next.state_in,
        );
    }

    /// Stores lookahead metadata after a line was published successfully.
    pub(in crate::syntax::cache) fn set_lookahead_record(
        &mut self,
        line: u64,
        next_base: ByteOffset,
        next_len: u64,
        next_hash: u64,
        next_state_in: LexerState,
    ) {
        let page_id = line / CHECKPOINT_PAGE_LINES;
        let Some(page) = self.pages.get_mut(&page_id) else {
            return;
        };
        materialize_page(page);
        if let Ok(index) = page.entries.binary_search_by_key(&line, |entry| entry.line)
            && let Some(checkpoint) = page.entries.get_mut(index)
        {
            checkpoint.lookahead_base = next_base;
            checkpoint.lookahead_len = next_len;
            checkpoint.lookahead_hash = next_hash;
            checkpoint.lookahead_state_in = next_state_in;
            checkpoint.lookahead_valid = true;
        }
    }

    /// Stamps verified checkpoints downstream of a convergence point.
    pub(in crate::syntax::cache) fn stamp_from(&mut self, line: u64, revision: DocumentRevision) {
        let first_page = line / CHECKPOINT_PAGE_LINES;
        for (_, page) in self.pages.range_mut(first_page..) {
            for checkpoint in &mut page.entries {
                if checkpoint.line >= line {
                    checkpoint.revision = revision;
                }
            }
        }
    }

    /// Returns an exact sampled checkpoint with its page's deferred byte shift applied.
    pub(in crate::syntax::cache) fn get(&self, line: u64) -> Option<Checkpoint> {
        let page = self.pages.get(&(line / CHECKPOINT_PAGE_LINES))?;
        let index = page
            .entries
            .binary_search_by_key(&line, |entry| entry.line)
            .ok()?;
        page.entries
            .get(index)
            .copied()
            .map(|checkpoint| adjusted_checkpoint(checkpoint, page.byte_shift))
    }

    /// Finds the nearest retained checkpoint at or before a requested physical line.
    pub(in crate::syntax::cache) fn before_or_at(&self, line: u64) -> Option<Checkpoint> {
        let page_id = line / CHECKPOINT_PAGE_LINES;
        if let Some(page) = self.pages.get(&page_id) {
            let index = page
                .entries
                .partition_point(|checkpoint| checkpoint.line <= line);
            if let Some(checkpoint) = index
                .checked_sub(1)
                .and_then(|index| page.entries.get(index))
                .copied()
            {
                return Some(adjusted_checkpoint(checkpoint, page.byte_shift));
            }
        }
        let (_, page) = self.pages.range(..page_id).next_back()?;
        page.entries
            .last()
            .copied()
            .map(|checkpoint| adjusted_checkpoint(checkpoint, page.byte_shift))
    }

    /// Shifts downstream page bases lazily and touches only the edit's boundary group.
    pub(in crate::syntax::cache) fn shift_bytes_after_line(&mut self, line: u64, delta: i64) {
        let page_id = line / CHECKPOINT_PAGE_LINES;
        if let Some(page) = self.pages.get_mut(&page_id) {
            materialize_page(page);
            for checkpoint in &mut page.entries {
                if checkpoint.line > line {
                    shift_offset(&mut checkpoint.line_base, delta);
                    if checkpoint.lookahead_valid {
                        shift_offset(&mut checkpoint.lookahead_base, delta);
                    }
                } else if checkpoint.line == line {
                    checkpoint.source_hash = 0;
                    checkpoint.lookahead_valid = false;
                }
            }
        }
        for (_, page) in self.pages.range_mut((page_id.saturating_add(1))..) {
            page.byte_shift = page.byte_shift.saturating_add(i128::from(delta));
        }
    }

    /// Reindexes retained checkpoints after a line-map splice and applies its byte delta.
    pub(in crate::syntax::cache) fn apply_splice(
        &mut self,
        old_start: u64,
        old_end: u64,
        inserted_lines: u64,
        byte_start: ByteOffset,
        byte_end: ByteOffset,
        inserted_bytes: u64,
    ) {
        let line_delta = i128::from(inserted_lines) - i128::from(old_end.saturating_sub(old_start));
        let byte_delta =
            i128::from(inserted_bytes) - i128::from(byte_end.0.saturating_sub(byte_start.0));
        let old_pages = std::mem::take(&mut self.pages);
        self.total_bytes = 0;
        for (_, mut page) in old_pages {
            materialize_page(&mut page);
            for mut checkpoint in page.entries {
                if (old_start..old_end).contains(&checkpoint.line) {
                    continue;
                }
                if checkpoint.line >= old_end {
                    checkpoint.line = shift_u64(checkpoint.line, line_delta);
                    shift_offset_by(&mut checkpoint.line_base, byte_delta);
                    shift_offset_by(&mut checkpoint.lookahead_base, byte_delta);
                }
                self.push(checkpoint);
            }
        }
    }

    /// Returns the incrementally maintained checkpoint allocation charge.
    pub(in crate::syntax::cache) const fn bytes(&self) -> usize {
        self.total_bytes
    }

    /// Drops all checkpoint groups and resets their accounting.
    pub(in crate::syntax::cache) fn clear(&mut self) {
        self.pages.clear();
        self.total_bytes = 0;
    }

    /// Removes the globally oldest checkpoint and releases an empty page allocation.
    fn evict_oldest_checkpoint(&mut self) -> bool {
        let Some((&page_id, is_empty)) = self
            .pages
            .first_key_value()
            .map(|(page_id, page)| (page_id, page.entries.is_empty()))
        else {
            return false;
        };
        if is_empty {
            let Some(removed) = self.pages.remove(&page_id) else {
                return false;
            };
            self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            return true;
        }
        let Some(page) = self.pages.get_mut(&page_id) else {
            return false;
        };
        page.entries.remove(0);
        if page.entries.is_empty()
            && let Some(removed) = self.pages.remove(&page_id)
        {
            self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        }
        true
    }
}

/// Applies a page's deferred offset to one checkpoint copy for read-only callers.
fn adjusted_checkpoint(mut checkpoint: Checkpoint, byte_shift: i128) -> Checkpoint {
    shift_offset_by(&mut checkpoint.line_base, byte_shift);
    if checkpoint.lookahead_valid {
        shift_offset_by(&mut checkpoint.lookahead_base, byte_shift);
    }
    checkpoint
}

/// Materializes a nonzero page delta before changing individual checkpoint records.
fn materialize_page(page: &mut CheckpointPage) {
    if page.byte_shift == 0 {
        return;
    }
    for checkpoint in &mut page.entries {
        shift_offset_by(&mut checkpoint.line_base, page.byte_shift);
        if checkpoint.lookahead_valid {
            shift_offset_by(&mut checkpoint.lookahead_base, page.byte_shift);
        }
    }
    page.byte_shift = 0;
}
