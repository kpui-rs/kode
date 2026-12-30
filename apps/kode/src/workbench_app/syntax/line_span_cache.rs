// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded direct-mapped per-line `FastLexer` span cache for viewport fallback rendering.
//!
//! Caches grapheme-safe paint spans keyed by `(doc_id, source_gen, language)` and direct-mapped
//! by `line_idx & (CACHE_SLOTS - 1)`. Hits verify both exact entering `LexerState` and exact
//! line text equality so edits or multiline state changes can never return stale spans.

use std::cell::RefCell;

use kode_editor::{FastLexer, HighlightSpan, Language, LexerState};

use super::grapheme_safe_spans;
use super::roles;
use crate::workbench_app::model::SyntaxSpanView;

/// Direct-mapped slots per document (power of two covering any 4K viewport with headroom).
const CACHE_SLOTS: usize = 256;
/// Maximum documents retained simultaneously in the thread-local LRU.
const MAX_CACHED_DOCS: usize = 4;
/// Skip caching single lines longer than this byte ceiling to bound memory strictly.
const MAX_CACHED_LINE_BYTES: usize = 1024;
/// Skip caching single lines with more spans than this ceiling.
const MAX_CACHED_LINE_SPANS: usize = 128;

/// Document identity + resolved language owning one direct-mapped slot table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DocSpanKey {
    doc_id: u64,
    source_gen: u64,
    language: Language,
}

/// One cached unsliced physical line verified by `line_idx`, `start_state`, and exact `text`.
#[derive(Clone, Debug)]
struct CachedLine {
    line_idx: u64,
    start_state: LexerState,
    end_state: LexerState,
    text: String,
    spans: Vec<SyntaxSpanView>,
}

/// Per-document fixed-size direct-mapped cache avoiding heap churn on scroll eviction.
struct DocSpanTable {
    key: DocSpanKey,
    slots: Vec<Option<CachedLine>>,
}

impl DocSpanTable {
    fn new(key: DocSpanKey) -> Self {
        Self {
            key,
            slots: vec![None; CACHE_SLOTS],
        }
    }

    fn slot_index(line_idx: u64) -> usize {
        (line_idx as usize) & (CACHE_SLOTS - 1)
    }

    fn get(&self, line_idx: u64, start_state: LexerState, text: &str) -> Option<&CachedLine> {
        let entry = self.slots.get(Self::slot_index(line_idx))?.as_ref()?;
        (entry.line_idx == line_idx && entry.start_state == start_state && entry.text == text)
            .then_some(entry)
    }

    fn insert(
        &mut self,
        line_idx: u64,
        start_state: LexerState,
        end_state: LexerState,
        text: &str,
        spans: &[SyntaxSpanView],
    ) {
        if text.len() > MAX_CACHED_LINE_BYTES || spans.len() > MAX_CACHED_LINE_SPANS {
            return;
        }
        let idx = Self::slot_index(line_idx);
        if let Some(slot) = self.slots.get_mut(idx) {
            if let Some(existing) = slot.as_mut() {
                existing.line_idx = line_idx;
                existing.start_state = start_state;
                existing.end_state = end_state;
                existing.text.clear();
                existing.text.push_str(text);
                existing.spans.clear();
                existing.spans.extend_from_slice(spans);
            } else {
                *slot = Some(CachedLine {
                    line_idx,
                    start_state,
                    end_state,
                    text: text.to_owned(),
                    spans: spans.to_vec(),
                });
            }
        }
    }
}

/// Thread-local LRU of per-document direct-mapped line span tables.
#[derive(Default)]
struct LineSpanLru {
    entries: Vec<DocSpanTable>,
    hits: u64,
    misses: u64,
    lexed_lines: u64,
}

impl LineSpanLru {
    fn table_mut(&mut self, key: DocSpanKey) -> &mut DocSpanTable {
        if let Some(pos) = self.entries.iter().position(|entry| entry.key == key) {
            let last = self.entries.len() - 1;
            if pos != last {
                let entry = self.entries.remove(pos);
                self.entries.push(entry);
            }
            return &mut self.entries[last];
        }
        if self.entries.len() >= MAX_CACHED_DOCS {
            self.entries.remove(0);
        }
        self.entries.push(DocSpanTable::new(key));
        let last = self.entries.len() - 1;
        &mut self.entries[last]
    }
}

thread_local! {
    static LINE_SPAN_CACHE: RefCell<LineSpanLru> = RefCell::new(LineSpanLru::default());
}

/// Cumulative cache counters exposed strictly for regression tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LineSpanCacheStats {
    pub(crate) hits: u64,
    pub(crate) misses: u64,
    pub(crate) lexed_lines: u64,
}

/// Clears all cached per-line spans and resets counters (tests only).
#[cfg(test)]
pub(crate) fn clear_line_span_cache() {
    LINE_SPAN_CACHE.with(|cell| {
        let mut lru = cell.borrow_mut();
        lru.entries.clear();
        lru.hits = 0;
        lru.misses = 0;
        lru.lexed_lines = 0;
    });
}

/// Returns cumulative hit/miss/lex counts (tests only).
#[cfg(test)]
pub(crate) fn line_span_cache_stats() -> LineSpanCacheStats {
    LINE_SPAN_CACHE.with(|cell| {
        let lru = cell.borrow();
        LineSpanCacheStats {
            hits: lru.hits,
            misses: lru.misses,
            lexed_lines: lru.lexed_lines,
        }
    })
}

/// Returns grapheme-safe fallback spans for one unsliced line, reusing cached results when
/// `(doc_id, source_gen, language, line_idx, start_state, text)` match identically.
///
/// Always advances `*state` to the exiting `LexerState` so subsequent lines remain exact.
pub(crate) fn lex_line_cached(
    doc_id: u64,
    source_gen: u64,
    language: Option<Language>,
    line_idx: u64,
    text: &str,
    state: &mut LexerState,
    scratch: &mut Vec<HighlightSpan>,
) -> Result<Vec<SyntaxSpanView>, String> {
    let Some(lang) = language else {
        return super::normalize_clusters(text, &mut []);
    };
    let start_state = *state;
    let key = DocSpanKey {
        doc_id,
        source_gen,
        language: lang,
    };
    if text.len() <= MAX_CACHED_LINE_BYTES
        && let Some((end_state, spans)) = LINE_SPAN_CACHE.with(|cell| {
            let mut lru = cell.borrow_mut();
            let pos = lru.entries.iter().position(|entry| entry.key == key)?;
            let hit = lru.entries[pos]
                .get(line_idx, start_state, text)
                .map(|entry| (entry.end_state, entry.spans.clone()));
            if hit.is_some() {
                lru.hits = lru.hits.saturating_add(1);
                let last = lru.entries.len() - 1;
                if pos != last {
                    let entry = lru.entries.remove(pos);
                    lru.entries.push(entry);
                }
            }
            hit
        })
    {
        *state = end_state;
        return Ok(spans);
    }

    scratch.clear();
    let end_state = FastLexer::new(lang).tokenize_line_capped(text, start_state, scratch);
    *state = end_state;
    let spans = grapheme_safe_spans(text, scratch, Some(lang), false)?;
    LINE_SPAN_CACHE.with(|cell| {
        let mut lru = cell.borrow_mut();
        lru.misses = lru.misses.saturating_add(1);
        lru.lexed_lines = lru.lexed_lines.saturating_add(1);
        if text.len() <= MAX_CACHED_LINE_BYTES && spans.len() <= MAX_CACHED_LINE_SPANS {
            let table = lru.table_mut(key);
            table.insert(line_idx, start_state, end_state, text, &spans);
        }
    });
    Ok(spans)
}

/// Advances `*state` across a line whose Tree-sitter spans are already present, preferring
/// the cache before running `FastLexer` so mixed windows avoid redundant lexing.
pub(crate) fn advance_state_cached(
    doc_id: u64,
    source_gen: u64,
    language: Option<Language>,
    line_idx: u64,
    text: &str,
    state: &mut LexerState,
    scratch: &mut Vec<HighlightSpan>,
) {
    let Some(lang) = language else {
        return;
    };
    let start_state = *state;
    let key = DocSpanKey {
        doc_id,
        source_gen,
        language: lang,
    };
    if text.len() <= MAX_CACHED_LINE_BYTES
        && let Some(end_state) = LINE_SPAN_CACHE.with(|cell| {
            let mut lru = cell.borrow_mut();
            let pos = lru.entries.iter().position(|entry| entry.key == key)?;
            let end = lru.entries[pos]
                .get(line_idx, start_state, text)
                .map(|entry| entry.end_state);
            if end.is_some() {
                lru.hits = lru.hits.saturating_add(1);
            }
            end
        })
    {
        *state = end_state;
        return;
    }
    scratch.clear();
    let end_state = FastLexer::new(lang).tokenize_line_capped(text, start_state, scratch);
    *state = end_state;
    LINE_SPAN_CACHE.with(|cell| {
        let mut lru = cell.borrow_mut();
        lru.misses = lru.misses.saturating_add(1);
        lru.lexed_lines = lru.lexed_lines.saturating_add(1);
        if text.len() <= MAX_CACHED_LINE_BYTES
            && let Ok(spans) =
                super::normalize_clusters(text, &mut roles::role_spans(text, scratch, Some(lang), false))
            && spans.len() <= MAX_CACHED_LINE_SPANS
        {
            let table = lru.table_mut(key);
            table.insert(line_idx, start_state, end_state, text, &spans);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::syntax::{LineWindow, visible_editor_lines_window_with_spans};
    use kode_buffer::TextBuffer;

    #[test]
    fn scroll_3_lines_on_20k_file_lexes_only_newly_revealed_lines() {
        clear_line_span_cache();
        let src: String = (0..20_000)
            .map(|i| format!("pub fn item_{i:05}(x: u32) -> u32 {{ x.wrapping_add({i}) }}\n"))
            .collect();
        let buffer = TextBuffer::new(&src).unwrap_or_else(|e| panic!("buffer: {e}"));
        let read_window = |start_line: u64| {
            visible_editor_lines_window_with_spans(
                &buffer,
                "perf_20000.rs",
                None,
                LineWindow {
                    start_line,
                    max_lines: 35,
                    start_col: 0,
                    max_cols: 120,
                    cursor_offset: None,
                },
                None,
            )
            .unwrap_or_else(|e| panic!("window: {e}"))
        };

        let first = read_window(100);
        assert_eq!(first.len(), 35);
        let after_first = line_span_cache_stats();
        assert_eq!(after_first.lexed_lines, 35);

        // Repeat frame at identical scroll offset: 0 newly lexed lines, 35 hits.
        let repeat = read_window(100);
        assert_eq!(repeat, first);
        let after_repeat = line_span_cache_stats();
        assert_eq!(after_repeat.lexed_lines, 35);
        assert_eq!(after_repeat.hits - after_first.hits, 35);

        // Scroll down by 3 lines: reuse 32 cached lines, lex only the 3 newly exposed lines.
        let scrolled = read_window(103);
        let after_scroll = line_span_cache_stats();
        assert_eq!(after_scroll.lexed_lines - after_repeat.lexed_lines, 3);
        assert_eq!(after_scroll.hits - after_repeat.hits, 32);

        // Verify token-for-token parity against uncached `syntax_line`.
        for view in &scrolled {
            let mut st = LexerState::INITIAL;
            let expected =
                crate::workbench_app::syntax::syntax_line("perf_20000.rs", &view.text, &mut st)
                    .unwrap_or_else(|e| panic!("lex: {e}"));
            assert_eq!(view.spans, expected, "line {}", view.number);
        }

        // Scroll back up by 3 lines: the 3 restored lines are already hot in the 256-slot cache.
        let _ = read_window(100);
        let after_up = line_span_cache_stats();
        assert_eq!(after_up.lexed_lines, after_scroll.lexed_lines);
        assert_eq!(after_up.hits - after_scroll.hits, 35);
    }

    #[test]
    fn typing_single_line_reuses_unchanged_lines_and_handles_multiline_state_change() {
        clear_line_span_cache();
        let src: String = (0..40)
            .map(|i| format!("let v_{i} = {i};\n"))
            .collect();
        let mut buffer = TextBuffer::new(&src).unwrap_or_else(|e| panic!("buffer: {e}"));
        let window = LineWindow {
            start_line: 0,
            max_lines: 35,
            start_col: 0,
            max_cols: 120,
            cursor_offset: Some(0),
        };
        let _ = visible_editor_lines_window_with_spans(&buffer, "main.rs", None, window, None)
            .unwrap_or_else(|e| panic!("cold: {e}"));
        let before = line_span_cache_stats();

        // Single-line edit that preserves exit LexerState: only line 0 re-lexes.
        let l0 = buffer.line_to_offset(0).unwrap_or_else(|e| panic!("l0: {e}"));
        buffer
            .apply_edit(l0, l0, " ")
            .unwrap_or_else(|e| panic!("edit: {e}"));
        let _ = visible_editor_lines_window_with_spans(&buffer, "main.rs", None, window, None)
            .unwrap_or_else(|e| panic!("after space: {e}"));
        let after_space = line_span_cache_stats();
        assert_eq!(after_space.lexed_lines - before.lexed_lines, 1);
        assert_eq!(after_space.hits - before.hits, 34);

        // Opening a multiline block comment changes entering state for all subsequent lines.
        let l0 = buffer.line_to_offset(0).unwrap_or_else(|e| panic!("l0: {e}"));
        buffer
            .apply_edit(l0, l0, "/* ")
            .unwrap_or_else(|e| panic!("comment: {e}"));
        let commented = visible_editor_lines_window_with_spans(&buffer, "main.rs", None, window, None)
            .unwrap_or_else(|e| panic!("after comment: {e}"));
        for view in &commented {
            assert!(
                view.spans.iter().all(|s| s.kind == crate::workbench_app::model::SyntaxKind::Comment),
                "line {} must be commented: {:?}",
                view.number,
                view.spans
            );
        }
    }

    #[test]
    fn mixed_cached_window_stops_at_last_missing_line_and_preserves_tree_spans() {
        clear_line_span_cache();
        let src: String = (0..20)
            .map(|i| format!("let v_{i} = {i};\n"))
            .collect();
        let buffer = TextBuffer::new(&src).unwrap_or_else(|e| panic!("buffer: {e}"));
        let window = LineWindow {
            start_line: 0,
            max_lines: 10,
            start_col: 0,
            max_cols: 120,
            cursor_offset: None,
        };
        let tree_span = vec![SyntaxSpanView {
            start_byte: 0,
            end_byte: 3,
            kind: crate::workbench_app::model::SyntaxKind::Keyword,
        }];
        let mut cached: Vec<Option<Vec<SyntaxSpanView>>> = (0..10)
            .map(|_| Some(tree_span.clone()))
            .collect();
        cached[1] = None;
        let lines = visible_editor_lines_window_with_spans(
            &buffer,
            "main.rs",
            None,
            window,
            Some(&cached),
        )
        .unwrap_or_else(|e| panic!("mixed: {e}"));
        assert_eq!(lines[0].spans, tree_span);
        assert!(lines[1].spans.len() > 1);
        assert_eq!(lines[2].spans, tree_span);
        // Only lines 0..=1 were visited because `last_missing == 1`.
        assert_eq!(line_span_cache_stats().lexed_lines, 2);
    }
}
