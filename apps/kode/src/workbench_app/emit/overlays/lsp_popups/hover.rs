// @author kongweiguang
#![deny(unsafe_code)]

//! Explicit-anchor hover card with diagnostics stacking, `FastLexer` syntax highlighting,
//! smooth line scrolling, and optional Quick Fix / Copy actions.

use std::borrow::Cow;

use kode_editor::{
    FastLexer, HighlightSpan, Language, LexerState, TOKEN_ATTRIBUTE, TOKEN_COMMENT,
    TOKEN_FUNCTION, TOKEN_KEYWORD, TOKEN_MARKDOWN_CODE, TOKEN_NUMBER, TOKEN_STRING, TOKEN_TAG,
    TOKEN_TYPE,
};
use kode_lsp::HoverBlock;
use kpui::kit::Anchored;
use kpui::prelude::{
    BoundAction, NodeKey, Point, Px, Rect, SemanticRole, Size, SlotWriter, StyleId, TextPaintSpan,
    validate_text_paint_spans,
};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::super::super::common::{RenderContext, command_action, key, text_button};
use super::super::context_menu::solve_anchor_point;
use super::LspPopupStyles;
use super::extra::compute_caret_popup_origin;
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::lsp_bridge::{ActiveHoverPopup, HoverAnchor};
use crate::workbench_app::messages::Command;

/// Maximum lines rendered inside one hover card viewport before scrolling.
pub(crate) const HOVER_VISIBLE_LINES: usize = 14;
/// Approximate prose wrap budget (in ASCII cell units) matching `LSP_HOVER_MAX_W` (`420px`).
const HOVER_PROSE_MAX_UNITS: usize = 56;
/// Upper bound on flattened accessible text emitted for one hover card.
const HOVER_A11Y_MAX_CHARS: usize = 2048;

/// Resolves hover anchor explicitly from [`HoverAnchor`] (fixes `Ctrl+Q` on `line >= 100`).
#[must_use]
pub(crate) fn resolve_hover_anchor_explicit(
    hover: &ActiveHoverPopup,
    caret: Point<Px>,
    line_h: f32,
    viewport: Size<Px>,
) -> Point<Px> {
    match hover.anchor {
        HoverAnchor::Caret => {
            let popup_size = Size::new(tokens::LSP_HOVER_MAX_W, tokens::LSP_HOVER_MAX_H);
            compute_caret_popup_origin(caret, line_h, popup_size, viewport)
        }
        HoverAnchor::Pixel(x, y) => Point::new(Px(x as f32), Px(y as f32)),
    }
}

/// Flattens structured hover blocks into individually scrollable display rows.
enum HoverRow<'a> {
    Banner {
        is_error: bool,
        code: Option<&'a str>,
        message: &'a str,
    },
    CodeLine {
        language: Option<&'a str>,
        line: &'a str,
        state_in: LexerState,
    },
    Prose(Cow<'a, str>),
}

/// Emits an edge-clamped hover card with diagnostic banners, syntax-highlighted code blocks,
/// and smooth line-level scrolling.
#[cfg(test)]
pub(crate) fn emit_hover_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    blocks: &[HoverBlock],
    anchor: Point<Px>,
    dismiss: BoundAction,
) {
    emit_hover_card_with_actions(writer, context, styles, blocks, anchor, dismiss, None, None);
}

/// Emits a hover card with optional Quick Fix and Copy action buttons in its header bar.
#[allow(
    clippy::too_many_arguments,
    reason = "Optional Quick Fix and Copy actions are independent from geometry and dismissal"
)]
pub(crate) fn emit_hover_card_with_actions(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    blocks: &[HoverBlock],
    anchor: Point<Px>,
    dismiss: BoundAction,
    quick_fix_action: Option<BoundAction>,
    copy_action: Option<BoundAction>,
) {
    if blocks.is_empty() {
        return;
    }
    let clamped = solve_anchor_point(
        Rect {
            origin: anchor,
            size: Size::new(Px(1.0), tokens::LSP_CARD_TRIGGER_H),
        },
        Size::new(tokens::LSP_HOVER_MAX_W, tokens::LSP_HOVER_MAX_H),
        context.viewport,
        context.shell.scale_factor,
    );
    let passive = context
        .lsp_bridge
        .is_some_and(|bridge| bridge.hover_card_is_passive());
    if !passive {
        let scrim = key("kode/lsp/hover/scrim");
        writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
        super::super::mark_scrim_a11y(writer);
        writer.on_click(dismiss);
    }
    let card = key("kode/lsp/hover/card");
    writer.begin_container(card, styles.card);
    let a11y_text = format_hover_a11y_text(blocks);
    if !a11y_text.is_empty() {
        writer.a11y(SemanticRole::Tooltip, &a11y_text);
        writer.a11y_value(&a11y_text);
    }
    writer.on_click(command_action(context, Command::Noop));
    Anchored::apply_offset(writer, clamped.x.0, clamped.y.0);

    let has_diagnostics = blocks
        .iter()
        .any(|b| matches!(b, HoverBlock::DiagnosticBanner { .. }));
    let rows = flatten_hover_rows(blocks);
    let scroll_line = context
        .lsp_bridge
        .map_or(0, |bridge| bridge.hover_scroll_offset());
    let max_scroll = rows.len().saturating_sub(HOVER_VISIBLE_LINES);
    let start = scroll_line.min(max_scroll);

    if (has_diagnostics && quick_fix_action.is_some())
        || copy_action.is_some()
        || rows.len() > HOVER_VISIBLE_LINES
    {
        emit_hover_header(
            writer,
            context,
            card.child(900),
            if has_diagnostics {
                quick_fix_action
            } else {
                None
            },
            copy_action,
            start,
            rows.len(),
        );
    }

    emit_hover_rows(writer, context, styles, card, &rows, start);
    writer.end();
    if !passive {
        writer.end();
    }
}

/// Emits the visible slice of flattened hover rows inside the card container.
fn emit_hover_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    card: NodeKey,
    rows: &[HoverRow<'_>],
    start: usize,
) {
    for (idx, row) in rows
        .iter()
        .skip(start)
        .take(HOVER_VISIBLE_LINES)
        .enumerate()
    {
        let node = card.child(1 + idx as u64);
        match row {
            HoverRow::Banner {
                is_error,
                code,
                message,
            } => {
                let (banner_style, icon, icon_style) = if *is_error {
                    (
                        styles.diag_error_banner,
                        crate::icons::KodeIcon::ErrorCircle,
                        context.styles.text.error,
                    )
                } else {
                    (
                        styles.diag_warn_banner,
                        crate::icons::KodeIcon::WarningTriangle,
                        context.styles.text.warn,
                    )
                };
                writer.container(node, banner_style, |writer| {
                    writer.icon_source(node.child(1), icon.source(), icon_style);
                    writer.text_styled(node.child(2), context.styles.text.body, message);
                    if let Some(tag) = code {
                        let badge = format!(" [{tag}]");
                        writer.text_styled(node.child(3), context.styles.text.dim, &badge);
                    }
                });
            }
            HoverRow::CodeLine {
                language,
                line,
                state_in,
            } => {
                writer.container(node, styles.code_block, |writer| {
                    emit_highlighted_code_line(writer, context, node.child(1), *language, line, *state_in);
                });
            }
            HoverRow::Prose(text) => {
                writer.text_styled(node, context.styles.text.muted, text);
            }
        }
    }
}

/// Emits Quick Fix, Copy, and scroll position indicators at the top of the hover card.
#[allow(
    clippy::too_many_arguments,
    reason = "Header renders independent optional action buttons and scroll state"
)]
fn emit_hover_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    quick_fix_action: Option<BoundAction>,
    copy_action: Option<BoundAction>,
    start: usize,
    total_rows: usize,
) {
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        if let Some(action) = quick_fix_action {
            let label = tr("cmd-diag-quick-fix-hint");
            text_button(
                writer,
                node.child(1),
                context.styles.shell.controls.button_for(&label, false),
                &label,
                context.styles.text.accent,
                action,
            );
        }
        if let Some(action) = copy_action {
            let label = tr("common-copy");
            text_button(
                writer,
                node.child(2),
                context.styles.shell.controls.button_for(&label, false),
                &label,
                context.styles.text.body,
                action,
            );
        }
        if total_rows > HOVER_VISIBLE_LINES {
            let end = (start + HOVER_VISIBLE_LINES).min(total_rows);
            let indicator = format!("{}-{end}/{total_rows}", start + 1);
            writer.text_styled(node.child(3), context.styles.text.dim, &indicator);
        }
    });
}

/// Flattens block slices into scrollable lines while preserving lexer state per code block.
fn flatten_hover_rows<'a>(blocks: &'a [HoverBlock]) -> Vec<HoverRow<'a>> {
    let mut rows = Vec::new();
    for block in blocks {
        match block {
            HoverBlock::DiagnosticBanner {
                is_error,
                code,
                message,
            } => {
                rows.push(HoverRow::Banner {
                    is_error: *is_error,
                    code: code.as_deref(),
                    message: message.as_str(),
                });
            }
            HoverBlock::CodeBlock { language, code } => {
                let lang = language.as_deref();
                let mut state = LexerState::default();
                let lexer = resolve_hover_lexer(lang);
                let mut scratch = Vec::new();
                for line in code.lines() {
                    rows.push(HoverRow::CodeLine {
                        language: lang,
                        line,
                        state_in: state,
                    });
                    if let Some(lexer) = lexer {
                        state = lexer.tokenize_line_capped(line, state, &mut scratch);
                        scratch.clear();
                    }
                }
            }
            HoverBlock::TextLine(text) => {
                for wrapped in wrap_prose_line(text, HOVER_PROSE_MAX_UNITS) {
                    rows.push(HoverRow::Prose(wrapped));
                }
            }
            _ => {}
        }
    }
    rows
}

/// Joins logical hover blocks (without markdown fences) into readable accessible text.
#[must_use]
pub(crate) fn format_hover_a11y_text(blocks: &[HoverBlock]) -> String {
    let mut parts = Vec::new();
    for block in blocks {
        match block {
            HoverBlock::DiagnosticBanner { code, message, .. } => {
                let text = match code {
                    Some(code) => format!("[{code}] {message}"),
                    None => message.clone(),
                };
                if !text.trim().is_empty() {
                    parts.push(text);
                }
            }
            HoverBlock::CodeBlock { code, .. } => {
                let trimmed = code.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_owned());
                }
            }
            HoverBlock::TextLine(line) => {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_owned());
                }
            }
            _ => {}
        }
    }
    let joined = parts.join("\n");
    if joined.chars().count() <= HOVER_A11Y_MAX_CHARS {
        joined
    } else {
        joined.chars().take(HOVER_A11Y_MAX_CHARS).collect()
    }
}

/// Estimates display width in ASCII cell units so CJK characters wrap inside the hover card.
fn prose_char_units(ch: char) -> usize {
    if ch.is_ascii() { 1 } else { 2 }
}

/// Word-wraps one prose line within `max_units`, splitting only tokens wider than the card.
fn wrap_prose_line(text: &str, max_units: usize) -> Vec<Cow<'_, str>> {
    let total_units: usize = text.chars().map(prose_char_units).sum();
    if total_units <= max_units {
        return vec![Cow::Borrowed(text)];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_units = 0_usize;
    for word in text.split_whitespace() {
        let word_units: usize = word.chars().map(prose_char_units).sum();
        if current_units == 0 {
            push_word_wrapped(&mut lines, &mut current, &mut current_units, word, max_units);
        } else if current_units + 1 + word_units <= max_units {
            current.push(' ');
            current.push_str(word);
            current_units += 1 + word_units;
        } else {
            lines.push(Cow::Owned(std::mem::take(&mut current)));
            current_units = 0;
            push_word_wrapped(&mut lines, &mut current, &mut current_units, word, max_units);
        }
    }
    if !current.is_empty() {
        lines.push(Cow::Owned(current));
    }
    if lines.is_empty() {
        lines.push(Cow::Borrowed(text));
    }
    lines
}

/// Appends one word to the current line, hard-breaking only when the word itself exceeds `max_units`.
fn push_word_wrapped<'a>(
    lines: &mut Vec<Cow<'a, str>>,
    current: &mut String,
    current_units: &mut usize,
    word: &str,
    max_units: usize,
) {
    for ch in word.chars() {
        let w = prose_char_units(ch);
        if *current_units > 0 && *current_units + w > max_units {
            lines.push(Cow::Owned(std::mem::take(current)));
            *current_units = 0;
        }
        current.push(ch);
        *current_units += w;
    }
}

/// Highlights one fenced code line using `kode_editor::FastLexer` when a language is known.
fn emit_highlighted_code_line(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    language: Option<&str>,
    line: &str,
    state_in: LexerState,
) {
    let Some(lexer) = resolve_hover_lexer(language) else {
        writer.text_styled(node, context.styles.text.body, line);
        return;
    };
    let mut raw_spans: Vec<HighlightSpan> = Vec::new();
    let _ = lexer.tokenize_line_capped(line, state_in, &mut raw_spans);
    if raw_spans.is_empty() {
        writer.text_styled(node, context.styles.text.body, line);
        return;
    }
    let paint_spans: Vec<TextPaintSpan> = raw_spans
        .iter()
        .map(|span| TextPaintSpan::new(span.start_byte, span.end_byte, token_style(span.token_kind, context)))
        .collect();
    let bounds = compute_grapheme_boundaries(line);
    if validate_text_paint_spans(line, &paint_spans, &bounds).is_ok() {
        writer.text_spans(node, line, &paint_spans, context.styles.syntax.body);
    } else {
        writer.text_styled(node, context.styles.text.body, line);
    }
}

/// Resolves a Markdown fence language tag into a `FastLexer` (defaults to Rust when untagged).
fn resolve_hover_lexer(language: Option<&str>) -> Option<FastLexer> {
    let tag = language.unwrap_or("rust").trim().to_ascii_lowercase();
    let lang = match tag.as_str() {
        "rs" | "rust" => Language::Rust,
        "ts" | "typescript" => Language::TypeScript,
        "tsx" => Language::Tsx,
        "js" | "javascript" | "jsx" => Language::JavaScript,
        "py" | "python" => Language::Python,
        "go" | "golang" => Language::Go,
        "json" | "jsonc" => Language::Json,
        "toml" => Language::Toml,
        "md" | "markdown" => Language::Markdown,
        "java" => Language::Java,
        "c" | "h" => Language::C,
        "cpp" | "cc" | "cxx" | "hpp" => Language::Cpp,
        "html" | "htm" => Language::Html,
        "css" => Language::Css,
        "yaml" | "yml" => Language::Yaml,
        "sh" | "bash" | "shell" | "zsh" => Language::Shell,
        "sql" => Language::Sql,
        _ => return None,
    };
    Some(FastLexer::new(lang))
}

/// Maps `kode_editor` token kinds onto the active theme's syntax `StyleId`.
fn token_style(kind: u16, context: &RenderContext<'_>) -> StyleId {
    let syn = &context.styles.syntax;
    match kind {
        TOKEN_COMMENT => syn.comment,
        TOKEN_KEYWORD => syn.keyword,
        TOKEN_TYPE => syn.type_,
        TOKEN_FUNCTION => syn.function,
        TOKEN_STRING => syn.string,
        TOKEN_NUMBER => syn.number,
        TOKEN_ATTRIBUTE => syn.attribute,
        TOKEN_TAG => syn.tag,
        TOKEN_MARKDOWN_CODE => syn.markdown_code,
        _ => syn.body,
    }
}
