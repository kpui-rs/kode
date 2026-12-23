// @author kongweiguang

//! Resumable syntax work state, budgets, cancellation, and explicit line-map splices.

use super::storage::CachedLine;
use crate::LexerState;
use kode_buffer::{ByteOffset, DocumentRevision};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Typing edit expressed in line-relative coordinates for the no-lex foreground path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxEdit {
    pub(super) line: u64,
    pub(super) start_byte: u32,
    pub(super) end_byte: u32,
    pub(super) inserted_bytes: u32,
    pub(super) edited_end_line: u64,
}

impl SyntaxEdit {
    /// Creates a checked edit descriptor; the end byte is exclusive.
    #[must_use]
    pub const fn new(
        line: u64,
        start_byte: u32,
        end_byte: u32,
        inserted_bytes: u32,
        edited_end_line: u64,
    ) -> Self {
        Self {
            line,
            start_byte,
            end_byte,
            inserted_bytes,
            edited_end_line,
        }
    }
}

/// Complete line and byte coordinates for a newline-containing source replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxSplice {
    pub(super) old_lines: Range<u64>,
    pub(super) inserted_lines: u64,
    pub(super) byte_start: ByteOffset,
    pub(super) byte_end: ByteOffset,
    pub(super) inserted_bytes: u64,
}

impl SyntaxSplice {
    /// Creates a source splice whose old ranges are exclusive at the end.
    #[must_use]
    pub fn new(
        old_lines: Range<u64>,
        inserted_lines: u64,
        byte_start: ByteOffset,
        byte_end: ByteOffset,
        inserted_bytes: u64,
    ) -> Self {
        Self {
            old_lines,
            inserted_lines,
            byte_start,
            byte_end,
            inserted_bytes,
        }
    }

    /// Returns the replaced physical-line interval.
    #[must_use]
    pub fn old_lines(&self) -> Range<u64> {
        self.old_lines.clone()
    }

    /// Returns the number of physical lines inserted by the source transaction.
    #[must_use]
    pub const fn inserted_lines(&self) -> u64 {
        self.inserted_lines
    }
}

/// Result of one bounded incremental worker step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyntaxProgress {
    /// Number of physical lines tokenized in this call.
    pub processed_lines: usize,
    /// Whether the worker reached convergence or end of file.
    pub completed: bool,
    /// Whether the worker discarded a stale revision or cancelled job.
    pub aborted_stale: bool,
    /// Whether cached downstream state matched and stopped propagation early.
    pub converged: bool,
}

/// Counters useful for deterministic convergence and performance assertions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyntaxMetrics {
    /// Total lines tokenized by all incremental jobs since the cache was created.
    pub total_relexed_lines: u64,
    /// Number of bounded fragments in the most recently tokenized line.
    pub last_line_fragments: usize,
    /// Physical line where the latest job converged, if it did.
    pub convergence_line: Option<u64>,
    /// Source bytes consumed by the latest incremental slice.
    pub last_slice_bytes: usize,
    /// Stored highlight-span bytes produced by the latest incremental slice.
    pub last_slice_output_bytes: usize,
    /// Whether the latest slice dropped a cancelled job before publishing.
    pub last_slice_cancelled: bool,
}

/// Explicit work limits for one resumable syntax slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxWorkBudget {
    max_lines: usize,
    max_bytes: usize,
    max_output_bytes: usize,
    time_limit: Duration,
}

impl SyntaxWorkBudget {
    /// Creates a budget clamped to the cache's hard per-slice line and byte limits.
    #[must_use]
    pub const fn new(
        max_lines: usize,
        max_bytes: usize,
        max_output_bytes: usize,
        time_limit: Duration,
    ) -> Self {
        Self {
            max_lines: if max_lines > 2_048 { 2_048 } else { max_lines },
            max_bytes: if max_bytes > 256 * 1024 {
                256 * 1024
            } else {
                max_bytes
            },
            max_output_bytes: if max_output_bytes < 12 {
                12
            } else if max_output_bytes > 256 * 1024 {
                256 * 1024
            } else {
                max_output_bytes
            },
            time_limit,
        }
    }

    /// Returns the maximum number of completed physical lines in one slice.
    #[must_use]
    pub const fn max_lines(self) -> usize {
        self.max_lines
    }

    /// Returns the maximum source bytes consumed by one slice.
    #[must_use]
    pub const fn max_bytes(self) -> usize {
        self.max_bytes
    }

    /// Returns the maximum token-output bytes retained by one slice.
    #[must_use]
    pub const fn max_output_bytes(self) -> usize {
        self.max_output_bytes
    }

    /// Returns the wall-clock deadline duration for one slice.
    #[must_use]
    pub const fn time_limit(self) -> Duration {
        self.time_limit
    }
}

impl Default for SyntaxWorkBudget {
    /// Uses the KH-05 line, byte, output, and approximate two-millisecond budgets.
    fn default() -> Self {
        Self::new(2_048, 256 * 1024, 256 * 1024, Duration::from_millis(2))
    }
}

/// Cloneable cancellation flag checked before and between source fragments.
#[derive(Clone, Debug, Default)]
pub struct SyntaxCancellation(Arc<AtomicBool>);

impl SyntaxCancellation {
    /// Marks every worker holding this token as cancelled.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Reports whether the worker should discard its pending unpublished line.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug)]
pub(super) struct LexJob {
    pub(super) revision: DocumentRevision,
    pub(super) next_line: u64,
    pub(super) edited_end: u64,
    pub(super) syntax_generation: u64,
    pub(super) line_map_splice_completed: bool,
    pub(super) pending_line: Option<PendingLine>,
    pub(super) cancellation: SyntaxCancellation,
}

#[derive(Debug)]
pub(super) struct PendingLine {
    pub(super) line_base: ByteOffset,
    pub(super) line_end: ByteOffset,
    pub(super) cursor: ByteOffset,
    pub(super) state_in: LexerState,
    pub(super) state: LexerState,
    pub(super) source_hash: u64,
    pub(super) segments: Vec<crate::LineHighlight>,
}

impl PendingLine {
    /// Creates a line continuation without reading or allocating its full source text.
    pub(super) fn new(line_base: ByteOffset, line_end: ByteOffset, state_in: LexerState) -> Self {
        Self {
            line_base,
            line_end,
            cursor: line_base,
            state_in,
            state: state_in,
            source_hash: 0xcbf2_9ce4_8422_2325,
            segments: Vec::new(),
        }
    }

    /// Completes the sparse cached-line record after its final fragment was accepted.
    pub(super) fn finish(
        mut self,
        revision: DocumentRevision,
        syntax_generation: u64,
    ) -> CachedLine {
        for segment in &mut self.segments {
            segment.revision = revision;
        }
        CachedLine {
            segments: self.segments,
            state_in: self.state_in,
            state_out: self.state,
            source_hash: self.source_hash,
            source_len: self.line_end.0.saturating_sub(self.line_base.0),
            syntax_generation,
        }
    }
}
