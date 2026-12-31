// @author kongweiguang
#![deny(unsafe_code)]

//! Rich inline span emission (`bold`, `italic`, `strike`, neutral `code` capsule, underlined `link`)
//! using KPUI `TextPaintSpan` and validated `TextHighlight` runs.

use kode_preview::{
    INLINE_BOLD, INLINE_CODE, INLINE_ITALIC, INLINE_LINK, INLINE_STRIKE, InlineLink, LinkKind,
    RichInline,
};
use kpui::kit::LocalOffset;
use kpui::prelude::{
    NodeKey, SemanticRole, SlotWriter, StyleId, TextHighlight, TextPaintSpan,
    validate_text_paint_spans,
};
use kpui::types::text_highlight::{TextHighlightKind, validate_text_highlights};
use kpui::types::text_span::compute_grapheme_boundaries;

use crate::workbench_app::chrome::layout::PreviewStyles;
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::font_metrics::text_width_px;
use crate::workbench_app::messages::preview_actions;

/// Maximum compact link chips rendered beneath a multi-link Markdown line.
const MAX_LINK_CHIPS: usize = 6;
/// Fraction of the preview base line height used to center `1px` strikethrough hairlines.
const STRIKE_LINE_Y_RATIO: f32 = 0.56;
/// Approximate line box ratio for `UiSans` wrapped preview paragraphs.
const PREVIEW_LINE_HEIGHT_RATIO: f32 = 1.42;

/// Target metadata for binding clicks on an emitted Markdown inline block.
#[derive(Clone, Copy)]
pub(super) struct InteractiveInlineTarget {
    pub(super) block_idx: usize,
    pub(super) source_line: u64,
    pub(super) base_style: StyleId,
}

/// Emits one clickable inline block routing `#anchor`, relative file, and external links.
///
/// Single-link lines bind directly on the text wrapper; multi-link lines also emit compact
/// link chips underneath so every destination stays individually clickable and inspectable.
pub(super) fn emit_interactive_inline(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    target: InteractiveInlineTarget,
    inline: &RichInline,
    ps: &PreviewStyles,
) {
    let InteractiveInlineTarget {
        block_idx,
        source_line,
        base_style,
    } = target;
    let Some(first) = inline.links.first() else {
        writer.begin_container(node, ps.list_row);
        writer.on_click(
            context
                .routes
                .preview_action
                .bind(preview_actions::encode_jump_heading(source_line)),
        );
        emit_rich_inline(writer, node.child(1), inline, base_style, ps);
        writer.end();
        return;
    };
    if inline.links.len() == 1 {
        writer.begin_container(node, ps.list_row);
        writer.a11y(SemanticRole::Button, &link_a11y_label(inline, 0, first));
        writer.on_click(
            context
                .routes
                .preview_action
                .bind(preview_actions::encode_activate_link(block_idx, 0)),
        );
        emit_rich_inline(writer, node.child(1), inline, base_style, ps);
        writer.end();
        return;
    }
    writer.begin_container(node, ps.code_body);
    writer.begin_container(node.child(1), ps.list_row);
    writer.a11y(SemanticRole::Button, &link_a11y_label(inline, 0, first));
    writer.on_click(
        context
            .routes
            .preview_action
            .bind(preview_actions::encode_activate_link(block_idx, 0)),
    );
    emit_rich_inline(writer, node.child(1).child(1), inline, base_style, ps);
    writer.end();
    let chip_row = node.child(2);
    writer.container(chip_row, ps.link_chip_row, |writer| {
        for (link_idx, link) in inline.links.iter().take(MAX_LINK_CHIPS).enumerate() {
            let chip = chip_row.child(1 + link_idx as u64);
            let label = compact_link_chip_label(link);
            writer.begin_container(chip, ps.link_chip);
            writer.a11y(SemanticRole::Button, &link_a11y_label(inline, link_idx, link));
            writer.on_click(
                context
                    .routes
                    .preview_action
                    .bind(preview_actions::encode_activate_link(block_idx, link_idx)),
            );
            writer.text_styled(chip.child(1), ps.link_chip_text, &label);
            writer.end();
        }
    });
    writer.end();
}

/// Builds an accessible name combining the visible Markdown link text with its destination URL.
///
/// Screen readers and UI automation clients commonly match links by visible label (`"Open Notes"`,
/// `"Go Section 2"`) as well as target (`"notes.md"`, `"#section-2"`).
pub(super) fn link_a11y_label(inline: &RichInline, link_idx: usize, link: &InlineLink) -> String {
    let visible = visible_link_text(inline, link_idx);
    if !visible.is_empty() && visible != link.url {
        return match link.title.as_deref() {
            Some(title) if !title.is_empty() => format!("{visible} - {title} ({})", link.url),
            _ => format!("{visible} ({})", link.url),
        };
    }
    match link.title.as_deref() {
        Some(title) if !title.is_empty() => format!("{title} ({})", link.url),
        _ => link.url.clone(),
    }
}

/// Collects the rendered display text belonging to `link_idx` inside `inline.text`.
fn visible_link_text(inline: &RichInline, link_idx: usize) -> String {
    let Ok(target_idx) = u16::try_from(link_idx) else {
        return String::new();
    };
    let mut out = String::new();
    for span in &inline.spans {
        if span.link_index != Some(target_idx) {
            continue;
        }
        if span.start < span.end
            && span.end <= inline.text.len()
            && inline.text.is_char_boundary(span.start)
            && inline.text.is_char_boundary(span.end)
        {
            out.push_str(&inline.text[span.start..span.end]);
        }
    }
    out.trim().to_owned()
}

fn compact_link_chip_label(link: &InlineLink) -> String {
    let raw = match link.kind {
        LinkKind::Anchor => link.url.as_str(),
        LinkKind::LocalFile => link.url.rsplit('/').next().unwrap_or(&link.url),
        LinkKind::External => link
            .url
            .strip_prefix("https://")
            .or_else(|| link.url.strip_prefix("http://"))
            .unwrap_or(&link.url)
            .split('/')
            .next()
            .unwrap_or(&link.url),
    };
    let mut out = String::new();
    for (idx, ch) in raw.chars().enumerate() {
        if idx >= 28 {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        link.url.clone()
    } else {
        out
    }
}

/// Emits one [`RichInline`] run preserving bold, italic, strikethrough, neutral monospace
/// inline code capsules (never link-blue underlined), and underlined clickable links.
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
        if span.start >= span.end
            || span.end > inline.text.len()
            || !inline.text.is_char_boundary(span.start)
            || !inline.text.is_char_boundary(span.end)
        {
            continue;
        }
        let Ok(start) = u32::try_from(span.start) else {
            continue;
        };
        let Ok(end) = u32::try_from(span.end) else {
            continue;
        };
        let fg = resolve_span_style(span.flags, styles);
        paint_spans.push(TextPaintSpan::new(start, end, fg));
        if span.has(INLINE_CODE) {
            // Render inline code strictly as a subtle neutral capsule with no link underline.
            if let Ok(hl) = TextHighlight::new_checked(
                start,
                end,
                styles.inline_code_bg,
                TextHighlightKind::Background,
            ) {
                highlights.push(hl);
            }
            continue;
        }
        if span.has(INLINE_STRIKE)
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
            && let Ok(hl) = TextHighlight::new_checked(
                start,
                end,
                styles.inline_link,
                TextHighlightKind::Underline,
            )
        {
            highlights.push(hl);
        }
    }
    let bounds = compute_grapheme_boundaries(&inline.text);
    if !paint_spans.is_empty()
        && validate_text_paint_spans(&inline.text, &paint_spans, &bounds).is_ok()
    {
        emit_validated_inline_run(writer, node, inline, &paint_spans, &highlights, base_style, styles);
    } else {
        writer.text_styled(node, base_style, &inline.text);
    }
}

/// Emits pre-validated inline text spans, highlights, and optional strikethrough hairlines.
fn emit_validated_inline_run(
    writer: &mut SlotWriter,
    node: NodeKey,
    inline: &RichInline,
    paint_spans: &[TextPaintSpan],
    highlights: &[TextHighlight],
    base_style: StyleId,
    styles: &PreviewStyles,
) {
    let valid_hl = !highlights.is_empty()
        && validate_text_highlights(inline.text.len(), highlights).is_ok();
    let strike_segments = collect_strike_segments(inline);
    if strike_segments.is_empty() {
        writer.text_spans(node, &inline.text, paint_spans, base_style);
        if valid_hl {
            writer.text_highlights(highlights);
        }
        return;
    }
    writer.begin_container(node, styles.inline_strike_wrap);
    writer.text_spans(node.child(1), &inline.text, paint_spans, base_style);
    if valid_hl {
        writer.text_highlights(highlights);
    }
    emit_strike_hairlines(writer, node, &inline.text, &strike_segments, styles);
    writer.end();
}

/// Collects merged UTF-8 byte ranges for non-code strikethrough spans in ascending order.
pub(super) fn collect_strike_segments(inline: &RichInline) -> Vec<(usize, usize)> {
    let mut segments: Vec<(usize, usize)> = Vec::new();
    for span in &inline.spans {
        if !span.has(INLINE_STRIKE) || span.has(INLINE_CODE) {
            continue;
        }
        if span.start >= span.end
            || span.end > inline.text.len()
            || !inline.text.is_char_boundary(span.start)
            || !inline.text.is_char_boundary(span.end)
        {
            continue;
        }
        if let Some(last) = segments.last_mut()
            && last.1 == span.start
        {
            last.1 = span.end;
        } else {
            segments.push((span.start, span.end));
        }
    }
    segments
}

/// Emits clipped parent-relative `1px` horizontal rules across the midpoint of strikethrough runs.
fn emit_strike_hairlines(
    writer: &mut SlotWriter,
    parent: NodeKey,
    text: &str,
    segments: &[(usize, usize)],
    styles: &PreviewStyles,
) {
    let font_px = tokens::font_scale().base().0;
    let strike_y = (font_px * PREVIEW_LINE_HEIGHT_RATIO * STRIKE_LINE_Y_RATIO).round();
    for (idx, &(start, end)) in segments.iter().enumerate() {
        let prefix = &text[..start];
        let segment = &text[start..end];
        let strike_x = text_width_px(prefix, font_px).round().max(0.0);
        let strike_w = text_width_px(segment, font_px).round().max(4.0);
        let rule_node = parent.child(100 + idx as u64);
        writer.begin_container(rule_node, styles.inline_strike_line);
        let _ = LocalOffset::apply_box(writer, strike_x, strike_y, strike_w, 1.0);
        writer.end();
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
