// @author kongweiguang
#![deny(unsafe_code)]

//! Image/SVG preview canvas emitter with backdrop toggle, zoom/pan info bar, and error cards.

use kode_preview::SvgValidation;
use kpui::prelude::{IconId, NodeKey, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, command_action, text_button};
use crate::workbench_app::messages::Command;
use crate::workbench_app::preview::{ImageBackdrop, ImageDrawOp, PreviewErrorCard};

/// Emits the decoded raster image preview canvas and `28px` info/controls toolbar.
pub(crate) fn emit_image(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    draw_op: &ImageDrawOp,
    format: &str,
    bitmaps_released: bool,
) {
    let backdrop_style = match draw_op.backdrop {
        ImageBackdrop::Checkerboard | ImageBackdrop::Dark => context.styles.shell.dock.body,
        ImageBackdrop::Light => context.styles.shell.editor.card,
    };
    writer.container(node, backdrop_style, |writer| {
        let canvas = node.child(1);
        writer.container(canvas, context.styles.shell.editor.surface, |writer| {
            let status = if bitmaps_released {
                format!(
                    "{format} · {}×{} px · bitmap released (offscreen)",
                    draw_op.width, draw_op.height
                )
            } else {
                format!(
                    "{format} · {}×{} px · {}%{}",
                    draw_op.width,
                    draw_op.height,
                    (draw_op.zoom * 100.0).round() as i32,
                    if draw_op.show_pixel_grid {
                        " · 1px Grid"
                    } else {
                        ""
                    }
                )
            };
            writer.text_styled(canvas.child(1), context.styles.text.title, &status);
            let mem = format!(
                "RGBA8 {} bytes · pan ({:.0}, {:.0}) · {}",
                draw_op.rgba_bytes,
                draw_op.pan_px.0,
                draw_op.pan_px.1,
                if draw_op.nearest_neighbor {
                    "Nearest"
                } else {
                    "Linear"
                }
            );
            writer.text_styled(canvas.child(2), context.styles.text.dim, &mem);
        });
        emit_image_toolbar(writer, context, node.child(2), draw_op, format);
    });
}

/// Emits the validated SVG preview summary canvas and zoom/backdrop toolbar.
pub(crate) fn emit_svg(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    validation: SvgValidation,
    primitive_count: usize,
    zoom: f32,
    backdrop: ImageBackdrop,
) {
    writer.container(node, context.styles.shell.dock.body, |writer| {
        let title = format!(
            "SVG · {} nodes · {} paths · {} primitives · {}%",
            validation.nodes,
            validation.paths,
            primitive_count,
            (zoom * 100.0).round() as i32
        );
        writer.text_styled(node.child(1), context.styles.text.title, &title);
        let meta = format!("Backdrop: {} · Safe offline vector mode", backdrop.label());
        writer.text_styled(node.child(2), context.styles.text.dim, &meta);
    });
}

/// Emits an explicit error/fallback card with recovery actions (`Open as Hex` / `View Source`).
pub(crate) fn emit_error_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    card: &PreviewErrorCard,
) {
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.icon(
            node.child(1),
            IconId::WarningTriangle,
            context.styles.text.warn,
        );
        writer.text_styled(node.child(2), context.styles.text.error, card.code);
        writer.text_styled(node.child(3), context.styles.text.body, &card.reason);
        writer.container(
            node.child(4),
            context.styles.shell.frame.fit_row,
            |writer| {
                if card.can_open_hex {
                    text_button(
                        writer,
                        node.child(5),
                        context.styles.shell.controls.button_for("以 Hex 打开", true),
                        "以 Hex 打开",
                        context.styles.text.white,
                        command_action(context, Command::Noop),
                    );
                }
                if card.can_view_source {
                    text_button(
                        writer,
                        node.child(6),
                        context.styles.shell.controls.button_for("查看源码", false),
                        "查看源码",
                        context.styles.text.body,
                        command_action(context, Command::ClosePreview),
                    );
                }
            },
        );
    });
}

fn emit_image_toolbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    draw_op: &ImageDrawOp,
    format: &str,
) {
    let info = format!(
        "{format} | {}×{} px | {} | {}%",
        draw_op.width,
        draw_op.height,
        draw_op.backdrop.label(),
        (draw_op.zoom * 100.0).round() as i32
    );
    writer.container(node, context.styles.shell.dock.header, |writer| {
        writer.text_styled(node.child(1), context.styles.text.dim, &info);
        text_button(
            writer,
            node.child(2),
            context.styles.shell.controls.button_for("Fit", draw_op.fit_mode),
            "Fit",
            context.styles.text.body,
            command_action(context, Command::Noop),
        );
    });
}
