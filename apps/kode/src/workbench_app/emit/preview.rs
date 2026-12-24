// @author kongweiguang
#![deny(unsafe_code)]

//! Native read-only preview rendering for Markdown, Image, CSV, and Hex tabs.

use kpui::prelude::{IconId, NodeKey, SlotWriter};

use super::common::{RenderContext, command_action, key, text_button};
use crate::workbench_app::messages::Command;
use crate::workbench_app::preview::{MarkdownPreviewRow, PreviewSnapshot};

/// Emits the active preview surface with a clear header bar and return-to-editor control.
pub(crate) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    snapshot: &PreviewSnapshot,
) {
    let node = key("kode/preview/surface");
    writer.container(node, context.styles.shell.editor.surface, |writer| {
        emit_header(writer, context, node.child(1), context.view.preview_label);
        match snapshot {
            PreviewSnapshot::Markdown { block_count, rows } => {
                emit_markdown(writer, context, node.child(2), *block_count, rows);
            }
            PreviewSnapshot::Csv {
                row_count,
                headers,
                rows,
            } => {
                emit_csv(writer, context, node.child(2), *row_count, headers, rows);
            }
            PreviewSnapshot::Hex { total_bytes, lines } => {
                emit_hex(writer, context, node.child(2), *total_bytes, lines);
            }
            PreviewSnapshot::Image {
                width,
                height,
                rgba_bytes,
                format,
            } => {
                emit_image(
                    writer,
                    context,
                    node.child(2),
                    *width,
                    *height,
                    *rgba_bytes,
                    format,
                );
            }
        }
    });
}

/// Emits the compact preview header showing format label and an explicit close button.
fn emit_header(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, label: &str) {
    writer.container(node, context.styles.shell.dock.header, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.frame.topbar_group,
            |writer| {
                writer.icon(node.child(2), IconId::Preview, context.styles.text.muted);
                writer.text_styled(node.child(3), context.styles.text.title, label);
            },
        );
        let close_label = "返回源码";
        text_button(
            writer,
            node.child(4),
            context.styles.shell.controls.button_for(close_label, false),
            close_label,
            context.styles.text.body,
            command_action(context, Command::ClosePreview),
        );
    });
}

/// Emits parsed Markdown blocks with distinct heading, quote, list, table, and code rows.
fn emit_markdown(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    block_count: usize,
    rows: &[MarkdownPreviewRow],
) {
    let summary = format!("已解析 {block_count} 个区块（只读预览）");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.text_styled(node.child(1), context.styles.text.dim, &summary);
        for (index, row) in rows.iter().enumerate() {
            let item = node.child(10 + index as u64);
            match row {
                MarkdownPreviewRow::Heading { level, text } => {
                    let prefix = "#".repeat(usize::from((*level).clamp(1, 6)));
                    let line = format!("{prefix} {text}");
                    writer.text_styled(item, context.styles.text.title, &line);
                }
                MarkdownPreviewRow::Paragraph(text) => {
                    writer.text_styled(item, context.styles.text.body, text);
                }
                MarkdownPreviewRow::ListItem { ordered, text } => {
                    let bullet = if *ordered { "1." } else { "•" };
                    let line = format!("  {bullet} {text}");
                    writer.text_styled(item, context.styles.text.body, &line);
                }
                MarkdownPreviewRow::Quote(text) => {
                    let line = format!("│ {text}");
                    writer.text_styled(item, context.styles.text.muted, &line);
                }
                MarkdownPreviewRow::CodeLine { language, text } => {
                    let line = if language.is_empty() {
                        format!("  {text}")
                    } else {
                        format!("  [{language}] {text}")
                    };
                    writer.text_styled(item, context.styles.syntax.keyword, &line);
                }
                MarkdownPreviewRow::TableRow(text) => {
                    writer.text_styled(item, context.styles.text.status, text);
                }
            }
        }
    });
}

/// Emits a bounded tabular CSV preview with header row and row-count metadata.
fn emit_csv(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    row_count: u64,
    headers: &[String],
    rows: &[Vec<String>],
) {
    let summary = format!("CSV 共 {row_count} 行（显示前 {} 行）", rows.len());
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.text_styled(node.child(1), context.styles.text.dim, &summary);
        if !headers.is_empty() {
            let header_line = headers.join("  |  ");
            writer.text_styled(node.child(2), context.styles.text.title, &header_line);
        }
        for (index, cells) in rows.iter().enumerate() {
            let row_line = cells.join("  |  ");
            writer.text_styled(
                node.child(10 + index as u64),
                context.styles.text.body,
                &row_line,
            );
        }
    });
}

/// Emits formatted read-only hexadecimal lines from the paged `HexViewer`.
fn emit_hex(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    total_bytes: u64,
    lines: &[String],
) {
    let summary = format!("Hex 只读视图 · 共 {total_bytes} 字节");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.text_styled(node.child(1), context.styles.text.dim, &summary);
        if lines.is_empty() {
            writer.text_static(node.child(2), context.styles.text.muted, "（空文件）");
        }
        for (index, line) in lines.iter().enumerate() {
            writer.text_styled(
                node.child(10 + index as u64),
                context.styles.syntax.body,
                line,
            );
        }
    });
}

/// Emits decoded image dimensions, format, and allocation-checked RGBA payload size.
fn emit_image(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    width: u32,
    height: u32,
    rgba_bytes: usize,
    format: &str,
) {
    let meta = format!("{format} 图像 · {width} × {height} px");
    let mem = format!("已安全解码 RGBA 缓存：{rgba_bytes} 字节");
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, &meta);
        writer.text_styled(node.child(2), context.styles.text.muted, &mem);
        writer.text_static(
            node.child(3),
            context.styles.text.dim,
            "尺寸与内存上限已通过 kode_preview 校验。",
        );
    });
}
