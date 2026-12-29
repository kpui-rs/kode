// @author kongweiguang
#![deny(unsafe_code)]

//! Token-aware full-document brace folding using `FastLexer` (ignores strings, raw strings, comments).

use crate::syntax::{FastLexer, Language, TOKEN_COMMENT, TOKEN_STRING};
use crate::LexerState;

use super::{FoldKind, FoldRegion, FoldingMap};

/// Scans `source` with `FastLexer` to discover brace regions without allocating a grammar engine.
///
/// Falls back to indentation folding when `language` is `None` or no brace regions exist.
#[must_use]
pub(super) fn from_source_with_language(source: &str, language: Option<Language>) -> FoldingMap {
    let Some(lang) = language else {
        return FoldingMap::from_lines(source.split('\n'));
    };
    let lexer = FastLexer::new(lang);
    let mut state = LexerState::INITIAL;
    let mut spans = Vec::new();
    let mut brace_stack: Vec<u64> = Vec::new();
    let mut regions = Vec::new();
    let mut line_count = 0_u64;
    for (idx, raw_line) in source.split('\n').enumerate() {
        let line_number = idx as u64;
        line_count = line_number.saturating_add(1);
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        spans.clear();
        state = lexer.tokenize_line_capped(line, state, &mut spans);
        let bytes = line.as_bytes();
        let mut span_idx = 0_usize;
        for (col, &b) in bytes.iter().enumerate() {
            if b != b'{' && b != b'}' {
                continue;
            }
            let col_u32 = col as u32;
            while spans
                .get(span_idx)
                .is_some_and(|s| s.end_byte <= col_u32)
            {
                span_idx += 1;
            }
            let hidden = spans.get(span_idx).is_some_and(|s| {
                s.start_byte <= col_u32
                    && col_u32 < s.end_byte
                    && matches!(s.token_kind, TOKEN_COMMENT | TOKEN_STRING)
            });
            if hidden {
                continue;
            }
            if b == b'{' {
                brace_stack.push(line_number);
            } else if let Some(start) = brace_stack.pop()
                && line_number > start.saturating_add(1)
            {
                regions.push(FoldRegion {
                    start_line: start,
                    end_line: line_number,
                    kind: FoldKind::Brace,
                    collapsed: false,
                });
            }
        }
    }
    while let Some(start) = brace_stack.pop() {
        if line_count > start.saturating_add(1) {
            regions.push(FoldRegion {
                start_line: start,
                end_line: line_count,
                kind: FoldKind::Brace,
                collapsed: false,
            });
        }
    }
    if regions.is_empty() {
        return FoldingMap::from_lines(source.split('\n'));
    }
    let mut map = FoldingMap {
        line_count,
        regions,
        visible_runs: Vec::new(),
        display_rows: line_count,
        revision: 0,
        sticky_cache: std::sync::OnceLock::new(),
    };
    map.regions
        .sort_by_key(|region| (region.start_line, region.end_line));
    map.regions.dedup_by(|left, right| {
        left.start_line == right.start_line && left.end_line == right.end_line
    });
    map.rebuild_projection();
    map
}
