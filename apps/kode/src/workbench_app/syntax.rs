// @author kongweiguang

//! Viewport-bounded source reads and grapheme-safe `FastLexer` paint-span projection.

use kode_buffer::{ByteOffset, TextBuffer};
use kode_editor::{FastLexer, Language, LanguageResolution, LexerState};
use kpui::types::text_span::compute_grapheme_boundaries;

mod fast_checkpoint;
pub(crate) mod highlight;
mod language;
mod line_span_cache;
mod pending_index;
mod roles;
pub(crate) mod treesitter;

pub(crate) use self::language::{
    is_markdown_path, language_label, language_label_with_override, publish_ts_ready,
    resolve_language, syntax_engine_status,
};
#[cfg(test)]
pub(crate) use self::language::language_label_for;
use self::roles::SemanticSpan;

use super::grapheme::{
    MAX_SINGLE_CLUSTER_BYTES, ceil_grapheme_boundary, offset_at_grapheme_col, prev_editing_boundary,
};
use super::model::{EditorLineView, SyntaxKind, SyntaxSpanView};

/// Hard ceiling on bytes read per visible physical line so huge single-line files stay bounded.
pub(crate) const MAX_LINE_SLICE_BYTES: usize = 8 * 1024;

/// Visible editor line slice request used by viewport-bounded projection.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LineWindow {
    pub(crate) start_line: u64,
    pub(crate) max_lines: u64,
    pub(crate) start_col: usize,
    pub(crate) max_cols: usize,
    pub(crate) cursor_offset: Option<u64>,
}

/// Reads the requested visible line window with bounded reads and zero UI-side parsing.
#[cfg(test)]
pub(crate) fn visible_editor_lines_window(
    buffer: &TextBuffer,
    path: &str,
    window: LineWindow,
) -> Result<Vec<EditorLineView>, String> {
    visible_editor_lines_window_with_spans(buffer, path, None, window, None)
}

/// Reads visible lines using cached worker chunks when complete, otherwise `FastLexer` only.
pub(crate) fn visible_editor_lines_window_with_spans(
    buffer: &TextBuffer,
    path: &str,
    language_override: Option<LanguageResolution>,
    window: LineWindow,
    cached: Option<&[Option<Vec<SyntaxSpanView>>]>,
) -> Result<Vec<EditorLineView>, String> {
    let slices = collect_window_slices(buffer, window)?;
    let cached_spans: Vec<Option<Vec<SyntaxSpanView>>> = slices
        .iter()
        .enumerate()
        .map(|(pos, (index, slice))| {
            if slice.slice_applied
                || slice.text.chars().count() > kode_editor::syntax::MAX_MINIFIED_LINE_CHARS
            {
                return None;
            }
            let offset = index.saturating_sub(window.start_line) as usize;
            let _ = pos;
            let spans = cached?.get(offset)?.clone()?;
            let end_byte = spans.last().map_or(0, |span| span.end_byte as usize);
            (end_byte <= slice.text.len()).then_some(spans)
        })
        .collect();
    let all_cached = !slices.is_empty() && cached_spans.iter().all(Option::is_some);
    let cursor_in_window = window.cursor_offset.is_some_and(|off| {
        slices.first().zip(slices.last()).is_some_and(|((_, first), (_, last))| {
            off >= first.slice_start_byte
                && off <= last.slice_start_byte.saturating_add(last.text.len() as u64)
        })
    });
    let fallback = if all_cached {
        Vec::new()
    } else {
        compute_fallback_spans(
            buffer,
            path,
            language_override,
            window.start_line,
            &slices,
            &cached_spans,
            cursor_in_window,
        )?
    };
    let mut lines = Vec::with_capacity(slices.len());
    for (pos, (index, slice)) in slices.into_iter().enumerate() {
        let spans = cached_spans
            .get(pos)
            .and_then(Option::as_ref)
            .cloned()
            .unwrap_or_else(|| fallback.get(pos).cloned().unwrap_or_default());
        let slice_end_byte = slice
            .slice_start_byte
            .saturating_add(slice.text.len() as u64);
        let cursor_in_slice = window.cursor_offset.and_then(|offset| {
            (offset >= slice.slice_start_byte && offset <= slice_end_byte)
                .then(|| usize::try_from(offset.saturating_sub(slice.slice_start_byte)).ok())
                .flatten()
        });
        lines.push(EditorLineView {
            number: index.saturating_add(1),
            text: slice.text,
            spans,
            slice_applied: slice.slice_applied,
            slice_start_byte: slice.slice_start_byte,
            slice_start_col: slice.slice_start_col,
            cursor_in_slice,
        });
    }
    Ok(lines)
}

/// Reads bounded visible line slices, routing incomplete sparse indices to head-window fallback.
fn collect_window_slices(
    buffer: &TextBuffer,
    window: LineWindow,
) -> Result<Vec<(u64, LineSlice)>, String> {
    if !buffer.index_progress().is_complete() {
        return pending_index::read_pending_slices(buffer, window);
    }
    let total = buffer.line_count();
    let end = window.start_line.saturating_add(window.max_lines).min(total);
    let mut collected = Vec::new();
    for index in window.start_line..end {
        collected.push((
            index,
            read_line_slice(
                buffer,
                index,
                window.start_col,
                window.max_cols,
                window.cursor_offset,
            )?,
        ));
    }
    Ok(collected)
}

/// Reads the requested visible line window starting from `start_line` with bounded reads.
#[cfg(test)]
pub(crate) fn visible_editor_lines_from(
    buffer: &TextBuffer,
    path: &str,
    start_line: u64,
    max_lines: u64,
) -> Result<Vec<EditorLineView>, String> {
    visible_editor_lines_window(
        buffer,
        path,
        LineWindow {
            start_line,
            max_lines,
            start_col: 0,
            max_cols: MAX_LINE_SLICE_BYTES,
            cursor_offset: None,
        },
    )
}

/// Reads only the requested visible line slice, without whole-document reads.
#[cfg(test)]
pub(crate) fn visible_editor_lines(
    buffer: &TextBuffer,
    path: &str,
    max_lines: u64,
) -> Result<Vec<EditorLineView>, String> {
    visible_editor_lines_from(buffer, path, 0, max_lines)
}

/// Recovers multiline lexer state using the 128-line checkpoint cache (zero 512-line lookback).
fn recover_lexer_state(
    buffer: &TextBuffer,
    path: &str,
    language_override: Option<LanguageResolution>,
    start_line: u64,
    cursor_in_window: bool,
) -> LexerState {
    if start_line == 0 {
        return LexerState::INITIAL;
    }
    let Some(language) = resolve_language(path, language_override) else {
        return LexerState::INITIAL;
    };
    fast_checkpoint::recover_lexer_state_cached(buffer, language, start_line, cursor_in_window)
}

/// Bounded line slice paired with its exact starting byte offset and grapheme column.
pub(crate) struct LineSlice {
    pub(crate) text: String,
    pub(crate) slice_applied: bool,
    pub(crate) slice_start_byte: u64,
    pub(crate) slice_start_col: usize,
}

/// Reads at most `MAX_LINE_SLICE_BYTES` from one physical line anchored at `start_col`.
///
/// Every visible line resolves `start_col` independently in grapheme columns so wrapped-free
/// horizontal scrolling keeps all rows aligned across ASCII, CJK, and emoji content.
pub(crate) fn read_line_slice(
    buffer: &TextBuffer,
    index: u64,
    start_col: usize,
    max_cols: usize,
    cursor_offset: Option<u64>,
) -> Result<LineSlice, String> {
    let start = buffer
        .line_to_offset(index)
        .map_err(|error| format!("line {} offset failed: {error}", index + 1))?;
    let end = match buffer.line_to_offset(index.saturating_add(1)) {
        Ok(offset) => offset,
        Err(kode_buffer::BufferError::IndexPending) => {
            return Err(format!("line {} end offset pending", index + 1));
        }
        Err(_) => ByteOffset(buffer.len()),
    };
    let line_bytes = end.0.saturating_sub(start.0);
    if line_bytes <= MAX_LINE_SLICE_BYTES as u64 {
        let bytes = buffer
            .read_range(start, end)
            .map_err(|error| format!("line {} read failed: {error}", index + 1))?;
        let text = String::from_utf8_lossy(&bytes);
        return Ok(LineSlice {
            text: text.trim_end_matches(['\r', '\n']).to_string(),
            slice_applied: false,
            slice_start_byte: start.0,
            slice_start_col: 0,
        });
    }
    // Trim trailing CR/LF before resolving grapheme columns on oversized lines.
    let tail_start = end.0.saturating_sub(2).max(start.0);
    let trimmed_eol = buffer
        .read_range(ByteOffset(tail_start), end)
        .map(|tail| {
            tail.iter()
                .rev()
                .take_while(|b| **b == b'\n' || **b == b'\r')
                .count() as u64
        })
        .unwrap_or(0);
    let content_end = end.0.saturating_sub(trimmed_eol);
    let (slice_start, slice_start_col) =
        offset_at_grapheme_col(buffer, start.0, content_end, start_col);
    if slice_start >= content_end {
        return Ok(LineSlice {
            text: String::new(),
            slice_applied: true,
            slice_start_byte: content_end,
            slice_start_col,
        });
    }
    let mut read_start = slice_start;
    let mut max_window = max_cols.saturating_mul(8).clamp(512, MAX_LINE_SLICE_BYTES) as u64;
    let mut single_cluster_end = None;
    if let Some(offset) = cursor_offset
        && offset >= slice_start
        && offset <= content_end
        && offset.saturating_sub(slice_start) > max_window
    {
        max_window = MAX_LINE_SLICE_BYTES as u64;
        if offset.saturating_sub(read_start) > max_window {
            let raw_target = offset.saturating_sub(max_window).max(slice_start);
            read_start = ceil_grapheme_boundary(buffer, slice_start, raw_target, offset);
            if read_start >= offset && offset > slice_start {
                // Keep the cursor-adjacent cluster intact under the bounded single-cluster allowance.
                read_start = prev_editing_boundary(buffer, offset).max(slice_start);
                if offset.saturating_sub(read_start) > max_window {
                    single_cluster_end =
                        Some(offset.min(read_start.saturating_add(MAX_SINGLE_CLUSTER_BYTES)));
                }
            }
        }
    }
    let slice_end = single_cluster_end
        .unwrap_or_else(|| read_start.saturating_add(max_window))
        .min(content_end);
    let bytes = buffer
        .read_range(ByteOffset(read_start), ByteOffset(slice_end))
        .map_err(|error| format!("line {} slice read failed: {error}", index + 1))?;
    let (trimmed, lead_skip) = trim_to_utf8_boundaries(&bytes);
    Ok(LineSlice {
        text: trimmed.trim_end_matches(['\r', '\n']).to_string(),
        slice_applied: true,
        slice_start_byte: read_start.saturating_add(lead_skip as u64),
        slice_start_col,
    })
}

/// Drops partial leading/trailing UTF-8 continuation bytes and returns leading bytes skipped.
fn trim_to_utf8_boundaries(bytes: &[u8]) -> (String, usize) {
    let mut start = 0_usize;
    while start < bytes.len() && (bytes[start] & 0b1100_0000) == 0b1000_0000 {
        start += 1;
    }
    let slice = &bytes[start..];
    let text = match std::str::from_utf8(slice) {
        Ok(valid) => valid.to_string(),
        Err(error) => {
            let valid_up_to = error.valid_up_to();
            String::from_utf8_lossy(&slice[..valid_up_to]).to_string()
        }
    };
    (text, start)
}

/// Computes `FastLexer` fallback spans for missing lines using the bounded per-line cache.
fn compute_fallback_spans(
    buffer: &TextBuffer,
    path: &str,
    language_override: Option<LanguageResolution>,
    start_line: u64,
    slices: &[(u64, LineSlice)],
    cached_spans: &[Option<Vec<SyntaxSpanView>>],
    cursor_in_window: bool,
) -> Result<Vec<Vec<SyntaxSpanView>>, String> {
    let Some(last_missing) = cached_spans.iter().rposition(Option::is_none) else {
        return Ok(Vec::new());
    };
    let language = resolve_language(path, language_override);
    let doc_id = buffer.id().raw();
    let source_gen = buffer.source_generation().raw();
    let mut state =
        recover_lexer_state(buffer, path, language_override, start_line, cursor_in_window);
    let mut scratch = Vec::new();
    let mut spans = Vec::with_capacity(slices.len());
    for (pos, (line_idx, slice)) in slices.iter().enumerate() {
        if pos > last_missing {
            spans.push(Vec::new());
            continue;
        }
        if slice.slice_applied {
            let mut local_state = LexerState::INITIAL;
            spans.push(syntax_line_for(
                path,
                language_override,
                &slice.text,
                &mut local_state,
            )?);
            continue;
        }
        if cached_spans.get(pos).is_some_and(Option::is_some) {
            // Advance multiline lexer state without re-normalizing spans already owned by Tree-sitter.
            line_span_cache::advance_state_cached(
                doc_id,
                source_gen,
                language,
                *line_idx,
                &slice.text,
                &mut state,
                &mut scratch,
            );
            spans.push(Vec::new());
            continue;
        }
        spans.push(line_span_cache::lex_line_cached(
            doc_id,
            source_gen,
            language,
            *line_idx,
            &slice.text,
            &mut state,
            &mut scratch,
        )?);
    }
    Ok(spans)
}

/// Projects one line with the built-in `FastLexer` only; Tree-sitter runs on the worker thread.
pub(crate) fn syntax_line(
    path: &str,
    text: &str,
    state: &mut LexerState,
) -> Result<Vec<SyntaxSpanView>, String> {
    syntax_line_for(path, None, text, state)
}

/// Projects one line honoring an optional per-tab language override.
pub(crate) fn syntax_line_for(
    path: &str,
    language_override: Option<LanguageResolution>,
    text: &str,
    state: &mut LexerState,
) -> Result<Vec<SyntaxSpanView>, String> {
    let language = resolve_language(path, language_override);
    let mut highlights = Vec::new();
    if let Some(lexer) = language.map(FastLexer::new) {
        *state = lexer.tokenize_line_capped(text, *state, &mut highlights);
    }
    grapheme_safe_spans(text, &highlights, language, false)
}

/// Combines `HighlightCache` and LSP `SemanticTokenOverlay` for revision-gated syntax merging.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct HighlightSession {
    pub(crate) cache: kode_editor::HighlightCache,
    pub(crate) semantic_overlay: kode_editor::syntax::SemanticTokenOverlay,
}

/// Converts lexer or Tree-sitter tokens to cluster-safe semantic spans via the role mapper.
fn grapheme_safe_spans(
    text: &str,
    highlights: &[kode_editor::HighlightSpan],
    language: Option<Language>,
    from_treesitter: bool,
) -> Result<Vec<SyntaxSpanView>, String> {
    let mut semantic = roles::role_spans(text, highlights, language, from_treesitter);
    normalize_clusters(text, &mut semantic)
}

/// Assigns whole grapheme clusters using an O(N + M) moving cursor over sorted spans.
pub(in crate::workbench_app::syntax) fn normalize_clusters(
    text: &str,
    semantic: &mut [SemanticSpan],
) -> Result<Vec<SyntaxSpanView>, String> {
    if semantic.is_empty() {
        if text.is_empty() {
            return Ok(Vec::new());
        }
        return Ok(vec![SyntaxSpanView {
            start_byte: 0,
            end_byte: u32::try_from(text.len())
                .map_err(|_| "visible line exceeds the TextPaintSpan offset domain".to_string())?,
            kind: SyntaxKind::Body,
        }]);
    }
    semantic.sort_by_key(|span| (span.start, span.priority));
    if fast_checkpoint::is_ascii_grapheme_fast(text) {
        return fast_checkpoint::normalize_ascii_spans(text, semantic);
    }
    let boundaries = compute_grapheme_boundaries(text);
    let mut spans: Vec<SyntaxSpanView> = Vec::new();
    let mut cursor = 0_usize;
    let mut active: Vec<SemanticSpan> = Vec::new();
    for pair in boundaries.windows(2) {
        let start = pair[0];
        let end = pair[1];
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
            last.end_byte = u32::try_from(end)
                .map_err(|_| "visible line exceeds the TextPaintSpan offset domain".to_string())?;
            continue;
        }
        spans.push(SyntaxSpanView {
            start_byte: u32::try_from(start)
                .map_err(|_| "visible line exceeds the TextPaintSpan offset domain".to_string())?,
            end_byte: u32::try_from(end)
                .map_err(|_| "visible line exceeds the TextPaintSpan offset domain".to_string())?,
            kind,
        });
    }
    Ok(spans)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod worker_tests;
