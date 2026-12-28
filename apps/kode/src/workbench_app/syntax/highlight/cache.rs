// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded revision-strict highlight chunk cache with local edit projection and LRU eviction.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::size_of;

use kode_core::services::DocumentId;

use crate::workbench_app::editor::EditDelta;
use crate::workbench_app::model::SyntaxSpanView;

use super::edit::transform_document_chunks;
use super::types::{
    HIGHLIGHT_MARGIN_LINES, HIGHLIGHT_PREFETCH_LINES, HighlightChunk, HighlightLine,
    HighlightRequestSpec, MAX_HIGHLIGHT_CACHE_BYTES, MAX_HIGHLIGHT_CHUNKS,
    MAX_PENDING_SYNTAX_DELTAS, SyntaxEngineKind, SyntaxLineRange,
};

#[derive(Clone, Debug)]
pub(super) struct PendingDelta {
    pub(super) resulting_revision: u64,
    pub(super) delta: EditDelta,
}

#[derive(Clone, Debug)]
pub(super) struct CachedChunk {
    pub(super) chunk: HighlightChunk,
    pub(super) last_used: u64,
    pub(super) bytes: usize,
}

#[derive(Debug)]
pub(super) struct DocumentCache {
    pub(super) revision: u64,
    pub(super) base_revision: u64,
    pub(super) pending_deltas: Vec<PendingDelta>,
    pub(super) chunks: Vec<CachedChunk>,
    pub(super) request: Option<(u64, u64, u64)>,
    pub(super) fallback_revision: Option<u64>,
    pub(super) last_visible_start: Option<u64>,
    pub(super) last_prefetch: Option<(u64, u64)>,
}

impl DocumentCache {
    fn new(revision: u64) -> Self {
        Self {
            revision,
            base_revision: revision,
            pending_deltas: Vec::new(),
            chunks: Vec::new(),
            request: None,
            fallback_revision: None,
            last_visible_start: None,
            last_prefetch: None,
        }
    }
}

/// Bounded revision-strict cache of worker highlight chunks with local edit projection.
#[derive(Debug)]
pub(crate) struct HighlightCache {
    pub(super) docs: BTreeMap<DocumentId, DocumentCache>,
    pub(super) total_bytes: usize,
    tick: u64,
    active_document: Option<DocumentId>,
    max_bytes: usize,
    max_chunks: usize,
}

impl Default for HighlightCache {
    fn default() -> Self {
        Self::with_budget(MAX_HIGHLIGHT_CACHE_BYTES, MAX_HIGHLIGHT_CHUNKS)
    }
}

impl HighlightCache {
    /// Creates a cache with explicit byte and chunk budgets for bounded eviction tests.
    pub(crate) fn with_budget(max_bytes: usize, max_chunks: usize) -> Self {
        Self {
            docs: BTreeMap::new(),
            total_bytes: 0,
            tick: 0,
            active_document: None,
            max_bytes,
            max_chunks,
        }
    }

    /// Marks which document is active so eviction always drops inactive documents first.
    pub(crate) fn set_active_document(&mut self, document_id: Option<DocumentId>) {
        self.active_document = document_id;
    }

    /// Drops every cached chunk and pending document state.
    pub(crate) fn clear(&mut self) {
        self.docs.clear();
        self.total_bytes = 0;
        self.active_document = None;
    }

    /// Removes one closed document and its queued edit history.
    pub(crate) fn remove_document(&mut self, document_id: DocumentId) {
        if let Some(state) = self.docs.remove(&document_id) {
            let bytes: usize = state.chunks.iter().map(|chunk| chunk.bytes).sum();
            self.total_bytes = self.total_bytes.saturating_sub(bytes);
        }
    }

    /// Retains only documents still present in the registry.
    pub(crate) fn retain_documents(&mut self, keep: &BTreeSet<DocumentId>) {
        let remove: Vec<DocumentId> = self
            .docs
            .keys()
            .copied()
            .filter(|document_id| !keep.contains(document_id))
            .collect();
        for document_id in remove {
            self.remove_document(document_id);
        }
    }

    /// Resets cached lines and pending deltas for one document identity.
    pub(crate) fn reset_document(&mut self, document_id: DocumentId, revision: u64) {
        if let Some(old) = self.docs.remove(&document_id) {
            let bytes: usize = old.chunks.iter().map(|chunk| chunk.bytes).sum();
            self.total_bytes = self.total_bytes.saturating_sub(bytes);
        }
        self.docs.insert(document_id, DocumentCache::new(revision));
    }

    /// Ensures a document cache entry exists at the live buffer revision.
    pub(crate) fn ensure_document(&mut self, document_id: DocumentId, revision: u64) {
        if let Some(state) = self.docs.get(&document_id) {
            if state.revision != revision {
                self.reset_document(document_id, revision);
            }
            return;
        }
        self.reset_document(document_id, revision);
    }

    /// Records that the worker determined fallback lexing for this exact revision.
    pub(crate) fn note_fallback(&mut self, document_id: DocumentId, revision: u64) {
        if let Some(old) = self.docs.remove(&document_id) {
            let bytes: usize = old.chunks.iter().map(|chunk| chunk.bytes).sum();
            self.total_bytes = self.total_bytes.saturating_sub(bytes);
        }
        let mut state = DocumentCache::new(revision);
        state.fallback_revision = Some(revision);
        self.docs.insert(document_id, state);
    }

    /// Applies local edit deltas to cached lines and queues them for the worker tree.
    pub(crate) fn apply_edit_deltas(
        &mut self,
        document_id: DocumentId,
        deltas: &[EditDelta],
        new_revision: u64,
        _new_total_lines: u64,
    ) {
        self.docs
            .entry(document_id)
            .or_insert_with(|| DocumentCache::new(new_revision));
        for delta in deltas {
            transform_document_chunks(self, document_id, delta, new_revision);
        }
        if let Some(state) = self.docs.get_mut(&document_id) {
            for cached in &mut state.chunks {
                cached.chunk.revision = new_revision;
            }
            state.revision = new_revision;
            state.fallback_revision = None;
            state.request = None;
            state.last_prefetch = None;
            for delta in deltas {
                state.pending_deltas.push(PendingDelta {
                    resulting_revision: new_revision,
                    delta: *delta,
                });
            }
            if state.pending_deltas.len() > MAX_PENDING_SYNTAX_DELTAS {
                state.base_revision = new_revision;
                state.pending_deltas.clear();
            }
        }
    }

    /// Returns the line range request needed for the visible window, if any.
    pub(crate) fn prepare_request(
        &mut self,
        document_id: DocumentId,
        revision: u64,
        total_lines: u64,
        visible_start: u64,
        visible_end: u64,
    ) -> Option<HighlightRequestSpec> {
        self.ensure_document(document_id, revision);
        let state = self.docs.get_mut(&document_id)?;
        if state.fallback_revision == Some(revision)
            || total_lines == 0
            || visible_end <= visible_start
        {
            return None;
        }
        let visible_end = visible_end.min(total_lines);
        let primary = SyntaxLineRange::new(
            visible_start.saturating_sub(HIGHLIGHT_MARGIN_LINES),
            visible_end
                .saturating_add(HIGHLIGHT_MARGIN_LINES)
                .min(total_lines),
        );
        let previous_start = state.last_visible_start.replace(visible_start);
        let moved_down = previous_start.is_some_and(|previous| visible_start > previous);
        let moved_up = previous_start.is_some_and(|previous| visible_start < previous);
        let covered = has_coverage(&state.chunks, revision, primary);
        let in_flight_covers = state.request.is_some_and(|(request_revision, start, end)| {
            request_revision == revision && start <= primary.start_line && end >= primary.end_line
        });
        if in_flight_covers && !covered {
            return None;
        }
        if !covered {
            state.request = Some((revision, primary.start_line, primary.end_line));
            return Some(request_spec(state, vec![primary]));
        }
        if state.request.is_some() {
            return None;
        }
        let candidate = if moved_down {
            let start = primary.end_line;
            let end = start
                .saturating_add(HIGHLIGHT_PREFETCH_LINES)
                .min(total_lines);
            SyntaxLineRange::new(start, end)
        } else if moved_up {
            let end = primary.start_line;
            let start = end.saturating_sub(HIGHLIGHT_PREFETCH_LINES);
            SyntaxLineRange::new(start, end)
        } else {
            return None;
        };
        if candidate.end_line <= candidate.start_line
            || has_coverage(&state.chunks, revision, candidate)
            || state
                .last_prefetch
                .is_some_and(|previous| previous == (candidate.start_line, candidate.end_line))
        {
            return None;
        }
        state.last_prefetch = Some((candidate.start_line, candidate.end_line));
        state.request = Some((revision, candidate.start_line, candidate.end_line));
        Some(request_spec(state, vec![candidate]))
    }

    /// Reads cached spans for `[start_line..end_line)` without modifying revisions.
    pub(crate) fn line_spans(
        &mut self,
        document_id: DocumentId,
        revision: u64,
        start_line: u64,
        end_line: u64,
    ) -> Vec<Option<Vec<SyntaxSpanView>>> {
        if end_line <= start_line {
            return Vec::new();
        }
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        let Some(state) = self.docs.get_mut(&document_id) else {
            return vec![None; (end_line - start_line) as usize];
        };
        if state.fallback_revision == Some(revision) {
            return vec![None; (end_line - start_line) as usize];
        }
        let mut out = Vec::with_capacity((end_line - start_line) as usize);
        for line in start_line..end_line {
            let mut found = None;
            for cached in &mut state.chunks {
                let chunk = &cached.chunk;
                if chunk.engine == SyntaxEngineKind::TreeSitter
                    && chunk.revision == revision
                    && line >= chunk.line_start
                    && line < chunk.line_end
                {
                    cached.last_used = tick;
                    let offset = (line - chunk.line_start) as usize;
                    if let Some(entry) = chunk.lines.get(offset) {
                        found = Some(entry.spans.clone());
                    }
                    break;
                }
            }
            out.push(found);
        }
        out
    }

    /// Installs a worker chunk only when its revision matches the current UI revision.
    pub(crate) fn accept_chunk(&mut self, chunk: HighlightChunk) -> super::types::ChunkAcceptance {
        let Some(state) = self.docs.get_mut(&chunk.document_id) else {
            return super::types::ChunkAcceptance::Stale;
        };
        if chunk.revision > state.base_revision && chunk.revision <= state.revision {
            advance_base(state, chunk.revision);
        }
        if chunk.revision != state.revision {
            if state
                .request
                .is_some_and(|(request_revision, _, _)| request_revision <= chunk.revision)
            {
                state.request = None;
            }
            return super::types::ChunkAcceptance::Stale;
        }
        state.request = None;
        if chunk.engine != SyntaxEngineKind::TreeSitter {
            state.fallback_revision = Some(chunk.revision);
            return super::types::ChunkAcceptance::Fallback;
        }
        let expected_lines = chunk.line_end.saturating_sub(chunk.line_start) as usize;
        if chunk.lines.len() != expected_lines {
            return super::types::ChunkAcceptance::Stale;
        }
        let bytes = estimate_chunk_bytes(&chunk);
        if bytes > self.max_bytes {
            return super::types::ChunkAcceptance::Stale;
        }
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        let line_start = chunk.line_start;
        let line_end = chunk.line_end;
        let old_bytes: usize = state
            .chunks
            .iter()
            .filter(|cached| {
                cached.chunk.line_start < line_end && cached.chunk.line_end > line_start
            })
            .map(|cached| cached.bytes)
            .sum();
        state.chunks.retain(|cached| {
            cached.chunk.line_start >= line_end || cached.chunk.line_end <= line_start
        });
        self.total_bytes = self.total_bytes.saturating_sub(old_bytes);
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        state.chunks.push(CachedChunk {
            chunk,
            last_used: tick,
            bytes,
        });
        state.fallback_revision = None;
        while self.total_bytes > self.max_bytes || self.total_chunks() > self.max_chunks {
            if !self.evict_one() {
                break;
            }
        }
        super::types::ChunkAcceptance::Accepted
    }

    /// Returns total estimated cached bytes for budget assertions.
    #[cfg(test)]
    pub(crate) fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Returns total cached chunks across documents for eviction assertions.
    pub(crate) fn total_chunks(&self) -> usize {
        self.docs.values().map(|state| state.chunks.len()).sum()
    }

    fn evict_one(&mut self) -> bool {
        let mut victim: Option<(bool, u64, DocumentId, usize, usize)> = None;
        for (&document_id, state) in &self.docs {
            let active = self.active_document == Some(document_id);
            for (index, cached) in state.chunks.iter().enumerate() {
                let key = (active, cached.last_used);
                if victim.is_none_or(|current| (key.0, key.1) < (current.0, current.1)) {
                    victim = Some((active, cached.last_used, document_id, index, cached.bytes));
                }
            }
        }
        let Some((_, _, document_id, index, _)) = victim else {
            return false;
        };
        let Some(state) = self.docs.get_mut(&document_id) else {
            return false;
        };
        if index >= state.chunks.len() {
            return false;
        }
        let removed = state.chunks.remove(index);
        self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        true
    }
}

fn request_spec(state: &DocumentCache, ranges: Vec<SyntaxLineRange>) -> HighlightRequestSpec {
    HighlightRequestSpec {
        base_revision: state.base_revision,
        deltas: state
            .pending_deltas
            .iter()
            .map(|pending| pending.delta)
            .collect(),
        ranges,
    }
}

fn advance_base(state: &mut DocumentCache, revision: u64) {
    state.base_revision = state.base_revision.max(revision);
    state
        .pending_deltas
        .retain(|pending| pending.resulting_revision > revision);
}

fn has_coverage(chunks: &[CachedChunk], revision: u64, range: SyntaxLineRange) -> bool {
    if range.end_line <= range.start_line {
        return true;
    }
    for line in range.start_line..range.end_line {
        if !chunks.iter().any(|cached| {
            cached.chunk.engine == SyntaxEngineKind::TreeSitter
                && cached.chunk.revision == revision
                && line >= cached.chunk.line_start
                && line < cached.chunk.line_end
        }) {
            return false;
        }
    }
    true
}

pub(super) fn estimate_chunk_bytes(chunk: &HighlightChunk) -> usize {
    size_of::<HighlightChunk>()
        + chunk
            .lines
            .iter()
            .map(|line| {
                size_of::<HighlightLine>()
                    + line.spans.len().saturating_mul(size_of::<SyntaxSpanView>())
            })
            .sum::<usize>()
}
