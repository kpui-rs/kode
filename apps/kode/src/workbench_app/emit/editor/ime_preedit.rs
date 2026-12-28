// @author kongweiguang
#![deny(unsafe_code)]

//! Inline underlined IME preedit splicing for Editor, Search, Commit, and Terminal surfaces.

use kpui::prelude::{NodeKey, SlotWriter, StyleId, TextHighlight, TextHighlightKind};
use kpui::types::ImeComposition;
use kpui::types::text_span::compute_grapheme_boundaries;

use super::super::common::RenderContext;
use super::helpers::emit_styled_text_with_highlights;
use crate::workbench_app::emit::editor::highlight_styles::EditorHighlightStyles;
use crate::workbench_app::input::ime::{ImeClauseKind, ime_preedit_spans};
use crate::workbench_app::model::SyntaxSpanView;

/// Styles used to distinguish IME composition clause categories visually.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ImePreeditStyles {
    pub(crate) input_underline: StyleId,
    pub(crate) target_bg: StyleId,
    pub(crate) target_underline: StyleId,
    pub(crate) converted_underline: StyleId,
    pub(crate) error_squiggle: StyleId,
    pub(crate) caret: StyleId,
}

impl ImePreeditStyles {
    /// Builds clause styles directly from the active theme's Chrome + Highlight tokens.
    #[must_use]
    pub(crate) fn from_context(context: &RenderContext<'_>, hl: &EditorHighlightStyles) -> Self {
        Self {
            input_underline: context.styles.text.muted,
            target_bg: hl.selection_bg,
            target_underline: context.styles.text.accent,
            converted_underline: context.styles.text.body,
            error_squiggle: hl.diagnostic_error,
            caret: context.styles.shell.editor.caret,
        }
    }
}

/// Result of splicing uncommitted IME preedit text into a line or input field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SplicedPreedit {
    pub(crate) text: String,
    pub(crate) spans: Vec<SyntaxSpanView>,
    pub(crate) highlights: Vec<TextHighlight>,
}

/// Splices `ime` right at grapheme-safe `caret_byte` without mutating the underlying document.
#[must_use]
pub(crate) fn splice_inline_preedit(
    base_text: &str,
    base_spans: &[SyntaxSpanView],
    base_highlights: &[TextHighlight],
    caret_byte: usize,
    ime: &ImeComposition,
    styles: ImePreeditStyles,
) -> SplicedPreedit {
    let split = snap_grapheme(base_text, caret_byte);
    let preedit_len = ime.text.len();
    let mut text = String::with_capacity(base_text.len().saturating_add(preedit_len));
    text.push_str(&base_text[..split]);
    text.push_str(&ime.text);
    text.push_str(&base_text[split..]);

    let mut spans = Vec::with_capacity(base_spans.len().saturating_add(1));
    for span in base_spans {
        let s = span.start_byte as usize;
        let e = span.end_byte as usize;
        if e <= split {
            spans.push(*span);
        } else if s >= split {
            spans.push(SyntaxSpanView {
                start_byte: s.saturating_add(preedit_len) as u32,
                end_byte: e.saturating_add(preedit_len) as u32,
                kind: span.kind,
            });
        } else {
            if s < split {
                spans.push(SyntaxSpanView {
                    start_byte: s as u32,
                    end_byte: split as u32,
                    kind: span.kind,
                });
            }
            if split < e {
                spans.push(SyntaxSpanView {
                    start_byte: split.saturating_add(preedit_len) as u32,
                    end_byte: e.saturating_add(preedit_len) as u32,
                    kind: span.kind,
                });
            }
        }
    }

    let mut highlights = Vec::with_capacity(base_highlights.len().saturating_add(6));
    for hl in base_highlights {
        if hl.kind() == TextHighlightKind::Caret {
            continue;
        }
        let s = hl.start_byte() as usize;
        let e = hl.end_byte() as usize;
        let (ns, ne) = if e <= split {
            (s, e)
        } else if s >= split {
            (s.saturating_add(preedit_len), e.saturating_add(preedit_len))
        } else {
            (s, e.saturating_add(preedit_len))
        };
        if let Ok(shifted) = TextHighlight::new_checked(ns as u32, ne as u32, hl.style(), hl.kind())
        {
            highlights.push(shifted);
        }
    }

    push_clause_highlights(&mut highlights, split, ime, styles);
    let caret_in_preedit = ime.caret_range_utf8.end.min(preedit_len);
    let caret_pos = snap_grapheme(&text, split.saturating_add(caret_in_preedit));
    highlights.push(TextHighlight::caret(caret_pos as u32, styles.caret));

    SplicedPreedit {
        text,
        spans,
        highlights,
    }
}

/// Appends inline underlined IME preedit to a plain input field string (`Search`/`Commit`/`Terminal`).
#[must_use]
pub(crate) fn field_with_preedit(
    base_text: &str,
    ime: &ImeComposition,
    styles: ImePreeditStyles,
) -> (String, Vec<TextHighlight>) {
    let split = base_text.len();
    let mut text = String::with_capacity(split.saturating_add(ime.text.len()));
    text.push_str(base_text);
    text.push_str(&ime.text);
    let mut highlights = Vec::with_capacity(6);
    push_clause_highlights(&mut highlights, split, ime, styles);
    let caret_pos = snap_grapheme(
        &text,
        split.saturating_add(ime.caret_range_utf8.end.min(ime.text.len())),
    );
    highlights.push(TextHighlight::caret(caret_pos as u32, styles.caret));
    (text, highlights)
}

/// Borrowed row inputs for inline IME preedit emission in the Editor.
pub(crate) struct EditorPreeditRow<'a> {
    pub(crate) node: NodeKey,
    pub(crate) text: &'a str,
    pub(crate) spans: &'a [SyntaxSpanView],
    pub(crate) highlights: &'a [TextHighlight],
    pub(crate) local_cursor: Option<usize>,
    pub(crate) hl_styles: &'a EditorHighlightStyles,
}

/// Splices live inline IME preedit onto an editor row when Editor owns active composition.
pub(crate) fn try_emit_editor_row_preedit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: EditorPreeditRow<'_>,
) -> bool {
    if context.shell.active_input != crate::workbench_app::shell_state::ActiveInput::Editor {
        return false;
    }
    let (Some(caret), Some(ime)) = (
        row.local_cursor,
        context.ime_composition.filter(|c| !c.is_empty()),
    ) else {
        return false;
    };
    let styles = ImePreeditStyles::from_context(context, row.hl_styles);
    let spliced = splice_inline_preedit(row.text, row.spans, row.highlights, caret, ime, styles);
    emit_styled_text_with_highlights(
        writer,
        row.node,
        &spliced.text,
        &spliced.spans,
        &context.editor_font_tier.syntax,
        &spliced.highlights,
    );
    true
}

/// Splices inline IME preedit onto a terminal line at `cursor_byte` while preserving ANSI spans.
pub(crate) fn splice_terminal_preedit(
    base_text: &str,
    base_spans: &[kpui::prelude::TextPaintSpan],
    base_highlights: &[TextHighlight],
    cursor_byte: usize,
    ime: &ImeComposition,
    styles: ImePreeditStyles,
) -> (
    String,
    Vec<kpui::prelude::TextPaintSpan>,
    Vec<TextHighlight>,
) {
    let split = snap_grapheme(base_text, cursor_byte);
    let preedit_len = ime.text.len();
    let mut text = String::with_capacity(base_text.len().saturating_add(preedit_len));
    text.push_str(&base_text[..split]);
    text.push_str(&ime.text);
    text.push_str(&base_text[split..]);

    let mut spans = Vec::with_capacity(base_spans.len().saturating_add(1));
    for span in base_spans {
        let (s, e, st) = (span.start_byte(), span.end_byte(), span.style());
        let (su, eu) = (s as usize, e as usize);
        if eu <= split {
            spans.push(*span);
        } else if su >= split {
            spans.push(kpui::prelude::TextPaintSpan::new(
                su.saturating_add(preedit_len) as u32,
                eu.saturating_add(preedit_len) as u32,
                st,
            ));
        } else {
            if su < split {
                spans.push(kpui::prelude::TextPaintSpan::new(s, split as u32, st));
            }
            if split < eu {
                spans.push(kpui::prelude::TextPaintSpan::new(
                    split.saturating_add(preedit_len) as u32,
                    eu.saturating_add(preedit_len) as u32,
                    st,
                ));
            }
        }
    }

    let mut highlights = Vec::with_capacity(base_highlights.len().saturating_add(6));
    for hl in base_highlights {
        if hl.kind() == TextHighlightKind::Caret {
            continue;
        }
        let (s, e) = (hl.start_byte() as usize, hl.end_byte() as usize);
        let (ns, ne) = if e <= split {
            (s, e)
        } else if s >= split {
            (s.saturating_add(preedit_len), e.saturating_add(preedit_len))
        } else {
            (s, e.saturating_add(preedit_len))
        };
        if let Ok(shifted) = TextHighlight::new_checked(ns as u32, ne as u32, hl.style(), hl.kind())
        {
            highlights.push(shifted);
        }
    }
    push_clause_highlights(&mut highlights, split, ime, styles);
    let caret_pos = snap_grapheme(
        &text,
        split.saturating_add(ime.caret_range_utf8.end.min(preedit_len)),
    );
    highlights.push(TextHighlight::caret(caret_pos as u32, styles.caret));
    (text, spans, highlights)
}

/// Emits a single-line plain field with appended inline underlined IME preedit.
pub(crate) fn emit_field_with_preedit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    base_text: &str,
    base_style: StyleId,
    ime: &ImeComposition,
) {
    let styles = ImePreeditStyles::from_context(context, &context.styles.editor_highlights);
    let (display, highlights) = field_with_preedit(base_text, ime, styles);
    writer.text_styled(node, base_style, &display);
    if !highlights.is_empty() {
        writer.text_highlights(&highlights);
    }
}

/// Converts classified `ime_preedit_spans` clauses into validated `TextHighlight` runs.
fn push_clause_highlights(
    out: &mut Vec<TextHighlight>,
    origin: usize,
    ime: &ImeComposition,
    styles: ImePreeditStyles,
) {
    let mut cursor = origin;
    for clause in ime_preedit_spans(ime) {
        let end = cursor.saturating_add(clause.text.len());
        match clause.kind {
            ImeClauseKind::Input => {
                if let Ok(hl) = TextHighlight::new_checked(
                    cursor as u32,
                    end as u32,
                    styles.input_underline,
                    TextHighlightKind::Underline,
                ) {
                    out.push(hl);
                }
            }
            ImeClauseKind::Target => {
                if let Ok(bg) = TextHighlight::new_checked(
                    cursor as u32,
                    end as u32,
                    styles.target_bg,
                    TextHighlightKind::Background,
                ) {
                    out.push(bg);
                }
                if let Ok(ul) = TextHighlight::new_checked(
                    cursor as u32,
                    end as u32,
                    styles.target_underline,
                    TextHighlightKind::Underline,
                ) {
                    out.push(ul);
                }
            }
            ImeClauseKind::Converted => {
                if let Ok(hl) = TextHighlight::new_checked(
                    cursor as u32,
                    end as u32,
                    styles.converted_underline,
                    TextHighlightKind::Underline,
                ) {
                    out.push(hl);
                }
            }
            ImeClauseKind::Error => {
                if let Ok(hl) = TextHighlight::new_checked(
                    cursor as u32,
                    end as u32,
                    styles.error_squiggle,
                    TextHighlightKind::Squiggle,
                ) {
                    out.push(hl);
                }
            }
        }
        cursor = end;
    }
}

/// Snaps `byte` down to a valid grapheme boundary inside `text`.
fn snap_grapheme(text: &str, byte: usize) -> usize {
    let target = byte.min(text.len());
    let bounds = compute_grapheme_boundaries(text);
    let mut best = 0;
    for b in bounds {
        if b <= target {
            best = b;
        } else {
            break;
        }
    }
    best
}

/// Maps a 1-based physical caret line to its offset from the 0-based top display row.
///
/// Uses the shared `FoldingMap` display-row source (A7), snapping hidden lines to their enclosing
/// collapsed header so physical-minus-display subtraction cannot misplace a caret anchor across folds.
pub(crate) fn display_row_offset(
    cursor_line_1based: u64,
    scroll_top_row: u64,
    folding: &kode_editor::FoldingMap,
) -> u64 {
    let line0 = cursor_line_1based.saturating_sub(1);
    let caret_row = folding.display_row(line0).unwrap_or_else(|| {
        folding
            .regions()
            .iter()
            .find_map(|region| {
                (region.is_collapsed() && region.start_line() < line0 && line0 < region.end_line())
                    .then(|| folding.display_row(region.start_line()))
                    .flatten()
            })
            .unwrap_or(line0)
    });
    caret_row.saturating_sub(scroll_top_row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::model::SyntaxKind;

    fn test_styles() -> ImePreeditStyles {
        ImePreeditStyles {
            input_underline: StyleId(10),
            target_bg: StyleId(11),
            target_underline: StyleId(12),
            converted_underline: StyleId(13),
            error_squiggle: StyleId(14),
            caret: StyleId(15),
        }
    }

    #[test]
    fn splice_inline_preedit_shifts_spans_and_marks_clauses_and_caret() {
        let base = "let x = 1;";
        let spans = vec![
            SyntaxSpanView {
                start_byte: 0,
                end_byte: 3,
                kind: SyntaxKind::Keyword,
            },
            SyntaxSpanView {
                start_byte: 8,
                end_byte: 9,
                kind: SyntaxKind::Number,
            },
        ];
        let ime = ImeComposition::new(
            "nihao".to_owned(),
            2..5,
            vec![
                (0..2, ImeComposition::ATTR_INPUT),
                (2..5, ImeComposition::ATTR_TARGET_CONVERTED),
            ],
        );
        let spliced = splice_inline_preedit(base, &spans, &[], 4, &ime, test_styles());
        assert_eq!(spliced.text, "let nihao".to_owned() + "x = 1;");
        assert_eq!(spliced.spans[0].start_byte, 0);
        assert_eq!(spliced.spans[0].end_byte, 3);
        // Post-caret number span shifted right by "nihao".len() == 5.
        assert_eq!(spliced.spans[1].start_byte, 13);
        assert_eq!(spliced.spans[1].end_byte, 14);
        assert!(
            spliced
                .highlights
                .iter()
                .any(|h| h.kind() == TextHighlightKind::Underline
                    && h.start_byte() == 4
                    && h.end_byte() == 6)
        );
        assert!(
            spliced
                .highlights
                .iter()
                .any(|h| h.kind() == TextHighlightKind::Background
                    && h.start_byte() == 6
                    && h.end_byte() == 9)
        );
        assert!(
            spliced
                .highlights
                .iter()
                .any(|h| h.kind() == TextHighlightKind::Caret && h.start_byte() == 9)
        );
    }

    #[test]
    fn field_preedit_appends_cjk_composition_at_line_start_and_end() {
        let ime = ImeComposition::new(
            "你好".to_owned(),
            0..6,
            vec![(0..6, ImeComposition::ATTR_TARGET_CONVERTED)],
        );
        let (empty_disp, empty_hl) = field_with_preedit("", &ime, test_styles());
        assert_eq!(empty_disp, "你好");
        assert!(
            empty_hl
                .iter()
                .any(|h| h.kind() == TextHighlightKind::Underline)
        );
        assert!(
            empty_hl
                .iter()
                .any(|h| h.kind() == TextHighlightKind::Caret && h.start_byte() == 6)
        );

        let (prefix_disp, prefix_hl) = field_with_preedit("ab ", &ime, test_styles());
        assert_eq!(prefix_disp, "ab 你好");
        assert!(
            prefix_hl
                .iter()
                .any(|h| h.kind() == TextHighlightKind::Caret && h.start_byte() == 9)
        );
    }
}
