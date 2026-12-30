// @author kongweiguang
#![deny(unsafe_code)]

//! Paged 128-line `FastLexer` state checkpoint cache with convergence early-stop
//! and an ASCII fast-path that skips redundant grapheme-cluster boundary scans.
//!
//! Checkpoints are spaced every
//! `CHECKPOINT_STRIDE` (128) physical lines so viewport misses never perform a
//! 512-line / 128 KiB synchronous lookback on the UI thread, and incremental edits
//! stop repairing as soon as a 128-line boundary converges to the prior state.

use std::cell::RefCell;

use kode_buffer::TextBuffer;
use kode_editor::{FastLexer, Language, LexerState};

use super::roles::SemanticSpan;
use super::{MAX_LINE_SLICE_BYTES, read_line_slice};
use crate::workbench_app::model::{SyntaxKind, SyntaxSpanView};

/// Physical lines between consecutive stored `LexerState` checkpoints.
pub(crate) const CHECKPOINT_STRIDE: u64 = 16;
/// Maximum number of documents kept hot in the thread-local checkpoint LRU.
const MAX_CACHED_DOCS: usize = 8;
/// Maximum bytes scanned in one cold-build step to bound pathological files.
const MAX_BUILD_BYTES: usize = 2 * 1024 * 1024;
/// Maximum checkpoints retained per document (16 * 32768 = 524,288 lines).
const MAX_CHECKPOINTS_PER_DOC: usize = 32_768;

/// Lightweight cache key identifying one document buffer and resolved language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DocCacheKey {
    doc_id: u64,
    source_gen: u64,
    language: Language,
}

/// Per-document 128-line `LexerState` checkpoint table with convergence repair.
#[derive(Clone, Debug)]
pub(crate) struct FastCheckpointTable {
    key: DocCacheKey,
    doc_rev: u64,
    line_count: u64,
    /// `checkpoints[k]` is the `LexerState` entering physical line `k * CHECKPOINT_STRIDE`.
    checkpoints: Vec<LexerState>,
    /// Single-slot rolling cursor enabling `O(delta)` forward scrolling within a bucket.
    cursor_line: u64,
    cursor_state: LexerState,
    /// Start byte offset of the last anchored line to detect prefix shifts in O(log N).
    last_anchor_line: u64,
    last_anchor_byte: u64,
    /// Monotonic count of lines lexed during the most recent recovery/repair (for tests/metrics).
    last_scanned_lines: u64,
    /// True when the most recent repair stopped early on checkpoint convergence.
    last_repair_converged: bool,
}

impl FastCheckpointTable {
    fn new(key: DocCacheKey, doc_rev: u64, line_count: u64) -> Self {
        Self {
            key,
            doc_rev,
            line_count,
            checkpoints: vec![LexerState::INITIAL],
            cursor_line: 0,
            cursor_state: LexerState::INITIAL,
            last_anchor_line: 0,
            last_anchor_byte: 0,
            last_scanned_lines: 0,
            last_repair_converged: false,
        }
    }

    /// Number of stored 128-line checkpoint entries (entry 0 is always line 0).
    #[cfg(test)]
    pub(crate) fn checkpoint_count(&self) -> usize {
        self.checkpoints.len()
    }

    /// Lines lexed during the most recent `recover_state` or `repair_from_edit`.
    #[cfg(test)]
    pub(crate) const fn last_scanned_lines(&self) -> u64 {
        self.last_scanned_lines
    }

    /// Whether the most recent `repair_from_edit` terminated early on state convergence.
    #[cfg(test)]
    pub(crate) const fn last_repair_converged(&self) -> bool {
        self.last_repair_converged
    }

    /// Drops checkpoints strictly past `from_line`, preserving earlier verified states.
    pub(crate) fn invalidate_from(&mut self, from_line: u64) {
        let keep = (from_line / CHECKPOINT_STRIDE) as usize + 1;
        if keep < self.checkpoints.len() {
            self.checkpoints.truncate(keep.max(1));
        }
        if self.cursor_line >= from_line {
            self.cursor_line = 0;
            self.cursor_state = LexerState::INITIAL;
        }
    }

    /// Recovers the `LexerState` entering `target_line`, filling missing checkpoints
    /// forward and advancing in `O(delta)` from the rolling cursor during steady scroll.
    pub(crate) fn recover_state(
        &mut self,
        buffer: &TextBuffer,
        lexer: &FastLexer,
        target_line: u64,
    ) -> LexerState {
        self.last_scanned_lines = 0;
        self.last_repair_converged = false;
        if target_line == 0 {
            self.cursor_line = 0;
            self.cursor_state = LexerState::INITIAL;
            return LexerState::INITIAL;
        }
        if target_line == self.cursor_line {
            return self.cursor_state;
        }
        let target_bucket = ((target_line / CHECKPOINT_STRIDE) as usize)
            .min(MAX_CHECKPOINTS_PER_DOC.saturating_sub(1));
        let mut sink = Vec::new();
        let mut consumed = 0_usize;

        while self.checkpoints.len() <= target_bucket {
            let bucket = self.checkpoints.len() - 1;
            let start = (bucket as u64) * CHECKPOINT_STRIDE;
            let end = start.saturating_add(CHECKPOINT_STRIDE);
            let mut state = self.checkpoints[bucket];
            let mut aborted = false;
            for line_idx in start..end {
                let Ok(slice) = read_line_slice(buffer, line_idx, 0, MAX_LINE_SLICE_BYTES, None)
                else {
                    aborted = true;
                    break;
                };
                consumed = consumed.saturating_add(slice.text.len());
                if consumed > MAX_BUILD_BYTES || slice.slice_applied {
                    aborted = true;
                    break;
                }
                sink.clear();
                state = lexer.tokenize_line_capped(&slice.text, state, &mut sink);
                self.last_scanned_lines = self.last_scanned_lines.saturating_add(1);
            }
            if aborted {
                return state;
            }
            self.checkpoints.push(state);
        }

        let bucket_start = (target_bucket as u64) * CHECKPOINT_STRIDE;
        let (scan_start, mut state) =
            if self.cursor_line >= bucket_start && self.cursor_line < target_line {
                (self.cursor_line, self.cursor_state)
            } else {
                let base = self
                    .checkpoints
                    .get(target_bucket)
                    .copied()
                    .unwrap_or(LexerState::INITIAL);
                (bucket_start, base)
            };
        let mut reached = scan_start;
        for line_idx in scan_start..target_line {
            let Ok(slice) = read_line_slice(buffer, line_idx, 0, MAX_LINE_SLICE_BYTES, None) else {
                break;
            };
            if slice.slice_applied {
                break;
            }
            sink.clear();
            state = lexer.tokenize_line_capped(&slice.text, state, &mut sink);
            self.last_scanned_lines = self.last_scanned_lines.saturating_add(1);
            reached = line_idx.saturating_add(1);
        }
        self.cursor_line = reached;
        self.cursor_state = state;
        state
    }

    /// Re-lexes starting at the checkpoint containing `edited_line` and stops as soon
    /// as the exit state at a 128-line boundary matches the previously stored checkpoint.
    ///
    /// When `line_count` changed (lines inserted/removed), shifted tail checkpoints are
    /// invalidated because their physical line indices no longer match.
    pub(crate) fn repair_from_edit(
        &mut self,
        buffer: &TextBuffer,
        lexer: &FastLexer,
        edited_line: u64,
        new_doc_rev: u64,
    ) {
        self.last_scanned_lines = 0;
        self.last_repair_converged = false;
        let new_line_count = buffer.line_count();
        let lines_shifted = new_line_count != self.line_count;
        self.doc_rev = new_doc_rev;
        self.line_count = new_line_count;
        self.cursor_line = 0;
        self.cursor_state = LexerState::INITIAL;

        let start_bucket = (edited_line / CHECKPOINT_STRIDE) as usize;
        if start_bucket >= self.checkpoints.len() {
            return;
        }
        if lines_shifted {
            self.checkpoints.truncate(start_bucket + 1);
            return;
        }

        let mut sink = Vec::new();
        let mut bucket = start_bucket;
        let mut state = self.checkpoints[bucket];
        let mut consumed = 0_usize;
        while bucket + 1 < self.checkpoints.len() {
            let start = (bucket as u64) * CHECKPOINT_STRIDE;
            let end = start.saturating_add(CHECKPOINT_STRIDE).min(new_line_count);
            let mut aborted = false;
            for line_idx in start..end {
                let Ok(slice) = read_line_slice(buffer, line_idx, 0, MAX_LINE_SLICE_BYTES, None)
                else {
                    aborted = true;
                    break;
                };
                consumed = consumed.saturating_add(slice.text.len());
                if consumed > MAX_BUILD_BYTES || slice.slice_applied {
                    aborted = true;
                    break;
                }
                sink.clear();
                state = lexer.tokenize_line_capped(&slice.text, state, &mut sink);
                self.last_scanned_lines = self.last_scanned_lines.saturating_add(1);
            }
            if aborted {
                self.checkpoints.truncate(bucket + 1);
                return;
            }
            let next_bucket = bucket + 1;
            if self.checkpoints[next_bucket] == state {
                // State converged with the previously cached suffix; stop immediately.
                self.last_repair_converged = true;
                return;
            }
            self.checkpoints[next_bucket] = state;
            bucket = next_bucket;
        }
    }

    fn update_anchor(&mut self, buffer: &TextBuffer, line: u64) {
        if let Ok(off) = buffer.line_to_offset(line) {
            self.last_anchor_line = line;
            self.last_anchor_byte = off.0;
        }
    }

    fn anchor_matches(&self, buffer: &TextBuffer, line: u64) -> bool {
        self.last_anchor_line == line && buffer.line_to_offset(line).is_ok_and(|off| off.0 == self.last_anchor_byte)
    }
}
/// Bounded LRU holding checkpoint tables for recently viewed documents.
#[derive(Default)]
struct CheckpointLru { entries: Vec<FastCheckpointTable> }
impl CheckpointLru {
    fn get_or_create(&mut self, key: DocCacheKey, doc_rev: u64, line_count: u64) -> &mut FastCheckpointTable {
        if let Some(pos) = self.entries.iter().position(|e| e.key == key) {
            let last = self.entries.len() - 1;
            if pos != last {
                let entry = self.entries.remove(pos);
                self.entries.push(entry);
            }
            return &mut self.entries[last];
        }
        if self.entries.len() >= MAX_CACHED_DOCS { self.entries.remove(0); }
        self.entries.push(FastCheckpointTable::new(key, doc_rev, line_count));
        let last = self.entries.len() - 1;
        &mut self.entries[last]
    }
}

thread_local! {
    static CHECKPOINT_CACHE: RefCell<CheckpointLru> = RefCell::new(CheckpointLru::default());
}

/// Clears thread-local checkpoint tables (used by tests to verify cold vs warm recovery).
#[cfg(test)]
pub(crate) fn clear_checkpoint_cache() {
    CHECKPOINT_CACHE.with(|cell| cell.borrow_mut().entries.clear());
}

/// Recovers the `LexerState` entering `start_line` using the 128-line checkpoint cache.
///
/// When `doc_rev` advances:
/// - If `cursor_in_window` is `true` and the viewport start byte offset is unchanged (normal
///   typing at the caret), checkpoints before the viewport remain valid and repair runs
///   from `start_line` with early-stop convergence.
/// - Otherwise (unknown edit location above the viewport), checkpoints are invalidated from
///   line 0 and repaired cleanly so token output always matches a full sequential lex.
pub(crate) fn recover_lexer_state_cached(
    buffer: &TextBuffer,
    language: Language,
    start_line: u64,
    cursor_in_window: bool,
) -> LexerState {
    if start_line == 0 {
        return LexerState::INITIAL;
    }
    let key = DocCacheKey {
        doc_id: buffer.id().raw(),
        source_gen: buffer.source_generation().raw(),
        language,
    };
    let doc_rev = buffer.revision().raw();
    let line_count = buffer.line_count();
    let lexer = FastLexer::new(language);
    CHECKPOINT_CACHE.with(|cell| {
        let mut lru = cell.borrow_mut();
        let table = lru.get_or_create(key, doc_rev, line_count);
        if table.doc_rev != doc_rev {
            let prefix_stable = cursor_in_window && table.anchor_matches(buffer, start_line);
            if prefix_stable && line_count == table.line_count {
                table.repair_from_edit(buffer, &lexer, start_line, doc_rev);
            } else if prefix_stable {
                table.invalidate_from(start_line);
                table.doc_rev = doc_rev;
                table.line_count = line_count;
            } else {
                table.invalidate_from(0);
                table.doc_rev = doc_rev;
                table.line_count = line_count;
            }
        }
        let state = table.recover_state(buffer, &lexer, start_line);
        table.update_anchor(buffer, start_line);
        state
    })
}

/// Returns whether every byte boundary inside `text` is guaranteed to be a grapheme boundary.
///
/// Pure ASCII without `\r` (CRLF pairs) never combines codepoints into multi-byte clusters,
/// allowing callers to bypass `compute_grapheme_boundaries` completely.
#[inline]
pub(crate) fn is_ascii_grapheme_fast(text: &str) -> bool {
    text.is_ascii() && !text.as_bytes().contains(&b'\r')
}

/// Normalizes sorted semantic spans directly on pure ASCII lines with zero boundary allocation.
///
/// Caller must ensure `is_ascii_grapheme_fast(text)` is `true` and `semantic` is non-empty and
/// sorted by `(start, priority)`.
pub(crate) fn normalize_ascii_spans(
    text: &str,
    semantic: &[SemanticSpan],
) -> Result<Vec<SyntaxSpanView>, String> {
    let text_len = text.len();
    let max_len = u32::try_from(text_len)
        .map_err(|_| "visible line exceeds the TextPaintSpan offset domain".to_string())?;
    if max_len == 0 {
        return Ok(Vec::new());
    }
    // Collect unique sorted split points in O(M) using span endpoints clamped to `text_len`.
    let mut points = Vec::with_capacity(semantic.len().saturating_mul(2).saturating_add(2));
    points.push(0_usize);
    points.push(text_len);
    for span in semantic {
        points.push(span.start.min(text_len));
        points.push(span.end.min(text_len));
    }
    points.sort_unstable();
    points.dedup();

    let mut spans: Vec<SyntaxSpanView> = Vec::with_capacity(points.len());
    let mut cursor = 0_usize;
    let mut active: Vec<SemanticSpan> = Vec::new();
    for pair in points.windows(2) {
        let start = pair[0];
        let end = pair[1];
        if end <= start {
            continue;
        }
        while cursor < semantic.len() && semantic[cursor].start <= start {
            if semantic[cursor].end >= end {
                active.push(semantic[cursor]);
            }
            cursor += 1;
        }
        active.retain(|span| span.end >= end);
        let kind = active
            .iter()
            .min_by_key(|span| span.priority)
            .map_or(SyntaxKind::Body, |span| span.kind);
        if let Some(last) = spans.last_mut()
            && last.kind == kind
            && usize::try_from(last.end_byte).ok() == Some(start)
        {
            last.end_byte = end as u32;
            continue;
        }
        spans.push(SyntaxSpanView { start_byte: start as u32, end_byte: end as u32, kind });
    }
    Ok(spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::syntax::{normalize_clusters, syntax_line, visible_editor_lines_from};

    fn build_multiline_rust(lines: usize) -> String {
        let mut out = String::new();
        for i in 0..lines {
            match i {
                100 => out.push_str("/* block comment across boundary\n"),
                150 => out.push_str("end block comment */\n"),
                250 => out.push_str("let raw = \"multiline\n"),
                270 => out.push_str("string end\";\n"),
                _ => out.push_str(&format!("let v_{i} = {i}; // line {i}\n")),
            }
        }
        out
    }

    #[test]
    fn checkpoints_match_full_lex_token_for_token_on_multiline_blocks() {
        clear_checkpoint_cache();
        let src = build_multiline_rust(520);
        let buffer = TextBuffer::new(&src).unwrap_or_else(|e| panic!("buffer: {e}"));
        let mut expected_state = LexerState::INITIAL;
        let expected: Vec<Vec<SyntaxSpanView>> = src.lines().map(|line| syntax_line("main.rs", line, &mut expected_state).unwrap_or_else(|e| panic!("lex: {e}"))).collect();
        for start in [130_u64, 260, 400, 128, 130, 512] {
            for view in visible_editor_lines_from(&buffer, "main.rs", start, 8).unwrap_or_else(|e| panic!("visible: {e}")) {
                assert_eq!(view.spans, expected[view.number.saturating_sub(1) as usize], "line {} start={start}", view.number);
            }
        }
    }

    #[test]
    fn edit_convergence_stops_early_and_preserves_tail_checkpoints() {
        let src: String = (0..1024).map(|i| format!("let value_{i} = {i};\n")).collect();
        let mut buffer = TextBuffer::new(&src).unwrap_or_else(|e| panic!("buffer: {e}"));
        let lexer = FastLexer::new(Language::Rust);
        let key = DocCacheKey { doc_id: buffer.id().raw(), source_gen: buffer.source_generation().raw(), language: Language::Rust };
        let mut table = FastCheckpointTable::new(key, buffer.revision().raw(), buffer.line_count());
        let _ = table.recover_state(&buffer, &lexer, 900);
        assert!(table.checkpoint_count() >= 8);
        let line_130 = buffer.line_to_offset(130).unwrap_or_else(|e| panic!("{e}"));
        let line_131 = buffer.line_to_offset(131).unwrap_or_else(|e| panic!("{e}"));
        let old_len = (line_131.0 - line_130.0) as usize;
        let replacement = format!("{}{}\n", "let value_130 = 9;", " ".repeat(old_len.saturating_sub(19)));
        buffer.apply_edit(line_130, line_131, &replacement).unwrap_or_else(|e| panic!("edit: {e}"));
        assert_eq!(buffer.line_count(), 1025);
        table.repair_from_edit(&buffer, &lexer, 130, buffer.revision().raw());
        assert!(table.last_repair_converged(), "expected early convergence at next boundary");
        assert_eq!(table.last_scanned_lines(), CHECKPOINT_STRIDE);
    }

    #[test]
    fn rolling_cursor_scans_delta_lines_on_forward_scroll() {
        let src: String = (0..256).map(|i| format!("fn f_{i}() {{ let x = {i}; }}\n")).collect();
        let buffer = TextBuffer::new(&src).unwrap_or_else(|e| panic!("buffer: {e}"));
        let lexer = FastLexer::new(Language::Rust);
        let key = DocCacheKey { doc_id: buffer.id().raw(), source_gen: buffer.source_generation().raw(), language: Language::Rust };
        let mut table = FastCheckpointTable::new(key, buffer.revision().raw(), buffer.line_count());
        let mut prev = 0_u64;
        for step in (3..=200_u64).step_by(3) {
            let _ = table.recover_state(&buffer, &lexer, step);
            assert!(table.last_scanned_lines() <= CHECKPOINT_STRIDE + (step - prev), "step={step} scanned={}", table.last_scanned_lines());
            prev = step;
        }
        // Revisiting exact line is O(0) and backward scroll stays capped at < CHECKPOINT_STRIDE.
        let _ = table.recover_state(&buffer, &lexer, 198);
        assert_eq!(table.last_scanned_lines(), 0);
        let _ = table.recover_state(&buffer, &lexer, 195);
        assert!(table.last_scanned_lines() < CHECKPOINT_STRIDE);
    }

    #[test]
    fn ascii_fast_path_matches_grapheme_path_for_ascii_lines() {
        let text = "fn demo() { let n = 42; } // ok";
        assert!(is_ascii_grapheme_fast(text) && !is_ascii_grapheme_fast("let s = \"e\u{301}\";") && !is_ascii_grapheme_fast("a\r\nb"));
        let mut s_ascii = vec![
            SemanticSpan { start: 0, end: 2, kind: SyntaxKind::Keyword, priority: 0 },
            SemanticSpan { start: 3, end: 7, kind: SyntaxKind::Function, priority: 1 },
            SemanticSpan { start: 20, end: 22, kind: SyntaxKind::Number, priority: 0 },
            SemanticSpan { start: 26, end: 31, kind: SyntaxKind::Comment, priority: 0 },
        ];
        s_ascii.sort_by_key(|s| (s.start, s.priority));
        assert_eq!(normalize_ascii_spans(text, &s_ascii).unwrap_or_else(|e| panic!("{e}")), normalize_clusters(text, &mut s_ascii.clone()).unwrap_or_else(|e| panic!("{e}")));
    }
}
