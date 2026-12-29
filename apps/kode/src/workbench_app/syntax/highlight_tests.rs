// @author kongweiguang
#![deny(unsafe_code)]

//! Focused cache tests for revision rejection, local edit projection, and LRU eviction.

use kode_buffer::TextBuffer;
use kode_core::services::DocumentId;

use super::types::{HIGHLIGHT_MARGIN_LINES, HIGHLIGHT_PREFETCH_LINES};
use super::*;
use crate::workbench_app::editor::EditDelta;
use crate::workbench_app::model::{SyntaxKind, SyntaxSpanView};
use crate::workbench_app::syntax::{LineWindow, visible_editor_lines_window_with_spans};

fn span(start: u32, end: u32, kind: SyntaxKind) -> SyntaxSpanView {
    SyntaxSpanView {
        start_byte: start,
        end_byte: end,
        kind,
    }
}

fn line(start_byte: u64, spans: Vec<SyntaxSpanView>) -> HighlightLine {
    HighlightLine {
        line_start_byte: start_byte,
        spans,
    }
}

fn chunk(
    document_id: DocumentId,
    revision: u64,
    start: u64,
    lines: Vec<HighlightLine>,
) -> HighlightChunk {
    let end = start.saturating_add(lines.len() as u64);
    HighlightChunk {
        document_id,
        revision,
        line_start: start,
        line_end: end,
        engine: SyntaxEngineKind::TreeSitter,
        lines,
    }
}

fn insert_delta(start_byte: u64, inserted: u64) -> EditDelta {
    EditDelta::from_parts(0, 1, 1, 1, start_byte, start_byte, start_byte + inserted)
}

#[test]
fn stale_chunk_revision_is_rejected_without_touching_newer_lines() {
    let document = DocumentId::new(1);
    let mut cache = HighlightCache::default();
    cache.reset_document(document, 5);
    let old = chunk(
        document,
        4,
        0,
        vec![line(0, vec![span(0, 2, SyntaxKind::Keyword)])],
    );
    assert_eq!(cache.accept_chunk(old), ChunkAcceptance::Stale);
    assert!(cache.line_spans(document, 5, 0, 1)[0].is_none());

    let current = chunk(
        document,
        5,
        0,
        vec![line(0, vec![span(0, 2, SyntaxKind::Keyword)])],
    );
    assert_eq!(cache.accept_chunk(current), ChunkAcceptance::Accepted);
    assert!(cache.line_spans(document, 5, 0, 1)[0].is_some());
}

#[test]
fn local_insertion_keeps_prefix_and_suffix_colors_and_colors_new_bytes() {
    let document = DocumentId::new(2);
    let mut cache = HighlightCache::default();
    cache.reset_document(document, 1);
    let accepted = chunk(
        document,
        1,
        0,
        vec![line(
            0,
            vec![
                span(0, 2, SyntaxKind::Keyword),
                span(2, 4, SyntaxKind::Body),
                span(4, 8, SyntaxKind::Function),
                span(8, 10, SyntaxKind::Body),
            ],
        )],
    );
    assert_eq!(cache.accept_chunk(accepted), ChunkAcceptance::Accepted);
    cache.apply_edit_deltas(document, &[insert_delta(4, 3)], 2, 1);
    let spans = cache.line_spans(document, 2, 0, 1)[0]
        .clone()
        .unwrap_or_else(|| panic!("edited line keeps projected spans"));
    assert_eq!(spans[0], span(0, 2, SyntaxKind::Keyword));
    assert!(
        spans
            .iter()
            .any(|entry| entry.start_byte == 2 && entry.kind == SyntaxKind::Body),
        "inserted bytes take the adjacent body color: {spans:?}"
    );
    assert!(
        spans
            .iter()
            .any(|entry| entry.start_byte == 7 && entry.kind == SyntaxKind::Function),
        "suffix function color shifts by the inserted byte count: {spans:?}"
    );
}

#[test]
fn multiline_edit_shifts_later_cached_lines_and_clears_stale_revision() {
    let document = DocumentId::new(3);
    let mut cache = HighlightCache::default();
    cache.reset_document(document, 1);
    let accepted = chunk(
        document,
        1,
        0,
        vec![
            line(0, vec![span(0, 5, SyntaxKind::Keyword)]),
            line(6, vec![span(0, 5, SyntaxKind::String)]),
            line(12, vec![span(0, 5, SyntaxKind::Comment)]),
        ],
    );
    assert_eq!(cache.accept_chunk(accepted), ChunkAcceptance::Accepted);
    // Insert a newline at the end of line 0, growing three lines into four.
    let delta = EditDelta::from_parts(0, 1, 2, 1, 5, 5, 6);
    cache.apply_edit_deltas(document, &[delta], 2, 4);
    assert!(
        cache
            .line_spans(document, 1, 1, 2)
            .iter()
            .all(Option::is_none)
    );
    let shifted = cache.line_spans(document, 2, 2, 4);
    assert!(shifted[0].is_some(), "old line 1 must shift to new line 2");
    assert!(shifted[1].is_some(), "old line 2 must shift to new line 3");
    let stale = chunk(
        document,
        1,
        2,
        vec![line(6, vec![span(0, 5, SyntaxKind::String)])],
    );
    assert_eq!(cache.accept_chunk(stale), ChunkAcceptance::Stale);
}

#[test]
fn lru_eviction_prefers_inactive_documents() {
    let document_one = DocumentId::new(4);
    let document_two = DocumentId::new(5);
    let mut cache = HighlightCache::with_budget(usize::MAX, 1);
    cache.set_active_document(Some(document_one));
    cache.reset_document(document_one, 1);
    cache.reset_document(document_two, 1);
    let first = chunk(
        document_one,
        1,
        0,
        vec![line(0, vec![span(0, 2, SyntaxKind::Keyword)])],
    );
    let second = chunk(
        document_two,
        1,
        0,
        vec![line(0, vec![span(0, 2, SyntaxKind::Keyword)])],
    );
    assert_eq!(cache.accept_chunk(first), ChunkAcceptance::Accepted);
    assert_eq!(cache.accept_chunk(second), ChunkAcceptance::Accepted);
    assert_eq!(cache.total_chunks(), 1);
    assert!(cache.line_spans(document_one, 1, 0, 1)[0].is_some());
    assert!(cache.line_spans(document_two, 1, 0, 1)[0].is_none());
    assert!(cache.total_bytes() > 0);
}

#[test]
fn scrolling_inside_cached_region_prefetches_the_adjacent_chunk() {
    let document = DocumentId::new(6);
    let mut cache = HighlightCache::default();
    cache.reset_document(document, 1);
    let first = cache.prepare_request(document, 1, 1_000, 0, 10);
    assert!(first.is_some());
    let lines: Vec<HighlightLine> = (0..200)
        .map(|index| line(index * 2, vec![span(0, 1, SyntaxKind::Keyword)]))
        .collect();
    assert_eq!(
        cache.accept_chunk(chunk(document, 1, 0, lines)),
        ChunkAcceptance::Accepted
    );
    let prefetch = cache.prepare_request(document, 1, 1_000, 1, 11);
    let spec = prefetch.unwrap_or_else(|| panic!("scrolling must pre-request adjacency"));
    assert_eq!(spec.ranges.len(), 1);
    let expected_start = 11 + HIGHLIGHT_MARGIN_LINES;
    assert_eq!(spec.ranges[0].start_line, expected_start);
    assert_eq!(
        spec.ranges[0].end_line,
        expected_start + HIGHLIGHT_PREFETCH_LINES
    );
}

#[test]
fn cached_window_replaces_fallback_lines_only_when_every_line_is_covered() {
    let buffer = TextBuffer::new("fn main()\nlet x = 1;\n")
        .unwrap_or_else(|error| panic!("buffer failed: {error}"));
    let window = LineWindow {
        start_line: 0,
        max_lines: 2,
        start_col: 0,
        max_cols: 80,
        cursor_offset: None,
    };
    let cached = vec![
        Some(vec![span(0, 2, SyntaxKind::Keyword)]),
        Some(vec![span(0, 3, SyntaxKind::Keyword)]),
    ];
    let lines = visible_editor_lines_window_with_spans(
        &buffer,
        "main.rs",
        None,
        window,
        Some(cached.as_slice()),
    )
    .unwrap_or_else(|error| panic!("projection failed: {error}"));
    assert_eq!(lines[0].spans, vec![span(0, 2, SyntaxKind::Keyword)]);
    assert_eq!(lines[1].spans, vec![span(0, 3, SyntaxKind::Keyword)]);

    let partial = vec![Some(vec![span(0, 2, SyntaxKind::Keyword)]), None];
    let lines = visible_editor_lines_window_with_spans(
        &buffer,
        "main.rs",
        None,
        window,
        Some(partial.as_slice()),
    )
    .unwrap_or_else(|error| panic!("partial projection failed: {error}"));
    assert!(
        lines[1]
            .spans
            .iter()
            .any(|entry| entry.kind == SyntaxKind::Keyword),
        "uncovered lines use the FastLexer fallback"
    );
}
