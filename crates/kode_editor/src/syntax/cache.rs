// @author kongweiguang

//! Bounded sparse highlight cache, resumable convergence worker, and public cache statistics.

mod job;
pub(super) mod storage;
mod worker;

use super::MAX_HIGHLIGHT_CACHE_BYTES;

use self::job::LexJob;
use self::storage::{
    CachedLine, Checkpoint, CheckpointPool, RECENT_PAGE_BUDGET, SparseLinePool, VISIBLE_PAGE_BUDGET,
};
use crate::{LexerState, LineHighlight, SyntaxBackend, SyntaxError, SyntaxSource};
use kode_buffer::{ByteOffset, DocumentRevision};
use std::ops::Range;

pub use job::{
    SyntaxCancellation, SyntaxEdit, SyntaxMetrics, SyntaxProgress, SyntaxSplice, SyntaxWorkBudget,
};

const CHECKPOINT_INTERVAL: u64 = 64;

/// Exact requested allocation accounting for the three independently budgeted pools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HighlightCacheStats {
    /// Bytes charged to the visible-page pool (hard maximum 2 MiB).
    pub visible_page_bytes: usize,
    /// Bytes charged to the recent-page pool (hard maximum 4 MiB).
    pub recent_page_bytes: usize,
    /// Bytes charged to the sparse checkpoint pool (hard maximum 2 MiB).
    pub checkpoint_bytes: usize,
    /// Sum of all three charged pools (hard maximum 8 MiB).
    pub total_bytes: usize,
    /// Number of occupied 64-line pages across both highlight pools.
    pub page_count: usize,
    /// Number of stored line records across both highlight pools.
    pub cached_lines: usize,
}

/// Revision-bound sparse syntax cache with bounded visible, recent, and checkpoint storage.
#[derive(Debug, Default)]
pub struct HighlightCache {
    revision: Option<DocumentRevision>,
    syntax_generation: u64,
    visible: SparseLinePool,
    recent: SparseLinePool,
    checkpoints: CheckpointPool,
    job: Option<LexJob>,
    metrics: SyntaxMetrics,
    access_stamp: u64,
    visible_range: Option<Range<u64>>,
}

impl HighlightCache {
    /// Creates an empty cache without reading or lexing a document.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            revision: None,
            syntax_generation: 0,
            visible: SparseLinePool::new(),
            recent: SparseLinePool::new(),
            checkpoints: CheckpointPool::new(),
            job: None,
            metrics: SyntaxMetrics {
                total_relexed_lines: 0,
                last_line_fragments: 0,
                convergence_line: None,
                last_slice_bytes: 0,
                last_slice_output_bytes: 0,
                last_slice_cancelled: false,
            },
            access_stamp: 0,
            visible_range: None,
        }
    }

    /// Selects a deterministic built-in lexer using a path or special file name.
    #[must_use]
    pub fn lexer_for_path(path: &str) -> Option<crate::FastLexer> {
        crate::FastLexer::from_path(path)
    }

    /// Returns the revision represented by at least one current cache or checkpoint record.
    #[must_use]
    pub const fn revision(&self) -> Option<DocumentRevision> {
        self.revision
    }

    /// Returns immutable syntax fragments for a physical line if a bounded page retained it.
    #[must_use]
    pub fn segments(&self, line: u64) -> Option<&[LineHighlight]> {
        self.visible
            .get(line)
            .or_else(|| self.recent.get(line))
            .map(|cached| cached.segments.as_slice())
    }

    /// Returns the first fragment of a physical line for ordinary-sized line consumers.
    #[must_use]
    pub fn line(&self, line: u64) -> Option<&LineHighlight> {
        self.segments(line)?.first()
    }

    /// Returns worker counters without exposing mutable cache internals.
    #[must_use]
    pub const fn metrics(&self) -> SyntaxMetrics {
        self.metrics
    }

    /// Returns exact pool charges and bounded sparse entry counts for KH-12 measurements.
    #[must_use]
    pub fn memory_stats(&self) -> HighlightCacheStats {
        let visible_page_bytes = self.visible.bytes();
        let recent_page_bytes = self.recent.bytes();
        let checkpoint_bytes = self.checkpoints.bytes();
        HighlightCacheStats {
            visible_page_bytes,
            recent_page_bytes,
            checkpoint_bytes,
            total_bytes: visible_page_bytes
                .saturating_add(recent_page_bytes)
                .saturating_add(checkpoint_bytes),
            page_count: self.visible.page_count() + self.recent.page_count(),
            cached_lines: self.visible.line_count() + self.recent.line_count(),
        }
    }

    /// Returns lexer states from the nearest preceding sampled checkpoint in unit-test comparisons.
    #[cfg(test)]
    pub(crate) fn checkpoint_states_at(&self, line: u64) -> Option<(LexerState, LexerState)> {
        self.checkpoints
            .before_or_at(line)
            .map(|checkpoint| (checkpoint.state_in, checkpoint.state_out))
    }

    /// Returns the syntax generation used to validate stored pages and in-flight jobs.
    #[must_use]
    pub const fn syntax_generation(&self) -> u64 {
        self.syntax_generation
    }

    /// Advances the lexer generation and drops all old-generation work and cached output.
    pub fn set_syntax_generation(&mut self, generation: u64) {
        if self.syntax_generation != generation {
            self.syntax_generation = generation;
            self.visible.clear();
            self.recent.clear();
            self.checkpoints.clear();
            self.job = None;
            self.visible_range = None;
        }
    }

    /// Streams a full reference lex while retaining only cache pages and checkpoints within the hard cap.
    pub fn full_relex(
        &mut self,
        source: &dyn SyntaxSource,
        backend: &dyn SyntaxBackend,
    ) -> Result<(), SyntaxError> {
        let revision = source.revision();
        self.clear_storage();
        let mut stream =
            super::stream::SyntaxStream::new(source, backend, revision, self.syntax_generation);
        self.visible_range = Some(0..1_024);
        loop {
            let next = match stream.next_line() {
                Ok(next) => next,
                Err(error) => {
                    self.clear_storage();
                    return Err(error);
                }
            };
            let Some((line_number, cached)) = next else {
                break;
            };
            if source.revision() != revision {
                self.clear_storage();
                return Err(SyntaxError::StaleRevision);
            }
            if line_number > 0 && (line_number - 1).is_multiple_of(CHECKPOINT_INTERVAL) {
                self.checkpoints.set_lookahead(line_number - 1, &cached);
            }
            if line_number.is_multiple_of(CHECKPOINT_INTERVAL) {
                self.checkpoints
                    .push(checkpoint_for(line_number, &cached, revision));
            }
            self.insert_initial_page(line_number, cached);
        }
        if source.revision() != revision {
            self.clear_storage();
            return Err(SyntaxError::StaleRevision);
        }
        self.revision = Some(revision);
        self.job = None;
        self.metrics.last_line_fragments = 0;
        self.assert_budget();
        Ok(())
    }

    /// Applies safe visible typing shifts and schedules bounded background syntax convergence.
    pub fn on_typing_frame(
        &mut self,
        revision: DocumentRevision,
        edit: SyntaxEdit,
        visible_lines: Range<u64>,
    ) {
        let delta = i64::from(edit.inserted_bytes)
            - i64::from(edit.end_byte.saturating_sub(edit.start_byte));
        self.set_visible_lines(visible_lines.clone());
        self.checkpoints.shift_bytes_after_line(edit.line, delta);
        self.adjust_fast_path(&edit, visible_lines, revision, delta);
        self.schedule_edit(revision, edit.line, edit.edited_end_line);
    }

    /// Applies an atomic line and byte splice before scheduling state propagation past newline edits.
    pub fn on_typing_frame_with_splice(
        &mut self,
        revision: DocumentRevision,
        edit: SyntaxEdit,
        visible_lines: Range<u64>,
        splice: SyntaxSplice,
    ) {
        self.set_visible_lines(visible_lines.clone());
        self.adjust_fast_path(&edit, visible_lines, revision, 0);
        for pool in [&mut self.visible, &mut self.recent] {
            pool.apply_splice(
                splice.old_lines.start,
                splice.old_lines.end,
                splice.inserted_lines,
                splice.byte_start,
                splice.byte_end,
                splice.inserted_bytes,
            );
        }
        self.checkpoints.apply_splice(
            splice.old_lines.start,
            splice.old_lines.end,
            splice.inserted_lines,
            splice.byte_start,
            splice.byte_end,
            splice.inserted_bytes,
        );
        self.revision = Some(revision);
        let next_line = splice
            .old_lines
            .start
            .min(edit.line)
            .min(splice.old_lines.start.saturating_add(splice.inserted_lines));
        self.schedule_edit(revision, next_line, edit.edited_end_line.max(next_line + 1));
        self.assert_budget();
    }

    /// Moves only requested visible pages into their 2-MiB pool and ages pages outside the viewport.
    pub fn set_visible_lines(&mut self, visible_lines: Range<u64>) {
        self.visible_range = Some(visible_lines.clone());
        if visible_lines.start >= visible_lines.end {
            return;
        }
        let first_page = visible_lines.start / storage::LINE_PAGE_LINES;
        let last_page = visible_lines.end.saturating_sub(1) / storage::LINE_PAGE_LINES;
        let visible_pages = self.visible.page_ids();
        for page in visible_pages {
            if page < first_page || page > last_page {
                self.visible.move_page_to(
                    page,
                    &mut self.recent,
                    self.access_stamp,
                    RECENT_PAGE_BUDGET,
                );
            }
        }
        let recent_pages = self.recent.page_ids();
        for page in recent_pages {
            if (first_page..=last_page).contains(&page) {
                self.recent.move_page_to(
                    page,
                    &mut self.visible,
                    self.access_stamp,
                    VISIBLE_PAGE_BUDGET,
                );
            }
        }
        self.assert_budget();
    }

    /// Starts bounded background convergence at the first changed line under the active syntax generation.
    pub fn schedule_edit(&mut self, revision: DocumentRevision, first_line: u64, end_line: u64) {
        self.revision = Some(revision);
        self.schedule_edit_with_cancellation(
            revision,
            first_line,
            end_line,
            SyntaxCancellation::default(),
        );
    }

    /// Publishes a validated line before refreshing checkpoint proofs from its stable metadata.
    fn publish_line(
        &mut self,
        line: u64,
        value: CachedLine,
        revision: DocumentRevision,
        job: &LexJob,
        source: &(impl SyntaxSource + ?Sized),
    ) -> bool {
        if job.cancellation.is_cancelled()
            || job.revision != revision
            || source.revision() != revision
            || job.syntax_generation != self.syntax_generation
        {
            return false;
        }
        let line_base = value
            .segments
            .first()
            .map_or(ByteOffset::ZERO, |segment| segment.line_base);
        let checkpoint = line
            .is_multiple_of(CHECKPOINT_INTERVAL)
            .then(|| checkpoint_for(line, &value, revision));
        let lookahead_line =
            (line > 0 && (line - 1).is_multiple_of(CHECKPOINT_INTERVAL)).then_some(line - 1);
        let source_len = value.source_len;
        let source_hash = value.source_hash;
        let state_in = value.state_in;
        self.access_stamp = self.access_stamp.saturating_add(1);
        let in_visible_range = self
            .visible_range
            .as_ref()
            .is_some_and(|range| range.contains(&line));
        if in_visible_range {
            let _ = self.recent.take(line);
            if !self
                .visible
                .insert(line, value.clone(), self.access_stamp, VISIBLE_PAGE_BUDGET)
            {
                let _ = self
                    .recent
                    .insert(line, value, self.access_stamp, RECENT_PAGE_BUDGET);
            }
        } else {
            let _ = self.visible.take(line);
            let _ = self
                .recent
                .insert(line, value, self.access_stamp, RECENT_PAGE_BUDGET);
        }
        if job.cancellation.is_cancelled() || self.revision != Some(revision) {
            self.visible.take(line);
            self.recent.take(line);
            return false;
        }
        if let Some(checkpoint_line) = lookahead_line {
            self.checkpoints.set_lookahead_record(
                checkpoint_line,
                line_base,
                source_len,
                source_hash,
                state_in,
            );
        }
        if let Some(checkpoint) = checkpoint {
            self.checkpoints.push(checkpoint);
        }
        self.revision = Some(revision);
        true
    }

    fn insert_initial_page(&mut self, line: u64, value: CachedLine) {
        self.access_stamp = self.access_stamp.saturating_add(1);
        if line < 1_024 {
            let _ = self
                .visible
                .insert(line, value, self.access_stamp, VISIBLE_PAGE_BUDGET);
        } else {
            let _ = self
                .recent
                .insert(line, value, self.access_stamp, RECENT_PAGE_BUDGET);
        }
    }

    fn state_before_line(&self, line: u64) -> LexerState {
        if line == 0 {
            return LexerState::INITIAL;
        }
        self.visible
            .get(line - 1)
            .or_else(|| self.recent.get(line - 1))
            .map(|cached| cached.state_out)
            .or_else(|| {
                self.checkpoints
                    .get(line)
                    .map(|checkpoint| checkpoint.state_in)
            })
            .unwrap_or(LexerState::INITIAL)
    }

    fn job_is_stale(
        &self,
        job: &LexJob,
        source: &(impl SyntaxSource + ?Sized),
        current_revision: DocumentRevision,
    ) -> bool {
        job.revision != current_revision
            || source.revision() != current_revision
            || job.syntax_generation != self.syntax_generation
    }

    fn clear_storage(&mut self) {
        self.visible.clear();
        self.recent.clear();
        self.checkpoints.clear();
        self.revision = None;
        self.visible_range = None;
    }

    fn assert_budget(&self) {
        let stats = self.memory_stats();
        debug_assert!(stats.visible_page_bytes <= VISIBLE_PAGE_BUDGET);
        debug_assert!(stats.recent_page_bytes <= RECENT_PAGE_BUDGET);
        debug_assert!(stats.checkpoint_bytes <= storage::CHECKPOINT_BUDGET);
        debug_assert!(stats.total_bytes <= MAX_HIGHLIGHT_CACHE_BYTES);
    }
}

/// Builds the sampled state and source fingerprint record for one sparse checkpoint.
fn checkpoint_for(line: u64, cached: &CachedLine, revision: DocumentRevision) -> Checkpoint {
    Checkpoint {
        line,
        line_base: cached
            .segments
            .first()
            .map_or(ByteOffset::ZERO, |s| s.line_base),
        source_len: cached.source_len,
        source_hash: cached.source_hash,
        state_in: cached.state_in,
        state_out: cached.state_out,
        syntax_generation: cached.syntax_generation,
        revision,
        lookahead_base: ByteOffset::ZERO,
        lookahead_len: 0,
        lookahead_hash: 0,
        lookahead_state_in: LexerState::INITIAL,
        lookahead_valid: false,
    }
}

/// Extends a deterministic source fingerprint with one bounded byte slice.
pub(super) fn hash_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    /// Keeps the fixed span ABI charged by the token output budget.
    #[test]
    fn syntax_span_storage_is_twelve_bytes() {
        assert_eq!(size_of::<crate::HighlightSpan>(), 12);
    }
}
