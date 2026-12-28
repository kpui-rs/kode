// @author kongweiguang
#![deny(unsafe_code)]

//! Rich GFM Markdown preview emitter (`760px` column, code Copy pill, task checkboxes, `220px` TOC).

use kode_editor::LexerState;
use kode_preview::{RichMarkdownBlock, TocItem};
use kpui::prelude::{NodeKey, SlotWriter, TextPaintSpan, validate_text_paint_spans};
use kpui::types::text_span::compute_grapheme_boundaries;

use crate::workbench_app::chrome::text::SyntaxStyles;
use crate::workbench_app::emit::common::{RenderContext, command_action, text_button};
use crate::workbench_app::messages::Command;
use crate::workbench_app::syntax::syntax_line;

/// Input bundle for emitting the rich GFM Markdown preview pane.
pub(crate) struct MarkdownEmitProps<'a> {
    pub(crate) block_count: usize,
    pub(crate) blocks: &'a [RichMarkdownBlock],
    pub(crate) toc: &'a [TocItem],
    pub(crate) scroll_y: f32,
    pub(crate) total_height_px: f32,
    pub(crate) toc_expanded: bool,
    pub(crate) copy_feedback_active: bool,
}

/// Emits the centered GFM Markdown stream (no 128-row cap) alongside the collapsible TOC rail.
pub(crate) fn emit_markdown(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: &MarkdownEmitProps<'_>,
) {
    let summary = format!(
        "{} blocks · {:.0}/{:.0} px · {} TOC",
        props.block_count,
        props.scroll_y,
        props.total_height_px,
        props.toc.len()
    );
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.text_styled(node.child(1), context.styles.text.dim, &summary);
        let col = node.child(2);
        writer.container(col, context.styles.shell.dock.body, |writer| {
            // Window visible blocks around `scroll_y` so 1,000+ line docs stay silky smooth.
            let view_top = (props.scroll_y - 120.0).max(0.0);
            let view_bottom = props.scroll_y + 1_200.0;
            for (idx, block) in props.blocks.iter().enumerate() {
                let block_y = block_y_offset(block);
                if block_y < view_top || block_y > view_bottom {
                    continue;
                }
                emit_block(
                    writer,
                    context,
                    col.child(10 + idx as u64),
                    block,
                    props.copy_feedback_active,
                );
            }
        });
        if props.toc_expanded && !props.toc.is_empty() {
            emit_toc_rail(writer, context, node.child(3), props.toc);
        }
    });
}

fn emit_block(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    block: &RichMarkdownBlock,
    copy_active: bool,
) {
    match block {
        RichMarkdownBlock::Heading { level, text, .. } => {
            let clean = strip_inline_md(text);
            let (style, label) = match level {
                1 => (context.styles.text.heading, format!("▌ {clean}")),
                2 => (context.styles.text.title, clean),
                _ => (context.styles.text.accent, format!("· {clean}")),
            };
            writer.text_styled(node, style, &label);
        }
        RichMarkdownBlock::Paragraph { text, .. } => {
            let clean = strip_inline_md(text);
            writer.text_styled(node, context.styles.text.body, &clean);
        }
        RichMarkdownBlock::ListItem {
            ordered,
            text,
            task,
            ..
        } => emit_list_item(writer, context, node, *ordered, text, *task),
        RichMarkdownBlock::Blockquote { text, .. } => {
            let label = format!("│ {}", strip_inline_md(text));
            writer.text_styled(node, context.styles.text.muted, &label);
        }
        RichMarkdownBlock::CodeBlock { language, code, .. } => {
            // Use FitContent height (`dock.commit_footer`) so cards never expand into empty voids.
            writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
                let header = node.child(1);
                writer.container(header, context.styles.shell.frame.fit_row, |writer| {
                    let lang_label = if language.is_empty() {
                        "text"
                    } else {
                        language.as_str()
                    };
                    writer.text_styled(header.child(1), context.styles.text.dim, lang_label);
                    let copy_label = if copy_active { "Copied" } else { "Copy" };
                    text_button(
                        writer,
                        header.child(2),
                        context.styles.shell.git_diff.log_chip,
                        copy_label,
                        context.styles.text.inherit_sm,
                        command_action(context, Command::Noop),
                    );
                });
                emit_highlighted_code_block(
                    writer,
                    node.child(2),
                    language,
                    code,
                    &context.styles.syntax,
                );
            });
        }
        RichMarkdownBlock::Table { headers, rows, .. } => {
            emit_aligned_table(writer, context, node, headers, rows);
        }
        RichMarkdownBlock::Image { alt, src, .. } => {
            let label = crate::workbench_app::i18n::tr_args(
                "editor-preview-image-alt",
                &[
                    ("alt", kode_core::i18n::ArgValue::Str(alt)),
                    ("src", kode_core::i18n::ArgValue::Str(src)),
                ],
            );
            writer.text_styled(node, context.styles.text.accent, &label);
        }
    }
}

/// Emits a fenced Markdown code block with stateful `FastLexer` syntax highlighting (`SY-03`).
fn emit_highlighted_code_block(
    writer: &mut SlotWriter,
    node: NodeKey,
    language: &str,
    code: &str,
    styles: &SyntaxStyles,
) {
    let lower = language.trim().to_ascii_lowercase();
    let ext = match lower.as_str() {
        "rust" | "rs" => "rs",
        "typescript" | "ts" | "tsx" => "ts",
        "javascript" | "js" | "jsx" => "js",
        "python" | "py" => "py",
        "json" | "jsonc" => "json",
        "toml" => "toml",
        "markdown" | "md" => "md",
        "yaml" | "yml" => "yaml",
        "html" => "html",
        "css" => "css",
        "sh" | "bash" | "shell" | "ps1" | "pwsh" => "sh",
        other if !other.is_empty() && other.bytes().all(|b| b.is_ascii_alphanumeric()) => other,
        _ => "",
    };
    if ext.is_empty() {
        writer.text_styled(node, styles.body, code);
        return;
    }
    let pseudo_path = format!("fence.{ext}");
    let mut lexer_state = LexerState::INITIAL;
    for (idx, line) in code.lines().take(256).enumerate() {
        let row_node = node.child(idx as u64);
        if line.is_empty() {
            writer.text_static(row_node, styles.body, "");
            continue;
        }
        let spans_opt = syntax_line(&pseudo_path, line, &mut lexer_state)
            .ok()
            .and_then(|raw| {
                if raw.is_empty() {
                    return None;
                }
                let mapped: Vec<TextPaintSpan> = raw
                    .iter()
                    .map(|s| TextPaintSpan::new(s.start_byte, s.end_byte, styles.get(s.kind)))
                    .collect();
                let bounds = compute_grapheme_boundaries(line);
                validate_text_paint_spans(line, &mapped, &bounds)
                    .ok()
                    .map(|()| mapped)
            });
        if let Some(spans) = spans_opt {
            writer.text_spans(row_node, line, &spans, styles.body);
        } else {
            writer.text_styled(row_node, styles.body, line);
        }
    }
}

/// Emits a list or GFM task item without duplicating checkbox or bullet markers.
fn emit_list_item(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    ordered: bool,
    text: &str,
    task: Option<bool>,
) {
    let clean = clean_list_item_text(text, task.is_some());
    if clean.is_empty() && task.is_none() {
        return;
    }
    let marker = match task {
        Some(true) => "☑",
        Some(false) => "☐",
        None if ordered => "1.",
        None => "•",
    };
    let label = format!("  {marker} {clean}");
    writer.text_styled(node, context.styles.text.body, &label);
}

/// Emits a compact Markdown table with padded column alignment and subtle divider rule.
fn emit_aligned_table(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    headers: &[String],
    rows: &[Vec<String>],
) {
    let clean_headers: Vec<String> = headers.iter().map(|c| strip_inline_md(c)).collect();
    let clean_rows: Vec<Vec<String>> = rows
        .iter()
        .take(64)
        .map(|row| row.iter().map(|c| strip_inline_md(c)).collect())
        .collect();
    let col_count = clean_headers
        .len()
        .max(clean_rows.iter().map(Vec::len).max().unwrap_or(0));
    let mut widths = vec![0_usize; col_count];
    for (i, cell) in clean_headers.iter().enumerate() {
        widths[i] = widths[i].max(display_cols(cell));
    }
    for row in &clean_rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(display_cols(cell));
        }
    }
    let fmt_row = |cells: &[String]| -> String {
        (0..col_count)
            .map(|i| {
                let text = cells.get(i).map_or("", String::as_str);
                let pad = widths[i].saturating_sub(display_cols(text));
                format!("{text}{}", " ".repeat(pad))
            })
            .collect::<Vec<_>>()
            .join(" │ ")
    };
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        if !clean_headers.is_empty() {
            writer.text_styled(
                node.child(1),
                context.styles.text.title,
                &fmt_row(&clean_headers),
            );
            let sep = widths
                .iter()
                .map(|w| "─".repeat((*w).max(3)))
                .collect::<Vec<_>>()
                .join("─┼─");
            writer.text_styled(node.child(2), context.styles.text.dim, &sep);
        }
        for (r_idx, row) in clean_rows.iter().enumerate() {
            writer.text_styled(
                node.child(10 + r_idx as u64),
                context.styles.text.body,
                &fmt_row(row),
            );
        }
    });
}

fn display_cols(text: &str) -> usize {
    text.chars()
        .map(|ch| if ch.is_ascii() { 1 } else { 2 })
        .sum()
}

/// Strips inline Markdown emphasis, code ticks, nested badge links, images, and raw URLs.
fn strip_inline_md(input: &str) -> String {
    let delinked = strip_md_links_and_badges(input);
    delinked
        .replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .trim_start_matches('#')
        .trim()
        .to_owned()
}

/// Rewrites `[![alt](img)](url)` -> `[alt]`, `![alt](img)` -> `[alt]`, and `[text](url)` -> `text`.
fn strip_md_links_and_badges(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("[![")
            && let Some(end_alt) = after.find("](")
            && let Some(after_img) = after[end_alt + 2..].find(")](")
        {
            let img_tail = &after[end_alt + 2 + after_img + 3..];
            if let Some(end_link) = img_tail.find(')') {
                let alt = &after[..end_alt];
                out.push('[');
                out.push_str(alt);
                out.push(']');
                rest = &img_tail[end_link + 1..];
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix("![")
            && let Some(end_alt) = after.find("](")
            && let Some(end_url) = after[end_alt + 2..].find(')')
        {
            let alt = &after[..end_alt];
            out.push('[');
            out.push_str(alt);
            out.push(']');
            rest = &after[end_alt + 2 + end_url + 1..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('[')
            && let Some(end_txt) = after.find("](")
            && let Some(end_url) = after[end_txt + 2..].find(')')
        {
            out.push_str(&after[..end_txt]);
            rest = &after[end_txt + 2 + end_url + 1..];
            continue;
        }
        if let Some(ch) = rest.chars().next() {
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        } else {
            break;
        }
    }
    out
}

/// Strips redundant Markdown list markers and task checkboxes so icons never double up.
fn clean_list_item_text(raw: &str, is_task: bool) -> String {
    let trimmed = raw.trim_start();
    let without_bullet = if let Some(rest) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
    {
        rest
    } else if matches!(trimmed, "-" | "*" | "+") {
        ""
    } else {
        let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0
            && matches!(trimmed.as_bytes().get(digits), Some(b'.' | b')'))
            && let Some(rest) = trimmed.get(digits + 1..)
        {
            rest.trim_start()
        } else {
            trimmed
        }
    };
    let without_task = if is_task {
        without_bullet
            .strip_prefix("[x]")
            .or_else(|| without_bullet.strip_prefix("[X]"))
            .or_else(|| without_bullet.strip_prefix("[ ]"))
            .map_or(without_bullet, str::trim_start)
    } else {
        without_bullet
    };
    strip_inline_md(without_task)
}

fn emit_toc_rail(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    toc: &[TocItem],
) {
    writer.container(node, context.styles.shell.dock.body, |writer| {
        let toc_title = crate::workbench_app::i18n::tr("editor-preview-toc");
        writer.text_styled(node.child(1), context.styles.text.title, &toc_title);
        for (idx, item) in toc.iter().take(64).enumerate() {
            let indent = "  ".repeat(usize::from(item.level.saturating_sub(1)));
            let label = format!("{indent}{}", item.title);
            writer.text_styled(
                node.child(10 + idx as u64),
                context.styles.text.muted,
                &label,
            );
        }
    });
}

fn block_y_offset(block: &RichMarkdownBlock) -> f32 {
    match block {
        RichMarkdownBlock::Heading { y, .. }
        | RichMarkdownBlock::Paragraph { y, .. }
        | RichMarkdownBlock::ListItem { y, .. }
        | RichMarkdownBlock::Blockquote { y, .. }
        | RichMarkdownBlock::CodeBlock { y, .. }
        | RichMarkdownBlock::Table { y, .. }
        | RichMarkdownBlock::Image { y, .. } => *y,
    }
}

#[cfg(test)]
mod tests {
    use super::clean_list_item_text;

    #[test]
    fn cleans_redundant_list_and_task_markers() {
        assert_eq!(clean_list_item_text("- [x] done item", true), "done item");
        assert_eq!(clean_list_item_text("- [ ] todo item", true), "todo item");
        assert_eq!(
            clean_list_item_text("* [X] upper check", true),
            "upper check"
        );
        assert_eq!(clean_list_item_text("[ ] bare task", true), "bare task");
        assert_eq!(
            clean_list_item_text("- **bold** bullet", false),
            "bold bullet"
        );
        assert_eq!(
            clean_list_item_text("1. ordered item", false),
            "ordered item"
        );
        assert_eq!(clean_list_item_text("-", false), "");
    }

    #[test]
    fn strips_nested_badges_images_and_links() {
        assert_eq!(
            super::strip_inline_md("[![License](https://img.shields.io/a)](https://example.com)"),
            "[License]"
        );
        assert_eq!(
            super::strip_inline_md("See [Docs](https://example.com/docs) and ![Logo](logo.png)"),
            "See Docs and [Logo]"
        );
    }

    #[test]
    fn fenced_code_block_tokenizes_rust_with_multiple_syntax_spans() {
        let mut state = kode_editor::LexerState::INITIAL;
        let line = "pub fn demo(x: usize) -> usize { let y = 42; x + y }";
        let spans = crate::workbench_app::syntax::syntax_line("fence.rs", line, &mut state)
            .unwrap_or_else(|e| panic!("syntax_line failed: {e}"));
        assert!(
            spans.len() >= 4,
            "expected multiple syntax spans, got {spans:?}"
        );
        let bounds = kpui::types::text_span::compute_grapheme_boundaries(line);
        let mapped: Vec<kpui::prelude::TextPaintSpan> = spans
            .iter()
            .map(|s| {
                kpui::prelude::TextPaintSpan::new(
                    s.start_byte,
                    s.end_byte,
                    kpui::prelude::StyleId(1),
                )
            })
            .collect();
        assert!(kpui::prelude::validate_text_paint_spans(line, &mapped, &bounds).is_ok());
    }
}
