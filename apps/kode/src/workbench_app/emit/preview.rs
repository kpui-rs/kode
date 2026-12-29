// @author kongweiguang
#![deny(unsafe_code)]

//! Unified multimodal preview dispatcher delegating to Image/SVG, Markdown, and CSV/Hex emitters.

mod csv_hex;
mod image;
mod markdown;

use crate::icons::KodeIcon;
use kpui::prelude::{NodeKey, SlotWriter};

use super::common::{RenderContext, command_action, key, text_button};
use crate::workbench_app::messages::Command;
use crate::workbench_app::preview::PreviewSnapshot;

/// Emits the active preview surface. Markdown owns its single combined header bar;
/// non-Markdown previews keep the compact format header above their body.
pub(crate) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    snapshot: &PreviewSnapshot,
) {
    let node = key("kode/preview/surface");
    if let PreviewSnapshot::Markdown {
        doc,
        scroll_y,
        active_toc,
        toc_expanded,
        toc_pinned,
        copy_feedback_active,
        local_images,
        local_svgs,
    } = snapshot
    {
        writer.container(node, context.styles.shell.preview.surface, |writer| {
            markdown::emit_markdown(
                writer,
                context,
                node.child(2),
                &markdown::MarkdownEmitProps {
                    blocks: &doc.blocks,
                    toc: &doc.toc,
                    active_toc: *active_toc,
                    scroll_y: *scroll_y,
                    total_height_px: doc.total_height_px,
                    toc_expanded: *toc_expanded,
                    toc_pinned: *toc_pinned,
                    copy_feedback_active: *copy_feedback_active,
                    local_images,
                    local_svgs,
                },
            );
        });
        return;
    }
    writer.container(node, context.styles.shell.preview.surface, |writer| {
        emit_header(writer, context, node.child(1), context.view.preview_label);
        emit_non_markdown_body(writer, context, node.child(2), snapshot);
    });
}

#[cold]
#[inline(never)]
fn emit_non_markdown_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    body: NodeKey,
    snapshot: &PreviewSnapshot,
) {
    match snapshot {
        PreviewSnapshot::Markdown { .. } => {}
        PreviewSnapshot::Csv { row_count, row_offset, headers, rows, filter } => {
            csv_hex::emit_csv(writer, context, body, &csv_hex::CsvEmitProps {
                row_count: *row_count, row_offset: *row_offset, headers, rows, filter,
            });
        }
        PreviewSnapshot::Hex { total_bytes, offset, page_index, total_pages, lines, inspector } => {
            csv_hex::emit_hex(writer, context, body, &csv_hex::HexEmitProps {
                total_bytes: *total_bytes, offset: *offset, page_index: *page_index,
                total_pages: *total_pages, lines, inspector: inspector.as_ref(),
            });
        }
        PreviewSnapshot::Image { draw_op, image_key, format, bitmaps_released } => {
            image::emit_image(writer, context, body, draw_op, *image_key, format, *bitmaps_released);
        }
        PreviewSnapshot::Svg { validation, primitive_count, zoom, backdrop } => {
            image::emit_svg(writer, context, body, *validation, *primitive_count, *zoom, *backdrop);
        }
        PreviewSnapshot::Error(card) => image::emit_error_card(writer, context, body, card),
    }
}

/// Emits the compact preview header showing format label and an explicit return-to-source button.
fn emit_header(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, label: &str) {
    writer.container(node, context.styles.shell.preview.header, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.frame.topbar_group,
            |writer| {
                writer.icon_source(node.child(2), KodeIcon::Preview.source(), context.styles.text.muted);
                writer.text_styled(node.child(3), context.styles.text.title, label);
            },
        );
        let close_label = crate::workbench_app::i18n::tr("editor-preview-back-source");
        text_button(
            writer,
            node.child(4),
            context.styles.shell.controls.button_for(&close_label, false),
            &close_label,
            context.styles.text.body,
            command_action(context, Command::ClosePreview),
        );
    });
}
