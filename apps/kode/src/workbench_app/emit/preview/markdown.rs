// @author kongweiguang
#![deny(unsafe_code)]

//! Rich GFM Markdown preview emitter with a single clean header, genuine pixel-offset scrolling
//! via clipped `LocalOffset`, reserved scrollbar gutter, and docked/floating TOC rail.

mod blocks;
mod inline_emit;

use std::collections::BTreeMap;

use kode_preview::{LinkKind, RichInline, RichMarkdownBlock, SvgValidation, TocItem};
use kpui::kit::LocalOffset;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};
use kpui::types::ImageKey;

use self::blocks::{
    emit_code_copy_chip, emit_grid_table, emit_highlighted_code_block, emit_markdown_image,
    emit_mermaid_card,
};
use self::inline_emit::emit_rich_inline;
use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{RenderContext, command_action, text_button};
use crate::workbench_app::emit::scrollbar::{
    SCROLLBAR_THUMB_INSET_PX, SCROLLBAR_TRACK_WIDTH_PX, compute_thumb,
};
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::preview_actions;

/// Document top origin matching `kode_preview::build_rich_markdown`.
const DOC_TOP_ORIGIN_PX: f32 = 16.0;
/// Minimum preview pane width that supports a side-by-side docked TOC rail without cramping text.
const DOCKED_TOC_MIN_PANE_W: f32 = 560.0;
/// Width of the docked or wide floating TOC rail.
const TOC_RAIL_WIDTH_PX: f32 = 200.0;
/// Upper overscan buffer (px) retained above the viewport so scrolling stays seamless.
const VIEWPORT_OVERSCAN_TOP_PX: f32 = 48.0;
/// Lower overscan buffer (px) retained below the viewport without exhausting the 768 KiB text cache.
const VIEWPORT_OVERSCAN_BOTTOM_PX: f32 = 96.0;

/// Input bundle for emitting the rich GFM Markdown preview pane.
pub(crate) struct MarkdownEmitProps<'a> {
    pub(crate) blocks: &'a [RichMarkdownBlock],
    pub(crate) toc: &'a [TocItem],
    pub(crate) active_toc: Option<usize>,
    pub(crate) scroll_y: f32,
    pub(crate) total_height_px: f32,
    pub(crate) toc_expanded: bool,
    pub(crate) toc_pinned: bool,
    pub(crate) copy_feedback_active: bool,
    pub(crate) local_images: &'a BTreeMap<String, ImageKey>,
    pub(crate) local_svgs: &'a BTreeMap<String, SvgValidation>,
}

/// Emits the single-header Markdown viewer with clipped pixel scrolling and collapsible TOC rail.
pub(crate) fn emit_markdown(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: &MarkdownEmitProps<'_>,
) {
    let ps = &context.styles.shell.preview;
    let pane_w = preview_pane_width(context);
    let view_h = (context.viewport.height.0 - 130.0).max(120.0);
    let show_toc = props.toc_expanded && !props.toc.is_empty();
    let dock_toc = show_toc && props.toc_pinned && pane_w >= DOCKED_TOC_MIN_PANE_W;
    let stream_w = if dock_toc {
        (pane_w - TOC_RAIL_WIDTH_PX).max(160.0)
    } else {
        pane_w
    };
    let scroll_y = if props.scroll_y.is_finite() {
        props.scroll_y.max(0.0)
    } else {
        0.0
    };

    writer.container(node, ps.surface, |writer| {
        emit_single_header(writer, context, node.child(1), props, pane_w);
        let body_row = node.child(4);
        writer.container(body_row, ps.body_row, |writer| {
            let viewport_node = node.child(2);
            writer.container(viewport_node, ps.stream_viewport, |writer| {
                let (first_idx, end_idx, first_y) =
                    visible_block_window(props.blocks, props.total_height_px, scroll_y, view_h);
                let content_offset_y = compute_scroll_offset_y(first_y, scroll_y);
                let content_node = viewport_node.child(1);
                writer.begin_container(content_node, ps.stream_content);
                let _ = LocalOffset::apply_fixed_width(writer, 0.0, content_offset_y, stream_w);
                for (idx, block) in props
                    .blocks
                    .iter()
                    .enumerate()
                    .take(end_idx)
                    .skip(first_idx)
                {
                    emit_block(
                        writer,
                        context,
                        content_node.child(10 + idx as u64),
                        idx,
                        block,
                        props,
                    );
                }
                writer.end();
        emit_preview_scrollbar(writer, context, viewport_node.child(50), props, stream_w, view_h);
            });
            if dock_toc {
                emit_toc_rail(writer, context, node.child(3), props.toc, props.active_toc, None, view_h);
            } else if show_toc {
                let float_w = (pane_w * 0.48).clamp(156.0, 224.0).min((pane_w - 16.0).max(120.0));
                let float_x = (pane_w - float_w - 10.0).max(4.0);
                emit_toc_rail(writer, context, node.child(3), props.toc, props.active_toc, Some((float_x, float_w)), view_h);
            }
        });
    });
}

fn emit_single_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: &MarkdownEmitProps<'_>,
    pane_w: f32,
) {
    let ps = &context.styles.shell.preview;
    writer.container(node, ps.header, |writer| {
        writer.container(node.child(1), context.styles.shell.frame.topbar_group, |writer| {
            writer.icon_source(node.child(2), KodeIcon::Preview.source(), context.styles.text.muted);
            writer.text_styled(node.child(3), context.styles.text.title, context.view.preview_label);
        });
        writer.container(node.child(4), ps.header_actions, |writer| {
            let toc_style = if props.toc_expanded { ps.header_chip_active } else { ps.header_chip };
            writer.begin_container(node.child(4).child(1), toc_style);
            writer.a11y(SemanticRole::Button, "TOC");
            writer.on_click(context.routes.preview_action.bind(preview_actions::encode_toggle_toc()));
            writer.text_styled(node.child(4).child(1).child(1), context.styles.text.inherit_sm, "TOC");
            writer.end();

            if props.toc_expanded && pane_w >= DOCKED_TOC_MIN_PANE_W {
                let pin_style = if props.toc_pinned { ps.header_chip_active } else { ps.header_chip };
                writer.begin_container(node.child(4).child(2), pin_style);
                writer.a11y(SemanticRole::Button, "Pin TOC");
                writer.on_click(context.routes.preview_action.bind(preview_actions::encode_pin_toc()));
                writer.text_styled(node.child(4).child(2).child(1), context.styles.text.inherit_sm, "Pin");
                writer.end();
            }

            let close_label = crate::workbench_app::i18n::tr("editor-preview-back-source");
            text_button(
                writer,
                node.child(4).child(3),
                context.styles.shell.controls.button_for(&close_label, false),
                &close_label,
                context.styles.text.body,
                command_action(context, Command::ClosePreview),
            );
        });
    });
}

fn preview_pane_width(context: &RenderContext<'_>) -> f32 {
    let full_w = crate::workbench_app::emit::editor::compute_editor_surface_width(context);
    if context.shell.preview_active {
        full_w.max(160.0)
    } else {
        ((full_w - 4.0) * 0.5).max(160.0)
    }
}

/// Computes the vertical translation applied to the first emitted block so every pixel delta
/// in `scroll_y` moves rendered Markdown smoothly inside the clipped viewport.
pub(super) fn compute_scroll_offset_y(first_block_y: f32, scroll_y: f32) -> f32 {
    let safe_first = if first_block_y.is_finite() { first_block_y } else { DOC_TOP_ORIGIN_PX };
    let safe_scroll = if scroll_y.is_finite() { scroll_y.max(0.0) } else { 0.0 };
    if safe_scroll == 0.0 {
        return 0.0;
    }
    safe_first - DOC_TOP_ORIGIN_PX - safe_scroll
}

/// Returns `(first_idx, end_idx, first_block_y)` for blocks intersecting the overscanned viewport.
fn visible_block_window(
    blocks: &[RichMarkdownBlock],
    total_height_px: f32,
    scroll_y: f32,
    view_h: f32,
) -> (usize, usize, f32) {
    let view_top = (scroll_y - VIEWPORT_OVERSCAN_TOP_PX).max(0.0);
    let view_bottom = scroll_y + view_h + VIEWPORT_OVERSCAN_BOTTOM_PX;
    let mut first_idx = None;
    let mut end_idx = 0_usize;
    let mut first_y = DOC_TOP_ORIGIN_PX;
    for (idx, block) in blocks.iter().enumerate() {
        let block_y = block_y_offset(block);
        let block_bottom = blocks
            .get(idx + 1)
            .map_or(total_height_px, block_y_offset)
            .max(block_y);
        if block_intersects_viewport(block_y, block_bottom, view_top, view_bottom) {
            if first_idx.is_none() {
                first_idx = Some(idx);
                first_y = block_y;
            }
            end_idx = idx + 1;
        } else if first_idx.is_some() {
            break;
        }
    }
    match first_idx {
        Some(start) => (start, end_idx, first_y),
        None => (0, 0, DOC_TOP_ORIGIN_PX),
    }
}

fn emit_preview_scrollbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: &MarkdownEmitProps<'_>,
    stream_w: f32,
    view_h: f32,
) {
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
    let track_x = (stream_w - SCROLLBAR_TRACK_WIDTH_PX - 2.0).max(0.0);
    writer.begin_container(node, context.styles.scrollbar.track);
    if !LocalOffset::apply_box(writer, track_x, 0.0, SCROLLBAR_TRACK_WIDTH_PX, view_h) {
        writer.end();
        return;
    }
    writer.begin_container(node.child(1), context.styles.scrollbar.thumb);
    let _ = LocalOffset::apply_fixed_height(
        writer,
        SCROLLBAR_THUMB_INSET_PX,
        thumb.top_px,
        thumb.height_px,
    );
    writer.end();
    writer.end();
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
                writer.begin_container(node, preview_styles.heading1_row);
                writer.on_click(context.routes.preview_action.bind(preview_actions::encode_jump_heading(*source_line)));
                emit_rich_inline(writer, node.child(1), inline, preview_styles.heading1, preview_styles);
                writer.end();
            } else {
                emit_rich_inline(writer, node, inline, preview_styles.heading(*level), preview_styles);
            }
        }
        RichMarkdownBlock::Paragraph { inline, .. } => {
            emit_clickable_inline_block(writer, context, node, inline, preview_styles.paragraph, preview_styles);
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
                emit_rich_inline(writer, node.child(1), inline, preview_styles.blockquote_text, preview_styles);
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
    let ps = &context.styles.shell.preview;
    writer.container(node, ps.code_card, |writer| {
        let header = node.child(1);
        writer.container(header, ps.code_header, |writer| {
            let lang_label = if language.is_empty() { "text" } else { language };
            writer.text_styled(header.child(1), context.styles.text.dim, lang_label);
            emit_code_copy_chip(writer, context, header.child(2), block_idx, copy_active);
        });
        writer.container(node.child(2), ps.code_body, |writer| {
            emit_highlighted_code_block(writer, node.child(2), language, code, &context.styles.syntax);
        });
    });
}

fn emit_list_item(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    meta: (bool, u64, u8, Option<bool>, u64),
    inline: &RichInline,
) {
    let (ordered, order_index, depth, task, source_line) = meta;
    let ps = &context.styles.shell.preview;
    let indent = "  ".repeat(usize::from(depth));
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
            writer.on_click(context.routes.preview_action.bind(preview_actions::encode_toggle_task(source_line)));
            writer.text_styled(node.child(1).child(1), marker_style, &marker);
            writer.end();
        } else {
            writer.container(node.child(1), ps.list_marker, |writer| {
                writer.text_styled(node.child(1).child(1), marker_style, &marker);
            });
        }
        emit_clickable_inline_block(writer, context, node.child(2), inline, ps.paragraph, ps);
    });
}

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

#[allow(clippy::too_many_arguments, reason = "Keeps docked and floating TOC rail geometry explicit")]
fn emit_toc_rail(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    toc: &[TocItem],
    active_toc: Option<usize>,
    floating: Option<(f32, f32)>,
    view_h: f32,
) {
    let ps = &context.styles.shell.preview;
    let rail_style = if floating.is_some() { ps.toc_floating } else { ps.toc_rail };
    writer.begin_container(node, rail_style);
    if let Some((float_x, float_w)) = floating {
        let max_h = (view_h - 16.0).max(120.0);
        let est_h = (36.0 + toc.len().min(20) as f32 * 24.0).min(max_h);
        let _ = LocalOffset::apply_box(writer, float_x, 8.0, float_w, est_h);
    }
    let toc_title = crate::workbench_app::i18n::tr("editor-preview-toc");
    writer.text_styled(node.child(1), context.styles.text.title, &toc_title);
    for (idx, item) in toc.iter().take(64).enumerate() {
        let indent = "  ".repeat(usize::from(item.level.saturating_sub(1)));
        let label = format!("{indent}{}", item.title);
        let is_active = active_toc == Some(idx);
        let row_style = if is_active { ps.toc_item_active } else { ps.toc_item };
        let text_style = if is_active { ps.toc_item_text_active } else { ps.toc_item_text };
        let row_node = node.child(10 + idx as u64);
        writer.begin_container(row_node, row_style);
        writer.a11y(SemanticRole::Button, &item.title);
        writer.on_click(context.routes.preview_action.bind(preview_actions::encode_jump_heading(item.source_line)));
        writer.text_styled(row_node.child(1), text_style, &label);
        writer.end();
    }
    writer.end();
}

fn block_intersects_viewport(block_y: f32, block_bottom: f32, view_top: f32, view_bottom: f32) -> bool {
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
