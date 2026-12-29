// @author kongweiguang
#![deny(unsafe_code)]

//! Shared highlight chunk, request, and cache outcome types.

use kode_buffer::PieceTreeSnapshot;
use kode_core::services::DocumentId;

use crate::workbench_app::editor::EditDelta;
use crate::workbench_app::model::SyntaxSpanView;

/// Hard file-size cap for background Tree-sitter syntax trees; larger files stay on `FastLexer`.
pub(crate) const MAX_SYNTAX_DOCUMENT_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum estimated bytes retained by the UI highlight chunk cache.
pub(crate) const MAX_HIGHLIGHT_CACHE_BYTES: usize = 4 * 1024 * 1024;
/// Maximum number of cached chunks before least-recently-used eviction runs.
pub(crate) const MAX_HIGHLIGHT_CHUNKS: usize = 64;
/// Margin lines requested before and after the visible window.
pub(crate) const HIGHLIGHT_MARGIN_LINES: u64 = 100;
/// Extra adjacent lines prefetched while scrolling inside already-covered regions.
pub(crate) const HIGHLIGHT_PREFETCH_LINES: u64 = 100;
/// Bound on queued edit deltas before the worker simplifies to a full re-parse.
pub(super) const MAX_PENDING_SYNTAX_DELTAS: usize = 512;

/// Engine that produced one highlight chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SyntaxEngineKind {
    TreeSitter,
    Fallback,
}

/// One cached physical line with line-relative grapheme-safe spans.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HighlightLine {
    pub(crate) line_start_byte: u64,
    pub(crate) spans: Vec<SyntaxSpanView>,
}

/// Worker response carrying one contiguous line range of highlights for an exact revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HighlightChunk {
    pub(crate) document_id: DocumentId,
    pub(crate) revision: u64,
    pub(crate) line_start: u64,
    pub(crate) line_end: u64,
    pub(crate) engine: SyntaxEngineKind,
    pub(crate) lines: Vec<HighlightLine>,
}

impl HighlightChunk {
    /// Builds a fallback acknowledgement carrying no Tree-sitter spans.
    pub(crate) fn fallback(
        document_id: DocumentId,
        revision: u64,
        line_start: u64,
        line_end: u64,
    ) -> Self {
        Self {
            document_id,
            revision,
            line_start,
            line_end,
            engine: SyntaxEngineKind::Fallback,
            lines: Vec::new(),
        }
    }
}

/// Inclusive-exclusive line range requested from the background syntax worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SyntaxLineRange {
    pub(crate) start_line: u64,
    pub(crate) end_line: u64,
}

impl SyntaxLineRange {
    /// Creates a new line range; callers clamp it to the live line count before submission.
    pub(crate) const fn new(start_line: u64, end_line: u64) -> Self {
        Self {
            start_line,
            end_line,
        }
    }
}

/// Full worker job carrying source, optional A1 edit deltas, and requested line ranges.
#[derive(Clone, Debug)]
pub(crate) struct SyntaxHighlightJob {
    pub(crate) document_id: DocumentId,
    pub(crate) revision: u64,
    pub(crate) path: String,
    pub(crate) language_override: Option<kode_editor::LanguageResolution>,
    pub(crate) snapshot: PieceTreeSnapshot,
    pub(crate) base_revision: u64,
    pub(crate) deltas: Vec<EditDelta>,
    pub(crate) ranges: Vec<SyntaxLineRange>,
}

/// Request payload produced by the cache for one coalesced syntax worker job.
#[derive(Clone, Debug)]
pub(crate) struct HighlightRequestSpec {
    pub(crate) base_revision: u64,
    pub(crate) deltas: Vec<EditDelta>,
    pub(crate) ranges: Vec<SyntaxLineRange>,
}

/// Outcome of offering one worker chunk to the UI cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChunkAcceptance {
    Accepted,
    Fallback,
    Stale,
}
