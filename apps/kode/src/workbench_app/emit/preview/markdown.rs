// @author kongweiguang
#![deny(unsafe_code)]

//! Rich GFM Markdown preview emitter (`760px` column, code Copy pill, task checkboxes, `220px` TOC).

use kode_preview::{RichMarkdownBlock, TocItem};
use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, command_action, text_button};
use crate::workbench_app::messages::Command;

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
            let style = if *level <= 2 {
                context.styles.text.white
            } else {
                context.styles.text.accent
            };
            writer.text_styled(node, style, &clean);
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
                writer.text_styled(node.child(2), context.styles.syntax.body, code);
            });
        }
        RichMarkdownBlock::Table { headers, rows, .. } => {
            // Use FitContent height (`dock.commit_footer`) so tables stay compact with no blank gaps.
            writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
                if !headers.is_empty() {
                    let h = headers
                        .iter()
                        .map(|c| strip_inline_md(c))
                        .collect::<Vec<_>>()
                        .join(" │ ");
                    writer.text_styled(node.child(1), context.styles.text.title, &h);
                }
                for (r_idx, row) in rows.iter().take(64).enumerate() {
                    let line = row
                        .iter()
                        .map(|c| strip_inline_md(c))
                        .collect::<Vec<_>>()
                        .join(" │ ");
                    writer.text_styled(
                        node.child(10 + r_idx as u64),
                        context.styles.text.body,
                        &line,
                    );
                }
            });
        }
        RichMarkdownBlock::Image { alt, src, .. } => {
            let label = format!("[Image: {alt}] ({src})");
            writer.text_styled(node, context.styles.text.accent, &label);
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

/// Strips raw inline Markdown emphasis/code markers (`**`, `__`, `` ` ``) for clean display.
fn strip_inline_md(input: &str) -> String {
    input
        .replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .trim_start_matches('#')
        .trim()
        .to_owned()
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
        writer.text_static(node.child(1), context.styles.text.title, "目录 (TOC)");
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
        assert_eq!(clean_list_item_text("* [X] upper check", true), "upper check");
        assert_eq!(clean_list_item_text("[ ] bare task", true), "bare task");
        assert_eq!(clean_list_item_text("- **bold** bullet", false), "bold bullet");
        assert_eq!(clean_list_item_text("1. ordered item", false), "ordered item");
        assert_eq!(clean_list_item_text("-", false), "");
    }
}
