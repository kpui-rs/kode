// @author kongweiguang
#![deny(unsafe_code)]

//! Rich inline span emission (`bold`, `italic`, `strike`, `code` pill, underlined `link`)
//! using KPUI `TextPaintSpan` and `TextHighlight` without stripping Markdown styling.

use kode_preview::{
    INLINE_BOLD, INLINE_CODE, INLINE_ITALIC, INLINE_LINK, INLINE_STRIKE, RichInline,
};
use kpui::prelude::{
    NodeKey, SlotWriter, StyleId, TextHighlight, TextPaintSpan, validate_text_paint_spans,
};
use kpui::types::text_highlight::TextHighlightKind;
use kpui::types::text_span::compute_grapheme_boundaries;

use crate::workbench_app::chrome::layout::PreviewStyles;

/// Emits one [`RichInline`] run preserving bold, italic, strikethrough, inline code pills,
/// and underlined clickable link styling.
pub(super) fn emit_rich_inline(
    writer: &mut SlotWriter,
    node: NodeKey,
    inline: &RichInline,
    base_style: StyleId,
    styles: &PreviewStyles,
) {
    if inline.text.is_empty() {
        writer.text_static(node, base_style, "");
        return;
    }
    if inline.spans.is_empty() {
        writer.text_styled(node, base_style, &inline.text);
        return;
    }
    let mut paint_spans = Vec::with_capacity(inline.spans.len());
    let mut highlights = Vec::new();
    for span in &inline.spans {
        let Ok(start) = u32::try_from(span.start) else {
            continue;
        };
        let Ok(end) = u32::try_from(span.end) else {
            continue;
        };
        if start >= end {
            continue;
        }
        let fg = resolve_span_style(span.flags, styles);
        paint_spans.push(TextPaintSpan::new(start, end, fg));
        if span.has(INLINE_CODE)
            && let Ok(hl) =
                TextHighlight::new_checked(start, end, styles.inline_code_bg, TextHighlightKind::Background)
        {
            highlights.push(hl);
        } else if span.has(INLINE_STRIKE)
            && let Ok(hl) = TextHighlight::new_checked(
                start,
                end,
                styles.inline_strike_bg,
                TextHighlightKind::Background,
            )
        {
            highlights.push(hl);
        }
        if span.has(INLINE_LINK)
            && let Ok(hl) =
                TextHighlight::new_checked(start, end, styles.inline_link, TextHighlightKind::Underline)
        {
            highlights.push(hl);
        }
    }
    let bounds = compute_grapheme_boundaries(&inline.text);
    if !paint_spans.is_empty()
        && validate_text_paint_spans(&inline.text, &paint_spans, &bounds).is_ok()
    {
        writer.text_spans(node, &inline.text, &paint_spans, base_style);
        if !highlights.is_empty() {
            writer.text_highlights(&highlights);
        }
    } else {
        writer.text_styled(node, base_style, &inline.text);
    }
}

fn resolve_span_style(flags: u16, styles: &PreviewStyles) -> StyleId {
    let bold = flags & INLINE_BOLD != 0;
    let italic = flags & INLINE_ITALIC != 0;
    let strike = flags & INLINE_STRIKE != 0;
    let code = flags & INLINE_CODE != 0;
    let link = flags & INLINE_LINK != 0;
    if code {
        styles.inline_code
    } else if link && bold {
        styles.inline_link_bold
    } else if link {
        styles.inline_link
    } else if strike {
        styles.inline_strike
    } else if bold && italic {
        styles.inline_bold_italic
    } else if bold {
        styles.inline_bold
    } else if italic {
        styles.inline_italic
    } else {
        styles.paragraph
    }
}
