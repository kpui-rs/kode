// @author kongweiguang

//! Bounded page storage for sparse syntax lines and checkpoints.

mod checkpoints;
mod line_pool;

pub(super) use checkpoints::{Checkpoint, CheckpointPool};
pub(super) use line_pool::SparseLinePool;

use crate::{HighlightSpan, LexerState, LineHighlight};
use kode_buffer::{ByteOffset, DocumentRevision};
use std::mem::size_of;

pub(super) const LINE_PAGE_LINES: u64 = 64;
pub(super) const VISIBLE_PAGE_BUDGET: usize = 2 * 1024 * 1024;
pub(super) const RECENT_PAGE_BUDGET: usize = 4 * 1024 * 1024;
pub(super) const CHECKPOINT_BUDGET: usize = 2 * 1024 * 1024;
pub(super) const CHECKPOINT_PAGE_LINES: u64 = LINE_PAGE_LINES * 64;
const PAGE_HEADER_CHARGE: usize = 1_024;
const CHECKPOINT_PAGE_HEADER_CHARGE: usize = 768;

/// One cached physical line whose fragment spans have independent document bases.
#[derive(Clone, Debug, Default)]
pub(in crate::syntax) struct CachedLine {
    pub(in crate::syntax) segments: Vec<LineHighlight>,
    pub(in crate::syntax) state_in: LexerState,
    pub(in crate::syntax) state_out: LexerState,
    pub(in crate::syntax) source_hash: u64,
    pub(in crate::syntax) source_len: u64,
    pub(in crate::syntax) syntax_generation: u64,
}

impl CachedLine {
    /// Counts nested allocations when a line first enters a charged cache page.
    pub(super) fn dynamic_bytes(&self) -> usize {
        self.segments
            .capacity()
            .saturating_mul(size_of::<LineHighlight>())
            .saturating_add(
                self.segments
                    .iter()
                    .map(|segment| {
                        segment
                            .spans
                            .capacity()
                            .saturating_mul(size_of::<HighlightSpan>())
                    })
                    .sum::<usize>(),
            )
    }

    /// Updates every fragment after an unchanged downstream source interval moves.
    pub(super) fn shift_base(&mut self, delta: i64) {
        for segment in &mut self.segments {
            let shifted = if delta >= 0 {
                segment.line_base.checked_add(delta as u64)
            } else {
                segment.line_base.checked_sub(delta.unsigned_abs())
            };
            if let Some(base) = shifted {
                segment.line_base = base;
            }
        }
    }

    /// Stamps a reused line only after convergence proves its source and lexer state unchanged.
    pub(super) fn stamp_revision(&mut self, revision: DocumentRevision) {
        for segment in &mut self.segments {
            segment.revision = revision;
        }
    }
}

/// Applies a signed byte shift without narrowing a lazy page delta to `i64`.
pub(super) fn shift_offset_by(offset: &mut ByteOffset, delta: i128) {
    let magnitude = delta.unsigned_abs().min(u128::from(u64::MAX)) as u64;
    let shifted = if delta >= 0 {
        offset.checked_add(magnitude)
    } else {
        offset.checked_sub(magnitude)
    };
    if let Some(value) = shifted {
        *offset = value;
    }
}

/// Clamps a signed line splice to the representable physical-line range.
pub(super) fn shift_u64(value: u64, delta: i128) -> u64 {
    i128::from(value)
        .saturating_add(delta)
        .clamp(0, i128::from(u64::MAX)) as u64
}

/// Applies a signed byte shift that originated in a single source edit.
pub(super) fn shift_offset(offset: &mut ByteOffset, delta: i64) {
    shift_offset_by(offset, i128::from(delta));
}
