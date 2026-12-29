// @author kongweiguang
#![deny(unsafe_code)]

//! Rich GFM Markdown preview emitter (`H1..H6`, inline spans, real grid tables, Mermaid cards,
//! local images, ordered numbering, overlay scrollbar, and clickable active-highlighting TOC).

mod blocks;
mod inline_emit;

use std::collections::BTreeMap;

use kode_preview::{LinkKind, RichInline, RichMarkdownBlock, SvgValidation, TocItem};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};
use kpui::types::ImageKey;

use self::blocks::{
    emit_code_copy_chip, emit_grid_table, emit_highlighted_code_block, emit_markdown_image,
    emit_mermaid_card,
};
use self::inline_emit::emit_rich_inline;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::emit::scrollbar::{
    SCROLLBAR_TRACK_WIDTH_PX, compute_thumb, emit_overlay_scrollbar,
};

/// Input bundle for emitting the rich GFM Markdown preview pane.
pub(crate) struct MarkdownEmitProps<'a> {
    pub(crate) block_count: usize,
    pub(crate) blocks: &'a [RichMarkdownBlock],
    pub(crate) toc: &'a [TocItem],
    pub(crate) active_toc: Option<usize>,
    pub(crate) scroll_y: f32,
    pub(crate) total_height_px: f32,
    pub(crate) toc_expanded: bool,
    pub(crate) copy_feedback_active: bool,
    pub(crate) local_images: &'a BTreeMap<String, ImageKey>,
    pub(crate) local_svgs: &'a BTreeMap<String, SvgValidation>,
}

/// Emits the rich Markdown stream with proportional overlay scrollbar and clickable TOC rail.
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
    let ps = &context.styles.shell.preview;
    writer.container(node, ps.surface, |writer| {
        writer.container(node.child(1), ps.summary_bar, |writer| {
            writer.text_styled(node.child(1).child(1), context.styles.text.dim, &summary);
            writer.begin_container(node.child(1).child(2), context.styles.shell.git_diff.log_chip);
            writer.a11y(SemanticRole::Button, "TOC");
            writer.on_click(context.routes.preview_action.bind(crate::workbench_app::messages::preview_actions::encode_toggle_toc()));
            writer.text_styled(node.child(1).child(2).child(1), context.styles.text.inherit_sm, "TOC");
            writer.end();
            writer.begin_container(node.child(1).child(3), context.styles.shell.git_diff.log_chip);
            writer.a11y(SemanticRole::Button, "Pin TOC");
            writer.on_click(context.routes.preview_action.bind(crate::workbench_app::messages::preview_actions::encode_pin_toc()));
            writer.text_styled(node.child(1).child(3).child(1), context.styles.text.inherit_sm, "Pin");
            writer.end();
        });
        let body_row = node.child(4);
        writer.container(body_row, ps.body_row, |writer| {
            let col = node.child(2);
            writer.container(col, ps.stream, |writer| {
                // Window blocks by full vertical span so tall code/table/Mermaid blocks stay
                // visible while their top edge has scrolled past `scroll_y`.
                let view_top = (props.scroll_y - 120.0).max(0.0);
                let view_bottom = props.scroll_y + 1_200.0;
                for (idx, block) in props.blocks.iter().enumerate() {
                    let block_y = block_y_offset(block);
                    let block_bottom = props
                        .blocks
                        .get(idx + 1)
                        .map_or(props.total_height_px, block_y_offset)
                        .max(block_y);
                    if !block_intersects_viewport(block_y, block_bottom, view_top, view_bottom) {
                        continue;
                    }
                    emit_block(
                        writer,
                        context,
                        col.child(10 + idx as u64),
                        idx,
                        block,
                        props,
                    );
                }
            });
            emit_preview_scrollbar(writer, context, body_row.child(50), props);
            if props.toc_expanded && !props.toc.is_empty() {
                emit_toc_rail(writer, context, node.child(3), props.toc, props.active_toc);
            }
        });
    });
}

fn emit_preview_scrollbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: &MarkdownEmitProps<'_>,
) {
    let view_h = (context.viewport.height.0 - 160.0).max(120.0);
    let total = props.total_height_px.max(view_h);
    if total <= view_h + 1.0 {
        return;
    }
    let Some(thumb) = compute_thumb(
        props.scroll_y.max(0.0) as usize,
        view_h as usize,
        total as usize,
        view_h,
    ) else {
        return;
    };
    let full_w = crate::workbench_app::emit::editor::compute_editor_surface_width(context);
    let pane_w = if context.shell.preview_active {
        full_w
    } else {
        ((full_w - 4.0) * 0.5).max(160.0)
    };
    let track_x = (pane_w - SCROLLBAR_TRACK_WIDTH_PX - 2.0).max(0.0);
    emit_overlay_scrollbar(writer, &context.styles.scrollbar, node, thumb, track_x, view_h);
}

fn emit_block(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    block_idx: usize,
    block: &RichMarkdownBlock,
    props: &MarkdownEmitProps<'_>,
) {
    let preview_styles = &context.styles.shell.preview;
    match block {
        RichMarkdownBlock::Heading {
            level,
            inline,
            source_line,
            ..
        } => {
            if *level == 1 {
                writer.begin_container(node, preview_styles.list_row);
                writer.on_click(context.routes.jump_to_line.bind(*source_line));
                writer.text_styled(node.child(1), context.styles.text.accent, "▌");
                emit_rich_inline(
                    writer,
                    node.child(2),
                    inline,
                    preview_styles.heading1,
                    preview_styles,
                );
                writer.end();
            } else {
                emit_rich_inline(writer, node, inline, preview_styles.heading(*level), preview_styles);
            }
        }
        RichMarkdownBlock::Paragraph { inline, .. } => {
            emit_clickable_inline_block(
                writer,
                context,
                node,
                inline,
                preview_styles.paragraph,
                preview_styles,
            );
        }
        RichMarkdownBlock::ListItem {
            ordered,
            order_index,
            depth,
            inline,
            task,
            source_line,
            ..
        } => emit_list_item(
            writer,
            context,
            node,
            (*ordered, *order_index, *depth, *task, *source_line),
            inline,
        ),
        RichMarkdownBlock::Blockquote { inline, .. } => {
            writer.container(node, preview_styles.blockquote_box, |writer| {
                emit_rich_inline(
                    writer,
                    node.child(1),
                    inline,
                    preview_styles.blockquote_text,
                    preview_styles,
                );
            });
        }
        RichMarkdownBlock::CodeBlock { language, code, .. } => {
            emit_code_block_card(writer, context, node, block_idx, language, code, props.copy_feedback_active);
        }
        RichMarkdownBlock::Mermaid { raw, diagram, .. } => {
            emit_mermaid_card(writer, context, node, raw, diagram);
        }
        RichMarkdownBlock::Table {
            alignments,
            header_inlines,
            row_inlines,
            ..
        } => {
            emit_grid_table(writer, context, node, alignments, header_inlines, row_inlines);
        }
        RichMarkdownBlock::Image { alt, src, .. } => {
            emit_markdown_image(writer, context, node, alt, src, props.local_images, props.local_svgs);
        }
    }
}

fn emit_code_block_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    block_idx: usize,
    language: &str,
    code: &str,
    copy_active: bool,
) {
    let preview_styles = &context.styles.shell.preview;
    writer.container(node, preview_styles.code_card, |writer| {
        let header = node.child(1);
        writer.container(header, preview_styles.code_header, |writer| {
            let lang_label = if language.is_empty() {
                "text"
            } else {
                language
            };
            writer.text_styled(header.child(1), context.styles.text.dim, lang_label);
            emit_code_copy_chip(writer, context, header.child(2), block_idx, copy_active);
        });
        writer.container(node.child(2), preview_styles.code_body, |writer| {
            emit_highlighted_code_block(
                writer,
                node.child(2),
                language,
                code,
                &context.styles.syntax,
            );
        });
    });
}

/// Emits a list or task item preserving real ordered numbers (`1.`, `2.`, `3.`) and nesting depth.
fn emit_list_item(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    meta: (bool, u64, u8, Option<bool>, u64),
    inline: &RichInline,
) {
    let (ordered, order_index, depth, task, source_line) = meta;
    let ps = &context.styles.shell.preview;
    let indent = "  ".repeat(usize::from(depth) + 1);
    let marker = match task {
        Some(true) => format!("{indent}☑"),
        Some(false) => format!("{indent}☐"),
        None if ordered => format!("{indent}{}.", order_index.max(1)),
        None => format!("{indent}•"),
    };
    let marker_style = match task {
        Some(true) => context.styles.text.accent,
        Some(false) => context.styles.text.muted,
        None => context.styles.text.dim,
    };
    writer.container(node, ps.list_row, |writer| {
        if task.is_some() {
            writer.begin_container(node.child(1), context.styles.shell.editor.tab_close);
            writer.a11y(SemanticRole::CheckBox, &marker);
            writer.on_click(context.routes.preview_action.bind(crate::workbench_app::messages::preview_actions::encode_toggle_task(source_line)));
            writer.text_styled(node.child(1).child(1), marker_style, &marker);
            writer.end();
        } else {
            writer.text_styled(node.child(1), marker_style, &marker);
        }
        emit_clickable_inline_block(writer, context, node.child(2), inline, ps.paragraph, ps);
    });
}

/// Resolves a relative Markdown link against the active document's directory inside the workspace.
pub(super) fn resolve_relative_link_target(
    workspace_root: &str,
    active_path: &str,
    href: &str,
) -> Option<String> {
    use std::path::Path;
    if workspace_root.is_empty() {
        return None;
    }
    let root = Path::new(workspace_root);
    let md_dir = if active_path.is_empty() {
        root.to_path_buf()
    } else {
        let active = Path::new(active_path);
        let full = if active.is_absolute() {
            active.to_path_buf()
        } else {
            root.join(active)
        };
        full.parent().unwrap_or(root).to_path_buf()
    };
    kode_preview::resolve_local_markdown_link(root, &md_dir, href).map(|(rel, _)| rel)
}

/// Wires relative `.md` links through `open_file` (resolved from the active doc's directory)
/// and preserves rich inline span formatting.
fn emit_clickable_inline_block(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    inline: &RichInline,
    base_style: kpui::prelude::StyleId,
    ps: &crate::workbench_app::chrome::layout::PreviewStyles,
) {
    if let Some(link) = inline.primary_link()
        && link.kind == LinkKind::LocalFile
        && let Some(resolved_rel) =
            resolve_relative_link_target(context.workspace_root, &context.view.active_path, &link.url)
    {
        let path_id = context.intern(&resolved_rel);
        writer.begin_container(node, ps.list_row);
        writer.on_click(context.routes.open_file.bind(path_id));
        emit_rich_inline(writer, node.child(1), inline, base_style, ps);
        writer.end();
        return;
    }
    emit_rich_inline(writer, node, inline, base_style, ps);
}

fn emit_toc_rail(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    toc: &[TocItem],
    active_toc: Option<usize>,
) {
    let ps = &context.styles.shell.preview;
    writer.container(node, ps.toc_rail, |writer| {
        let toc_title = crate::workbench_app::i18n::tr("editor-preview-toc");
        writer.text_styled(node.child(1), context.styles.text.title, &toc_title);
        for (idx, item) in toc.iter().take(64).enumerate() {
            let indent = "  ".repeat(usize::from(item.level.saturating_sub(1)));
            let label = format!("{indent}{}", item.title);
            let is_active = active_toc == Some(idx);
            let row_style = if is_active {
                ps.toc_item_active
            } else {
                ps.toc_item
            };
            let text_style = if is_active {
                context.styles.text.accent
            } else {
                context.styles.text.muted
            };
            let row_node = node.child(10 + idx as u64);
            writer.begin_container(row_node, row_style);
            writer.a11y(SemanticRole::Button, &item.title);
            writer.on_click(context.routes.jump_to_line.bind(item.source_line));
            writer.text_styled(row_node.child(1), text_style, &label);
            writer.end();
        }
    });
}

fn block_intersects_viewport(
    block_y: f32,
    block_bottom: f32,
    view_top: f32,
    view_bottom: f32,
) -> bool {
    block_bottom >= view_top && block_y <= view_bottom
}

fn block_y_offset(block: &RichMarkdownBlock) -> f32 {
    match block {
        RichMarkdownBlock::Heading { y, .. }
        | RichMarkdownBlock::Paragraph { y, .. }
        | RichMarkdownBlock::ListItem { y, .. }
        | RichMarkdownBlock::Blockquote { y, .. }
        | RichMarkdownBlock::CodeBlock { y, .. }
        | RichMarkdownBlock::Mermaid { y, .. }
        | RichMarkdownBlock::Table { y, .. }
        | RichMarkdownBlock::Image { y, .. } => *y,
    }
}

#[cfg(test)]
mod tests;
