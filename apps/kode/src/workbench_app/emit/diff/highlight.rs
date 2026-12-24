// @author kongweiguang

//! Grapheme-safe syntax highlighting and slim scrollbar helpers for the Diff viewer.

use kode_editor::LexerState;
use kpui::prelude::{NodeKey, SlotWriter, StyleId, TextPaintSpan, validate_text_paint_spans};
use kpui::types::text_span::compute_grapheme_boundaries;

use crate::workbench_app::chrome::layout::GitDiffStyles;
use crate::workbench_app::chrome::text::SyntaxStyles;
use crate::workbench_app::shell_state::ListViewport;
use crate::workbench_app::syntax::syntax_line;

/// Emits one code line using `FastLexer` syntax spans with safe plain-text fallback.
pub(super) fn emit_highlighted_code(
    writer: &mut SlotWriter,
    node: NodeKey,
    path: &str,
    text: &str,
    styles: &SyntaxStyles,
) {
    if text.is_empty() {
        writer.text_static(node, styles.body, "");
        return;
    }
    if let Some(spans) = build_paint_spans(path, text, styles) {
        writer.text_spans(node, text, &spans, styles.body);
    } else {
        writer.text_styled(node, styles.body, text);
    }
}

/// Tokenizes one clipped diff line and validates every grapheme cluster edge before paint.
fn build_paint_spans(path: &str, text: &str, styles: &SyntaxStyles) -> Option<Vec<TextPaintSpan>> {
    let mut state = LexerState::INITIAL;
    let source = syntax_line(path, text, &mut state).ok()?;
    if source.is_empty() {
        return None;
    }
    let spans: Vec<TextPaintSpan> = source
        .iter()
        .map(|span| TextPaintSpan::new(span.start_byte, span.end_byte, styles.get(span.kind)))
        .collect();
    let boundaries = compute_grapheme_boundaries(text);
    validate_text_paint_spans(text, &spans, &boundaries)
        .ok()
        .map(|()| spans)
}

/// Selects a top, middle, or bottom slim scrollbar track alignment from viewport progress.
pub(super) fn scrollbar_track_style(
    styles: &GitDiffStyles,
    viewport: ListViewport,
    track_px: f32,
) -> Option<StyleId> {
    let (top_px, thumb_px) = viewport.scrollbar_thumb(track_px)?;
    let travel = (track_px - thumb_px).max(1.0);
    let progress = (top_px / travel).clamp(0.0, 1.0);
    let track = if progress < 0.33 {
        styles.scroll_track_top
    } else if progress > 0.66 {
        styles.scroll_track_bot
    } else {
        styles.scroll_track_mid
    };
    Some(track)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::syntax::syntax_line;

    #[test]
    fn diff_syntax_line_produces_validated_rust_spans() {
        let mut state = LexerState::INITIAL;
        let line = "pub fn compute(x: usize) -> usize { x + 1 }";
        let source = syntax_line("demo.rs", line, &mut state)
            .unwrap_or_else(|e| panic!("syntax_line failed: {e}"));
        assert!(source.len() >= 3);
        let dummy = StyleId(1);
        let spans: Vec<TextPaintSpan> = source
            .iter()
            .map(|span| TextPaintSpan::new(span.start_byte, span.end_byte, dummy))
            .collect();
        let bounds = compute_grapheme_boundaries(line);
        validate_text_paint_spans(line, &spans, &bounds)
            .unwrap_or_else(|e| panic!("invalid spans: {e:?}"));
    }

    #[test]
    fn diff_syntax_line_handles_plain_text_and_cjk_safely() {
        let mut state = LexerState::INITIAL;
        let line = "你好世界 hello";
        let source = syntax_line("notes.txt", line, &mut state)
            .unwrap_or_else(|e| panic!("syntax_line failed: {e}"));
        assert_eq!(source.len(), 1);
        assert_eq!(source[0].end_byte as usize, line.len());
    }
}
