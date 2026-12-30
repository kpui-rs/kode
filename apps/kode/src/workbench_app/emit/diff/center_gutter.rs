// @author kongweiguang
#![deny(unsafe_code)]

//! Unified `108px` center dual-line-number gutter (`left_ln | >> | right_ln | [ ]`) for 1:1 Side-by-Side Diff.

use kode_git::{ConnectorKind, DiffRow, DiffViewRow};
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};
use kpui::types::{Color, Point, Px, VectorCommand};

use super::gutter_widgets::{
    HUNK_ARROW_BTN_H_PX, HUNK_ARROW_BTN_W_PX, emit_hunk_arrow_btn, emit_hunk_stage_checkbox,
    emit_positioned_checkbox, fixed_box,
};
use super::overview_marks::{moved_accent_color, moved_fill_color};
use super::ribbons::HunkGutterActions;
use crate::workbench_app::chrome::tokens::{
    DIFF_CENTER_BEZIER_WIDTH_PX, DIFF_CENTER_COLUMN_WIDTH_PX, DIFF_CHECKBOX_SLOT_WIDTH_PX,
    DIFF_LEFT_LN_WIDTH_PX, DIFF_RIGHT_LN_WIDTH_PX,
};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::theme::ThemeColors;

/// Left line-number column width inside the `108px` center gutter.
pub(super) const LEFT_LN_X_PX: f32 = 0.0;
/// Center revert-chevron slot X offset inside the `108px` center gutter.
pub(super) const ARROW_SLOT_X_PX: f32 = DIFF_LEFT_LN_WIDTH_PX;
/// Right line-number column X offset inside the `108px` center gutter.
pub(super) const RIGHT_LN_X_PX: f32 = DIFF_LEFT_LN_WIDTH_PX + DIFF_CENTER_BEZIER_WIDTH_PX;
/// Staging checkbox column X offset inside the `108px` center gutter.
pub(super) const CHECKBOX_SLOT_X_PX: f32 =
    DIFF_LEFT_LN_WIDTH_PX + DIFF_CENTER_BEZIER_WIDTH_PX + DIFF_RIGHT_LN_WIDTH_PX;
/// Center hairline X offset dividing the left and right panes on unchanged rows.
const HAIRLINE_X_PX: f32 = DIFF_LEFT_LN_WIDTH_PX + DIFF_CENTER_BEZIER_WIDTH_PX * 0.5;

const _: () = assert!(
    (CHECKBOX_SLOT_X_PX + DIFF_CHECKBOX_SLOT_WIDTH_PX - DIFF_CENTER_COLUMN_WIDTH_PX).abs()
        < f32::EPSILON
);

/// Row metadata emitted inside the `108px` center dual-line-number gutter.
#[derive(Clone, Copy)]
pub(super) struct CenterGutterRow<'a> {
    pub(super) row_height_px: f32,
    pub(super) band: Option<(ConnectorKind, usize, usize)>,
    pub(super) actions: HunkGutterActions,
    pub(super) left_line_no: Option<u64>,
    pub(super) right_line_no: Option<u64>,
    pub(super) show_numbers: bool,
    pub(super) line_checkbox: Option<LineCheckboxSpec<'a>>,
}

/// Optional per-line staging checkbox specification shown when line selection is active.
#[derive(Clone, Copy)]
pub(super) struct LineCheckboxSpec<'a> {
    pub(super) checked: bool,
    pub(super) action: Option<BoundAction>,
    pub(super) a11y_label: &'a str,
}

/// Number of cubic Bezier subdivisions per center-gutter ribbon slice.
const BEZIER_STEPS: usize = 12;

/// Builds translucent band fill, smooth cubic Bezier ribbon polygon, and subtle edge strokes.
///
/// Connects left/right changed hunks across the `108px` center dual-line-number gutter using
/// smooth cubic Bezier curves while preserving crisp horizontal anchor lines so `>>`/`<<`
/// chevrons and the `[ ]` stage checkbox layer cleanly on top with zero visual seams.
#[must_use]
pub(super) fn build_center_band_commands(
    band: Option<(ConnectorKind, usize, usize)>,
    row_height_px: f32,
    colors: ThemeColors,
) -> Vec<VectorCommand> {
    let Some((kind, row_in_hunk, hunk_len)) = band else {
        return vec![VectorCommand::Line {
            from: Point::new(Px(HAIRLINE_X_PX), Px(0.0)),
            to: Point::new(Px(HAIRLINE_X_PX), Px(row_height_px)),
            stroke_width: Px(1.0),
            color: kpui::kit::with_alpha(colors.divider, 0.72),
        }];
    };
    let (base, stroke_base, fill_alpha) = match kind {
        ConnectorKind::Added => (colors.git_a, colors.git_a, 34.0 / 255.0),
        ConnectorKind::Removed => (colors.git_d, colors.git_d, 34.0 / 255.0),
        ConnectorKind::Modified => (colors.git_m, colors.git_m, 28.0 / 255.0),
        ConnectorKind::Moved => (
            moved_fill_color(colors),
            moved_accent_color(colors),
            0.78,
        ),
    };
    let fill = kpui::kit::with_alpha(base, fill_alpha);
    let border = kpui::kit::with_alpha(stroke_base, 0.62);
    let is_top = row_in_hunk == 0;
    let is_bot = row_in_hunk + 1 >= hunk_len.max(1);

    let mut cmds = build_center_bezier_slice(kind, row_in_hunk, hunk_len, row_height_px, fill, border);
    let (x0, x1) = match kind {
        ConnectorKind::Added => (ARROW_SLOT_X_PX, DIFF_CENTER_COLUMN_WIDTH_PX),
        ConnectorKind::Removed => (0.0, RIGHT_LN_X_PX),
        ConnectorKind::Modified | ConnectorKind::Moved => (0.0, DIFF_CENTER_COLUMN_WIDTH_PX),
    };
    if is_top {
        cmds.push(VectorCommand::Line {
            from: Point::new(Px(x0), Px(0.5)),
            to: Point::new(Px(x1), Px(0.5)),
            stroke_width: Px(1.0),
            color: border,
        });
    }
    if is_bot {
        let y_bot = (row_height_px - 0.5).max(0.5);
        cmds.push(VectorCommand::Line {
            from: Point::new(Px(x0), Px(y_bot)),
            to: Point::new(Px(x1), Px(y_bot)),
            stroke_width: Px(1.0),
            color: border,
        });
    }
    // Anchor hairline linking single-sided Added/Removed bands cleanly to the opposite edge.
    let mid_y = row_height_px * 0.5;
    if matches!(kind, ConnectorKind::Added) && is_top {
        cmds.push(VectorCommand::Line {
            from: Point::new(Px(0.0), Px(mid_y)),
            to: Point::new(Px(x0), Px(mid_y)),
            stroke_width: Px(1.0),
            color: border,
        });
    } else if matches!(kind, ConnectorKind::Removed) && is_top {
        cmds.push(VectorCommand::Line {
            from: Point::new(Px(x1), Px(mid_y)),
            to: Point::new(Px(DIFF_CENTER_COLUMN_WIDTH_PX), Px(mid_y)),
            stroke_width: Px(1.0),
            color: border,
        });
    }
    cmds
}

/// Evaluates the full-hunk cubic Bezier polygon endpoints across the `108px` center gutter.
#[must_use]
pub(super) fn center_bezier_ribbon_span(
    kind: ConnectorKind,
    hunk_len: usize,
    row_height_px: f32,
) -> (f32, f32, f32, f32) {
    let total_h = hunk_len.max(1) as f32 * row_height_px;
    let mid = total_h * 0.5;
    let pinch_half = 1.5_f32.min(total_h * 0.25);
    match kind {
        ConnectorKind::Added => (mid - pinch_half, mid + pinch_half, 0.0, total_h),
        ConnectorKind::Removed => (0.0, total_h, mid - pinch_half, mid + pinch_half),
        ConnectorKind::Modified | ConnectorKind::Moved => (0.0, total_h, 0.0, total_h),
    }
}

fn eval_cubic(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let b0 = u * u * u;
    let b1 = 3.0 * u * u * t;
    let b2 = 3.0 * u * t * t;
    let b3 = t * t * t;
    (
        b0 * p0.0 + b1 * p1.0 + b2 * p2.0 + b3 * p3.0,
        b0 * p0.1 + b1 * p1.1 + b2 * p2.1 + b3 * p3.1,
    )
}

fn build_center_bezier_slice(
    kind: ConnectorKind,
    row_in_hunk: usize,
    hunk_len: usize,
    row_height_px: f32,
    fill: Color,
    border: Color,
) -> Vec<VectorCommand> {
    let (lt, lb, rt, rb) = center_bezier_ribbon_span(kind, hunk_len, row_height_px);
    let y0 = row_in_hunk as f32 * row_height_px;
    let y1 = y0 + row_height_px;
    let x_left = 0.0_f32;
    let x_right = DIFF_CENTER_COLUMN_WIDTH_PX;
    let mid_x = x_right * 0.5;
    let mut top_pts = Vec::with_capacity(BEZIER_STEPS + 1);
    let mut bot_pts = Vec::with_capacity(BEZIER_STEPS + 1);
    let mut top_stroke = Vec::with_capacity(BEZIER_STEPS + 1);
    let mut bot_stroke = Vec::with_capacity(BEZIER_STEPS + 1);
    for step in 0..=BEZIER_STEPS {
        let t = step as f32 / BEZIER_STEPS as f32;
        let (tx, ty) = eval_cubic((x_left, lt), (mid_x, lt), (mid_x, rt), (x_right, rt), t);
        let (bx, by) = eval_cubic((x_left, lb), (mid_x, lb), (mid_x, rb), (x_right, rb), t);
        if by < y0 || ty > y1 {
            continue;
        }
        top_pts.push(Point::new(Px(tx), Px(ty.clamp(y0, y1) - y0)));
        bot_pts.push(Point::new(Px(bx), Px(by.clamp(y0, y1) - y0)));
        if ty >= y0 - 0.5 && ty <= y1 + 0.5 {
            top_stroke.push(Point::new(Px(tx), Px((ty - y0).clamp(0.0, row_height_px))));
        }
        if by >= y0 - 0.5 && by <= y1 + 0.5 {
            bot_stroke.push(Point::new(Px(bx), Px((by - y0).clamp(0.0, row_height_px))));
        }
    }
    let mut cmds = Vec::with_capacity(6);
    if top_pts.len() >= 2 && bot_pts.len() >= 2 {
        let mut poly = top_pts;
        poly.extend(bot_pts.into_iter().rev());
        cmds.push(VectorCommand::FillPolygon { points: poly, color: fill });
    } else {
        let (fx0, fx1) = match kind {
            ConnectorKind::Added => (ARROW_SLOT_X_PX, x_right),
            ConnectorKind::Removed => (0.0, RIGHT_LN_X_PX),
            ConnectorKind::Modified | ConnectorKind::Moved => (0.0, x_right),
        };
        cmds.push(VectorCommand::FillPolygon {
            points: vec![
                Point::new(Px(fx0), Px(0.0)),
                Point::new(Px(fx1), Px(0.0)),
                Point::new(Px(fx1), Px(row_height_px)),
                Point::new(Px(fx0), Px(row_height_px)),
            ],
            color: fill,
        });
    }
    if top_stroke.len() >= 2 {
        cmds.push(VectorCommand::StrokePolyline {
            points: top_stroke,
            stroke_width: Px(1.0),
            color: border,
        });
    }
    if bot_stroke.len() >= 2 {
        cmds.push(VectorCommand::StrokePolyline {
            points: bot_stroke,
            stroke_width: Px(1.0),
            color: border,
        });
    }
    cmds
}

/// Emits the `108px` center dual-line-number gutter (`left_ln | >> | right_ln | [ ]`).
///
/// Preserves `child(1)` as the band/hairline canvas, `child(2)` as the `>>` revert button, and
/// `child(3)` as the stage trigger so existing runtime geometry and hit-test assertions hold.
pub(super) fn emit_dual_ln_center_gutter(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    item: CenterGutterRow<'_>,
) {
    let styles = &context.styles.shell.git_diff;
    let colors = context.shell.theme.colors();
    writer.begin_container(node, styles.diff_center_gutter);
    if let Some(ov) = fixed_box(DIFF_CENTER_COLUMN_WIDTH_PX, item.row_height_px) {
        writer.set_layout_override(ov);
    }
    let cmds = build_center_band_commands(item.band, item.row_height_px, colors);
    writer.canvas(node.child(1), styles.diff_center_gutter, cmds);
    if let Some(ov) = fixed_box(DIFF_CENTER_COLUMN_WIDTH_PX, item.row_height_px) {
        writer.set_layout_override(ov);
    }

    let changed = item.band.is_some();
    emit_line_no_slot(
        writer,
        context,
        node.child(4),
        LEFT_LN_X_PX,
        DIFF_LEFT_LN_WIDTH_PX,
        item.row_height_px,
        item.show_numbers.then_some(item.left_line_no).flatten(),
        changed,
    );
    emit_line_no_slot(
        writer,
        context,
        node.child(5),
        RIGHT_LN_X_PX,
        DIFF_RIGHT_LN_WIDTH_PX,
        item.row_height_px,
        item.show_numbers.then_some(item.right_line_no).flatten(),
        changed,
    );

    if let Some(revert) = item.actions.revert_right {
        let arrow_color = hunk_arrow_color(colors);
        let arrow_x = ARROW_SLOT_X_PX + (DIFF_CENTER_BEZIER_WIDTH_PX - HUNK_ARROW_BTN_W_PX) * 0.5;
        let arrow_y = ((item.row_height_px - HUNK_ARROW_BTN_H_PX) * 0.5).max(0.0);
        let a11y_label = format_hunk_revert_label(
            item.actions.revert_hunk_ordinal,
            item.actions.revert_is_unstage,
        );
        emit_hunk_arrow_btn(
            writer,
            node.child(2),
            styles.diff_hunk_arrow_btn,
            (arrow_x, arrow_y),
            true,
            arrow_color,
            revert,
            &a11y_label,
        );
    }

    if let Some(stage) = item.actions.stage_left {
        let label = format_hunk_stage_label(item.actions.stage_hunk_ordinal, item.actions.stage_is_unstage);
        emit_hunk_stage_checkbox(
            writer, context, node.child(3), (CHECKBOX_SLOT_X_PX, 0.0),
            item.actions.stage_is_unstage, hunk_stage_checkbox_colors(colors), stage, &label,
        );
    } else if let Some(cb) = item.line_checkbox
        && cb.action.is_some()
    {
        emit_positioned_checkbox(
            writer,
            context,
            node.child(6),
            (CHECKBOX_SLOT_X_PX, 0.0),
            cb.checked,
            cb.action,
            cb.a11y_label,
        );
    }
    writer.end();
}

#[allow(
    clippy::too_many_arguments,
    reason = "Direct slot placement keeps line-number emission allocation-free per visible row"
)]
fn emit_line_no_slot(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    x_px: f32,
    width_px: f32,
    height_px: f32,
    line_no: Option<u64>,
    highlighted: bool,
) {
    let text_style = if highlighted {
        context.styles.text.muted
    } else {
        context.styles.text.gutter_dim
    };
    writer.begin_container(node, context.styles.shell.git_diff.diff_gutter);
    kpui::kit::LocalOffset::apply_box(writer, x_px, 0.0, width_px, height_px);
    if let Some(num) = line_no {
        let label = num.to_string();
        writer.text_styled(node.child(1), text_style, &label);
    }
    writer.end();
}

/// Detects displayed line-ending badges (`LF` or `CRLF`) for the left and right diff headers.
///
/// Inspects visible row text for trailing `\r`; defaults cleanly to `("LF", "LF")` when all
/// loaded rows use Unix endings or have already been normalized by the diff engine.
#[must_use]
pub(super) fn detect_line_endings(rows: &[DiffViewRow]) -> (&'static str, &'static str) {
    let mut left_crlf = false;
    let mut right_crlf = false;
    for row in rows {
        let DiffViewRow::Content { row: inner, .. } = row else {
            continue;
        };
        match inner {
            DiffRow::Equal(line) => {
                if line.text().ends_with('\r') {
                    left_crlf = true;
                    right_crlf = true;
                }
            }
            DiffRow::Removed(line) => {
                if line.text().ends_with('\r') {
                    left_crlf = true;
                }
            }
            DiffRow::Added(line) => {
                if line.text().ends_with('\r') {
                    right_crlf = true;
                }
            }
            DiffRow::Modified { old, new, .. } => {
                if old.text().ends_with('\r') {
                    left_crlf = true;
                }
                if new.text().ends_with('\r') {
                    right_crlf = true;
                }
            }
            DiffRow::Gap => {}
        }
        if left_crlf && right_crlf {
            break;
        }
    }
    (
        if left_crlf { "CRLF" } else { "LF" },
        if right_crlf { "CRLF" } else { "LF" },
    )
}

/// Returns the high-contrast foreground color used for center-gutter `>>` hunk-revert chevrons.
#[must_use]
pub(super) const fn hunk_arrow_color(colors: ThemeColors) -> Color {
    colors.text_body
}

/// Returns `(checked_fill, unchecked_border, checkmark_fg)` for per-hunk staging checkboxes.
#[must_use]
pub(super) const fn hunk_stage_checkbox_colors(colors: ThemeColors) -> (Color, Color, Color) {
    (colors.accent_fill, colors.text_body, Color::WHITE)
}

/// Formats the localized accessible name for a center-gutter per-hunk stage/unstage checkbox.
pub(super) fn format_hunk_stage_label(ordinal: usize, is_unstage: bool) -> String {
    let (key_n, key_plain) = if is_unstage {
        ("git-diff-unstage-hunk-n", "git-diff-unstage-hunk")
    } else {
        ("git-diff-stage-hunk-n", "git-diff-stage-hunk")
    };
    if ordinal > 0 {
        crate::workbench_app::i18n::tr_args(key_n, &[("index", kode_core::i18n::ArgValue::Int(ordinal as i64))])
    } else {
        tr(key_plain)
    }
}

/// Formats the localized accessible name for a center-gutter `>>` hunk-revert/unstage button.
pub(super) fn format_hunk_revert_label(ordinal: usize, is_unstage: bool) -> String {
    let (key_n, key_plain) = if is_unstage {
        ("git-diff-unstage-hunk-n", "git-diff-unstage-hunk")
    } else {
        ("git-diff-revert-hunk-n", "git-diff-revert-hunk")
    };
    if ordinal > 0 {
        crate::workbench_app::i18n::tr_args(key_n, &[("index", kode_core::i18n::ArgValue::Int(ordinal as i64))])
    } else {
        tr(key_plain)
    }
}

/// Resolves hovered center-gutter `>>` or `☐`/`☑` controls into localized tooltips.
pub(crate) fn hit_test_diff_hunk_tooltip(
    state: &crate::workbench_app::messages::WorkbenchState,
    ctx: &kpui::prelude::EventCtx<'_>,
    pos: Point<Px>,
) -> Option<(crate::workbench_app::emit::overlays::tooltip::TooltipTargetId, kpui::types::Rect<Px>, Option<String>)> {
    use kode_git::DiffViewLayout;
    use kpui::prelude::LocalNodeKey;
    use crate::workbench_app::emit::overlays::tooltip::TooltipTargetId;
    let controller = state.controller.try_borrow().ok()?;
    let diff = controller.git_log().diff_projection()?;
    if diff.layout != DiffViewLayout::SideBySide || !diff.allows_revert || diff.is_commit_diff {
        return None;
    }
    let body = NodeKey::from_str("kode/diff/root").child(4).child(20);
    let (arrow_key, cb_key) = if diff.allows_stage {
        ("git-diff-revert-hunk", "git-diff-stage-hunk")
    } else {
        ("git-diff-unstage-hunk", "git-diff-unstage-hunk")
    };
    let in_rect = |rect: kpui::types::Rect<Px>| {
        pos.x.0 >= rect.origin.x.0 && pos.x.0 < rect.origin.x.0 + rect.size.width.0
            && pos.y.0 >= rect.origin.y.0 && pos.y.0 < rect.origin.y.0 + rect.size.height.0
    };
    for (row_idx, (hunk_id, _ordinal)) in super::panes::hunk_first_rows(&diff.rows) {
        let Some(row) = diff.rows.get(row_idx) else { continue; };
        let gutter = body.child(row.id().raw()).child(2);
        if let Some(rect) = ctx.node_bounds(LocalNodeKey::semantic(gutter.child(2))) && in_rect(rect) {
            return Some((TooltipTargetId::DiffRevertHunkArrow(hunk_id.raw()), rect, Some(tr(arrow_key))));
        }
        if let Some(rect) = ctx.node_bounds(LocalNodeKey::semantic(gutter.child(3))) && in_rect(rect) {
            return Some((TooltipTargetId::DiffStageHunkCheckbox(hunk_id.raw()), rect, Some(tr(cb_key))));
        }
    }
    None
}

/// Returns the subtle hairline color used inside the `24px` sub-header spacer.
#[must_use]
pub(super) fn subheader_hairline_commands(height_px: f32, divider: Color) -> Vec<VectorCommand> {
    vec![VectorCommand::Line {
        from: Point::new(Px(HAIRLINE_X_PX), Px(0.0)),
        to: Point::new(Px(HAIRLINE_X_PX), Px(height_px)),
        stroke_width: Px(1.0),
        color: kpui::kit::with_alpha(divider, 0.72),
    }]
}
