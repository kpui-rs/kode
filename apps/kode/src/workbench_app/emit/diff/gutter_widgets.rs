// @author kongweiguang
#![deny(unsafe_code)]

//! Crisp vector icons for the Diff toolbar, fold bar, vector staging checkboxes, and `>>`/`<<` arrows.

use kpui::prelude::{
    BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter, StyleId,
};
use kpui::types::{Color, Point, Px, Rect, VectorCommand};

use crate::workbench_app::chrome::tokens::DIFF_CHECKBOX_SLOT_WIDTH_PX;
use crate::workbench_app::emit::common::RenderContext;

/// Side length of the square vector staging checkbox drawn inside the `18px` column.
const CHECKBOX_SIZE_PX: f32 = 12.0;
/// Logical row height matching `GitLogController::DIFF_ROW_HEIGHT_PX`.
const DIFF_ROW_H_PX: f32 = 22.0;
/// Fixed width/height of the monochrome vector word-wrap glyph.
const WRAP_ICON_PX: f32 = 16.0;
/// Width of one compact `>>` / `<<` hunk action arrow button inside the center gutter.
pub(super) const HUNK_ARROW_BTN_W_PX: f32 = 11.0;
/// Height of one compact `>>` / `<<` hunk action arrow button inside a `22px` row.
pub(super) const HUNK_ARROW_BTN_H_PX: f32 = 18.0;

/// Returns fixed-size layout override bytes for a vector widget slot.
pub(super) fn fixed_box(width: f32, height: f32) -> Option<LayoutOverride> {
    LayoutOverride::new_checked(
        width,
        height,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    )
    .ok()
}

/// Returns a height-only fixed layout override preserving parent-driven flex width.
pub(super) fn fixed_height(height: f32) -> Option<LayoutOverride> {
    LayoutOverride::new_checked(0.0, height, 0.0, 0.0, LayoutOverrideFlags::FIXED_H).ok()
}

/// Returns a width-only fixed layout override preserving parent-driven flex height.
pub(super) fn fixed_width(width: f32) -> Option<LayoutOverride> {
    LayoutOverride::new_checked(width, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W).ok()
}

/// Builds vector draw commands for a crisp `12x12` staging checkbox centered in `18x22`.
#[must_use]
pub(super) fn build_checkbox_commands(
    checked: bool,
    accent: Color,
    border_color: Color,
    check_fg: Color,
) -> Vec<VectorCommand> {
    let x0 = (DIFF_CHECKBOX_SLOT_WIDTH_PX - CHECKBOX_SIZE_PX) * 0.5;
    let y0 = (DIFF_ROW_H_PX - CHECKBOX_SIZE_PX) * 0.5;
    let x1 = x0 + CHECKBOX_SIZE_PX;
    let y1 = y0 + CHECKBOX_SIZE_PX;
    if checked {
        vec![
            VectorCommand::FillRect {
                rect: Rect::from_xywh(x0, y0, CHECKBOX_SIZE_PX, CHECKBOX_SIZE_PX),
                color: accent,
            },
            VectorCommand::StrokePolyline {
                points: vec![
                    Point::new(Px(x0 + 2.6), Px(y0 + 6.2)),
                    Point::new(Px(x0 + 5.0), Px(y0 + 8.8)),
                    Point::new(Px(x0 + 9.5), Px(y0 + 3.4)),
                ],
                stroke_width: Px(1.6),
                color: check_fg,
            },
        ]
    } else {
        // Four axis-aligned FillRect edges guarantee a closed 4-sided border with zero overdraw
        // and never depend on rotated segment expansion for the bottom edge.
        let t = 1.2_f32;
        vec![
            VectorCommand::FillRect {
                rect: Rect::from_xywh(x0, y0, CHECKBOX_SIZE_PX, t),
                color: border_color,
            },
            VectorCommand::FillRect {
                rect: Rect::from_xywh(x0, y1 - t, CHECKBOX_SIZE_PX, t),
                color: border_color,
            },
            VectorCommand::FillRect {
                rect: Rect::from_xywh(x0, y0 + t, t, CHECKBOX_SIZE_PX - t * 2.0),
                color: border_color,
            },
            VectorCommand::FillRect {
                rect: Rect::from_xywh(x1 - t, y0 + t, t, CHECKBOX_SIZE_PX - t * 2.0),
                color: border_color,
            },
        ]
    }
}

/// Emits the dedicated fixed-width `18px` vector checkbox slot for inline line staging.
///
/// Always reserves the exact column width when `show_column` is active so line numbers and
/// code stay strictly aligned across selectable and non-selectable rows.
pub(super) fn emit_checkbox_slot(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    selected: bool,
    action: Option<BoundAction>,
    a11y_label: &str,
) {
    let slot_style = context.styles.shell.git_diff.diff_gutter;
    let colors = context.shell.theme.colors();
    writer.begin_container(node, slot_style);
    if let Some(ov) = fixed_box(DIFF_CHECKBOX_SLOT_WIDTH_PX, DIFF_ROW_H_PX) {
        writer.set_layout_override(ov);
    }
    if let Some(bound) = action {
        writer.on_click(bound);
        writer.a11y(SemanticRole::CheckBox, a11y_label);
        let cmds = build_checkbox_commands(
            selected,
            colors.accent,
            kpui::kit::with_alpha(colors.text_muted, 0.72),
            Color::WHITE,
        );
        writer.canvas(node.child(1), slot_style, cmds);
        if let Some(ov) = fixed_box(DIFF_CHECKBOX_SLOT_WIDTH_PX, DIFF_ROW_H_PX) {
            writer.set_layout_override(ov);
        }
    }
    writer.end();
}

/// Builds crisp monochrome vector double-chevron commands (`>>` revert right or `<<` stage left).
///
/// Emits two closed `FillPolygon` chevrons so both directions stay symmetrical and sharp
/// across GPU and CPU backends without rotated-line edge culling.
#[must_use]
pub(super) fn build_double_chevron_commands(
    revert_right: bool,
    width: f32,
    height: f32,
    color: Color,
) -> Vec<VectorCommand> {
    let mid_y = height * 0.5;
    let half_h = 3.2_f32;
    let tip_dx = 2.6_f32;
    let thick = 1.35_f32;
    let cx = width * 0.5;
    let (x_first, x_second, dir) = if revert_right {
        (cx - 2.9, cx + 1.1, 1.0_f32)
    } else {
        (cx + 2.9, cx - 1.1, -1.0_f32)
    };
    let chevron = |base_x: f32| {
        let tip_x = base_x + dir * tip_dx;
        let inner_tip_x = tip_x - dir * thick;
        VectorCommand::FillPolygon {
            points: vec![
                Point::new(Px(base_x), Px(mid_y - half_h)),
                Point::new(Px(tip_x), Px(mid_y)),
                Point::new(Px(base_x), Px(mid_y + half_h)),
                Point::new(Px(base_x - dir * thick * 0.6), Px(mid_y + half_h)),
                Point::new(Px(inner_tip_x), Px(mid_y)),
                Point::new(Px(base_x - dir * thick * 0.6), Px(mid_y - half_h)),
            ],
            color,
        }
    };
    vec![chevron(x_first), chevron(x_second)]
}

/// Emits one clickable vector `>>` (revert) or `<<` (stage) arrow inside the center gutter.
#[allow(
    clippy::too_many_arguments,
    reason = "Explicit icon direction, tint, action, and a11y label avoid wrapper allocations"
)]
pub(super) fn emit_hunk_arrow_btn(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    pos_xy: (f32, f32),
    revert_right: bool,
    color: Color,
    action: BoundAction,
    a11y_label: &str,
) {
    writer.begin_container(node, style);
    kpui::kit::LocalOffset::apply_box(writer, pos_xy.0, pos_xy.1, HUNK_ARROW_BTN_W_PX, HUNK_ARROW_BTN_H_PX);
    writer.on_click(action);
    writer.a11y(SemanticRole::Button, a11y_label);
    let cmds = build_double_chevron_commands(
        revert_right,
        HUNK_ARROW_BTN_W_PX,
        HUNK_ARROW_BTN_H_PX,
        color,
    );
    writer.canvas(node.child(1), style, cmds);
    if let Some(ov) = fixed_box(HUNK_ARROW_BTN_W_PX, HUNK_ARROW_BTN_H_PX) {
        writer.set_layout_override(ov);
    }
    writer.end();
}

/// Builds a crisp `16x16` monochrome word-wrap glyph matching the Diff toolbar icon style.
#[must_use]
pub(super) fn build_word_wrap_commands(color: Color) -> Vec<VectorCommand> {
    let sw = Px(1.3);
    vec![
        VectorCommand::Line {
            from: Point::new(Px(2.0), Px(4.0)),
            to: Point::new(Px(14.0), Px(4.0)),
            stroke_width: sw,
            color,
        },
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(2.0), Px(8.0)),
                Point::new(Px(12.0), Px(8.0)),
                Point::new(Px(13.8), Px(9.2)),
                Point::new(Px(13.8), Px(10.8)),
                Point::new(Px(12.0), Px(12.0)),
                Point::new(Px(8.2), Px(12.0)),
            ],
            stroke_width: sw,
            color,
        },
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(10.2), Px(10.0)),
                Point::new(Px(8.0), Px(12.0)),
                Point::new(Px(10.2), Px(14.0)),
            ],
            stroke_width: sw,
            color,
        },
        VectorCommand::Line {
            from: Point::new(Px(2.0), Px(12.0)),
            to: Point::new(Px(5.5), Px(12.0)),
            stroke_width: sw,
            color,
        },
    ]
}

/// Emits the `16x16` vector word-wrap toggle button for the Diff toolbar.
pub(super) fn emit_word_wrap_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    active: bool,
    action: BoundAction,
    a11y_label: &str,
) {
    let styles = &context.styles.shell.git_diff;
    let colors = context.shell.theme.colors();
    let container_style = if active {
        styles.diff_icon_btn_active
    } else {
        styles.diff_icon_btn
    };
    let glyph_color = if active {
        colors.accent
    } else {
        colors.text_muted
    };
    writer.begin_container(node, container_style);
    writer.on_click(action);
    writer.a11y(SemanticRole::Button, a11y_label);
    writer.canvas(node.child(1), container_style, build_word_wrap_commands(glyph_color));
    if let Some(ov) = fixed_box(WRAP_ICON_PX, WRAP_ICON_PX) {
        writer.set_layout_override(ov);
    }
    writer.end();
}

/// Builds a crisp `12x14` vertical double-arrow (`↕`) vector icon for Diff unchanged-fold bars.
#[must_use]
pub(super) fn build_fold_arrow_commands(color: Color) -> Vec<VectorCommand> {
    let sw = Px(1.25);
    vec![
        VectorCommand::Line {
            from: Point::new(Px(6.0), Px(2.0)),
            to: Point::new(Px(6.0), Px(12.0)),
            stroke_width: sw,
            color,
        },
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(3.0), Px(5.0)),
                Point::new(Px(6.0), Px(2.0)),
                Point::new(Px(9.0), Px(5.0)),
            ],
            stroke_width: sw,
            color,
        },
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(3.0), Px(9.0)),
                Point::new(Px(6.0), Px(12.0)),
                Point::new(Px(9.0), Px(9.0)),
            ],
            stroke_width: sw,
            color,
        },
    ]
}

/// Emits the vector `↕` handle used inside the centered `24px` unchanged-fold bar.
pub(super) fn emit_fold_arrow_icon(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    color: Color,
) {
    writer.canvas(node, style, build_fold_arrow_commands(color));
    if let Some(ov) = fixed_box(12.0, 14.0) {
        writer.set_layout_override(ov);
    }
}

/// Strips a leading Unicode `↕ ` prefix so fold labels never duplicate the vector fold icon.
#[must_use]
pub(super) fn strip_fold_unicode_prefix(label: &str) -> &str {
    label
        .strip_prefix("↕ ")
        .or_else(|| label.strip_prefix('↕'))
        .unwrap_or(label)
}

/// Builds a crisp `12x12` monochrome padlock vector glyph for read-only Diff revision headers.
#[must_use]
pub(super) fn build_lock_commands(color: Color) -> Vec<VectorCommand> {
    let sw = Px(1.15);
    let t = 1.15_f32;
    let (bx, by, bw, bh) = (2.2_f32, 5.6_f32, 7.6_f32, 5.0_f32);
    vec![
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(3.6), Px(5.6)),
                Point::new(Px(3.6), Px(3.6)),
                Point::new(Px(4.4), Px(2.3)),
                Point::new(Px(6.0), Px(1.9)),
                Point::new(Px(7.6), Px(2.3)),
                Point::new(Px(8.4), Px(3.6)),
                Point::new(Px(8.4), Px(5.6)),
            ],
            stroke_width: sw,
            color,
        },
        VectorCommand::FillRect { rect: Rect::from_xywh(bx, by, bw, t), color },
        VectorCommand::FillRect { rect: Rect::from_xywh(bx, by + bh - t, bw, t), color },
        VectorCommand::FillRect { rect: Rect::from_xywh(bx, by + t, t, bh - t * 2.0), color },
        VectorCommand::FillRect { rect: Rect::from_xywh(bx + bw - t, by + t, t, bh - t * 2.0), color },
        VectorCommand::FillRect {
            rect: Rect::from_xywh(5.4, 7.3, 1.2, 1.8),
            color,
        },
    ]
}

/// Emits a crisp `12x12` padlock icon marking the read-only left revision header.
pub(super) fn emit_lock_icon(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    color: Color,
) {
    writer.canvas(node, style, build_lock_commands(color));
    if let Some(ov) = fixed_box(12.0, 12.0) {
        writer.set_layout_override(ov);
    }
}

/// Emits a positioned `12x12` staging checkbox inside a fixed `(x, y, 18, row_h)` gutter slot.
#[allow(
    clippy::too_many_arguments,
    reason = "Explicit box coordinates and state avoid per-row wrapper allocations"
)]
pub(super) fn emit_positioned_checkbox(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    pos_xy: (f32, f32),
    checked: bool,
    action: Option<BoundAction>,
    a11y_label: &str,
) {
    let slot_style = context.styles.shell.git_diff.diff_gutter;
    let colors = context.shell.theme.colors();
    writer.begin_container(node, slot_style);
    kpui::kit::LocalOffset::apply_box(
        writer,
        pos_xy.0,
        pos_xy.1,
        DIFF_CHECKBOX_SLOT_WIDTH_PX,
        DIFF_ROW_H_PX,
    );
    if let Some(bound) = action {
        writer.on_click(bound);
        writer.a11y(SemanticRole::CheckBox, a11y_label);
    }
    let border_alpha = if action.is_some() { 0.78 } else { 0.42 };
    let cmds = build_checkbox_commands(
        checked,
        colors.accent,
        kpui::kit::with_alpha(colors.text_muted, border_alpha),
        Color::WHITE,
    );
    writer.canvas(node.child(1), slot_style, cmds);
    if let Some(ov) = fixed_box(DIFF_CHECKBOX_SLOT_WIDTH_PX, DIFF_ROW_H_PX) {
        writer.set_layout_override(ov);
    }
    writer.end();
}

/// Emits a clickable per-hunk `12x12` staging checkbox using pointer cursor and hover feedback.
#[allow(
    clippy::too_many_arguments,
    reason = "Explicit coordinates, colors, and action avoid per-hunk wrapper allocations"
)]
pub(super) fn emit_hunk_stage_checkbox(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    pos_xy: (f32, f32),
    checked: bool,
    palette: (Color, Color, Color),
    action: BoundAction,
    a11y_label: &str,
) {
    let styles = &context.styles.shell.git_diff;
    let (accent_fill, border_color, check_fg) = palette;
    writer.begin_container(node, styles.diff_hunk_arrow_btn);
    kpui::kit::LocalOffset::apply_box(
        writer,
        pos_xy.0,
        pos_xy.1,
        DIFF_CHECKBOX_SLOT_WIDTH_PX,
        DIFF_ROW_H_PX,
    );
    writer.on_click(action);
    writer.a11y(SemanticRole::CheckBox, a11y_label);
    let cmds = build_checkbox_commands(checked, accent_fill, border_color, check_fg);
    writer.canvas(node.child(1), styles.diff_gutter, cmds);
    if let Some(ov) = fixed_box(DIFF_CHECKBOX_SLOT_WIDTH_PX, DIFF_ROW_H_PX) {
        writer.set_layout_override(ov);
    }
    writer.end();
}
