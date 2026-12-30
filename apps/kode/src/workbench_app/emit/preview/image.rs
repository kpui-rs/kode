// @author kongweiguang
#![deny(unsafe_code)]

//! Image/SVG preview canvas emitter with backdrop toggle, zoom/pan info bar, and error cards.

use crate::icons::KodeIcon;
use kode_core::i18n::ArgValue;
use kode_preview::SvgValidation;
use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, command_action, text_button};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;
use crate::workbench_app::preview::{ImageBackdrop, ImageDrawOp, PreviewErrorCard};

/// Emits the real RGBA `image_sprite` preview canvas and `28px` info/controls toolbar.
pub(crate) fn emit_image(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    draw_op: &ImageDrawOp,
    image_key: Option<kpui::types::ImageKey>,
    format: &str,
    bitmaps_released: bool,
) {
    let backdrop_style = match draw_op.backdrop {
        ImageBackdrop::Checkerboard | ImageBackdrop::Dark => context.styles.shell.dock.body,
        ImageBackdrop::Light => context.styles.shell.editor.card,
    };
    writer.container(node, backdrop_style, |writer| {
        let canvas = node.child(1);
        writer.container(canvas, context.styles.shell.dock.centered_body, |writer| {
            if let Some(key) = image_key
                && !bitmaps_released
            {
                // Real GPU/CPU RGBA8 sprite emission via KPUI's SpritePool with explicit fitted size.
                writer.image_sprite(canvas.child(1), key, context.styles.shell.editor.surface);
                let (draw_w, draw_h) = fitted_image_size(
                    draw_op,
                    (context.viewport.width.0 - 320.0).max(64.0),
                    (context.viewport.height.0 - 180.0).max(64.0),
                );
                if let Ok(spec) = kpui::types::LayoutOverride::new_checked(
                    draw_w,
                    draw_h,
                    0.0,
                    0.0,
                    kpui::types::LayoutOverrideFlags::FIXED_W
                        | kpui::types::LayoutOverrideFlags::FIXED_H,
                ) {
                    writer.set_layout_override(spec);
                }
            } else {
                let status = tr_args(
                    "editor-preview-released",
                    &[
                        ("format", ArgValue::Str(format)),
                        ("width", ArgValue::Int(draw_op.width as i64)),
                        ("height", ArgValue::Int(draw_op.height as i64)),
                    ],
                );
                writer.text_styled(canvas.child(2), context.styles.text.title, &status);
            }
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
        let title = tr_args(
            "editor-preview-svg-title",
            &[
                ("nodes", ArgValue::Int(validation.nodes as i64)),
                ("paths", ArgValue::Int(validation.paths as i64)),
                ("count", ArgValue::Int(primitive_count as i64)),
                ("zoom", ArgValue::Int((zoom * 100.0).round() as i64)),
            ],
        );
        writer.text_styled(node.child(1), context.styles.text.title, &title);
        let bd = backdrop.label();
        let meta = tr_args("editor-preview-svg-meta", &[("backdrop", ArgValue::Str(&bd))]);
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
        writer.icon_source(
        node.child(1),
        KodeIcon::WarningTriangle.source(),
        context.styles.text.warn,
    );
        writer.text_styled(node.child(2), context.styles.text.error, card.code);
        writer.text_styled(node.child(3), context.styles.text.body, &card.reason);
        writer.container(
            node.child(4),
            context.styles.shell.frame.fit_row,
            |writer| {
                if card.can_open_hex {
                    let lbl = tr("editor-preview-open-hex");
                    text_button(
                        writer,
                        node.child(5),
                        context.styles.shell.controls.button_for(&lbl, true),
                        &lbl,
                        context.styles.text.white,
                        command_action(context, Command::OpenActiveAsHex),
                    );
                }
                if card.can_view_source {
                    let lbl = tr("editor-preview-view-source");
                    text_button(
                        writer,
                        node.child(6),
                        context.styles.shell.controls.button_for(&lbl, false),
                        &lbl,
                        context.styles.text.body,
                        command_action(context, Command::ClosePreview),
                    );
                }
            },
        );
    });
}

fn fitted_image_size(draw_op: &ImageDrawOp, avail_w: f32, avail_h: f32) -> (f32, f32) {
    let raw_w = draw_op.width.max(1) as f32;
    let raw_h = draw_op.height.max(1) as f32;
    let scale = if draw_op.fit_mode {
        (avail_w / raw_w).min(avail_h / raw_h).min(1.0)
    } else {
        draw_op.zoom.clamp(
            crate::workbench_app::preview::state::IMAGE_ZOOM_MIN,
            crate::workbench_app::preview::state::IMAGE_ZOOM_MAX,
        )
    };
    ((raw_w * scale).max(1.0), (raw_h * scale).max(1.0))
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
        let fit_lbl = tr("editor-preview-fit");
        text_button(
            writer,
            node.child(2),
            context.styles.shell.controls.button_for(&fit_lbl, draw_op.fit_mode),
            &fit_lbl,
            context.styles.text.body,
            command_action(context, Command::ImageFitReset),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_image_size_preserves_small_dimensions_and_scales_oversized_down() {
        let small = ImageDrawOp {
            width: 16,
            height: 16,
            rgba_bytes: 16 * 16 * 4,
            zoom: 1.0,
            fit_mode: true,
            pan_px: (0.0, 0.0),
            backdrop: ImageBackdrop::Checkerboard,
            nearest_neighbor: false,
            show_pixel_grid: false,
        };
        assert_eq!(fitted_image_size(&small, 900.0, 600.0), (16.0, 16.0));

        let large = ImageDrawOp {
            width: 2000,
            height: 1000,
            rgba_bytes: 2000 * 1000 * 4,
            zoom: 1.0,
            fit_mode: true,
            pan_px: (0.0, 0.0),
            backdrop: ImageBackdrop::Checkerboard,
            nearest_neighbor: false,
            show_pixel_grid: false,
        };
        assert_eq!(fitted_image_size(&large, 1000.0, 600.0), (1000.0, 500.0));
    }
}
