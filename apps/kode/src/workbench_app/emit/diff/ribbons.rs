// @author kongweiguang
#![deny(unsafe_code)]

//! Curved `24px` Bezier connector column, `>>`/`<<` gutter actions, dual-lane ruler, and fold bar.

use kode_core::i18n::ArgValue;
use kode_git::ConnectorKind;
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};
use kpui::types::{Color, Point, Px, VectorCommand};

use super::gutter_widgets::{
    HUNK_ARROW_BTN_H_PX, HUNK_ARROW_BTN_W_PX, emit_fold_arrow_icon, emit_hunk_arrow_btn,
    strip_fold_unicode_prefix,
};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::{tr, tr_args};

/// Center Bezier connector column width matching `sbs_center_gutter_layout()`.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained for WP-E3 Bezier ribbon geometry tests"))]
pub(crate) const CONNECTOR_WIDTH_PX: f32 = 24.0;
/// Maximum ruler tick slots emitted per overview lane after merging and bucketing.
#[cfg(test)]
pub(crate) const MAX_RULER_TICKS_PER_LANE: usize = 64;
/// Number of horizontal curve subdivisions per Bezier ribbon slice.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained for WP-E3 Bezier ribbon geometry tests"))]
const RIBBON_SEGMENTS: usize = 12;

#[cfg_attr(not(test), allow(unused_imports, reason = "Blueprint geometry tokens retained for tests and diff layout"))]
pub(crate) use crate::workbench_app::chrome::tokens::{
    DIFF_CENTER_BEZIER_WIDTH_PX as CENTER_BEZIER_WIDTH_PX,
    DIFF_CENTER_COLUMN_WIDTH_PX as CENTER_COLUMN_WIDTH_PX,
    DIFF_CHECKBOX_SLOT_WIDTH_PX as CHECKBOX_SLOT_WIDTH_PX,
    DIFF_FOLD_BAR_HEIGHT_PX as FOLD_BAR_HEIGHT_PX,
    DIFF_HUNK_REVERT_ANIM_MS as HUNK_REVERT_ANIM_MS, DIFF_LEFT_LN_WIDTH_PX as LEFT_LN_WIDTH_PX,
    DIFF_RIGHT_LN_WIDTH_PX as RIGHT_LN_WIDTH_PX, DIFF_RULER_ADD_MOD_W as RULER_ADD_MOD_W,
    DIFF_RULER_ADD_MOD_X as RULER_ADD_MOD_X, DIFF_RULER_DEL_CONFLICT_W as RULER_DEL_CONFLICT_W,
    DIFF_RULER_DEL_CONFLICT_X as RULER_DEL_CONFLICT_X,
    DIFF_RULER_TRACK_WIDTH_PX as RULER_TRACK_WIDTH_PX,
};

const _: () = assert!((CENTER_COLUMN_WIDTH_PX - 108.0).abs() < f32::EPSILON);
const _: () = assert!(RULER_DEL_CONFLICT_X + RULER_DEL_CONFLICT_W <= 5.0);
const _: () = assert!(RULER_ADD_MOD_X + RULER_ADD_MOD_W <= 10.0);
const _: () = assert!(RULER_ADD_MOD_X + RULER_ADD_MOD_W <= RULER_TRACK_WIDTH_PX);

/// Closed cubic Bezier ribbon polygon linking a left vertical span to a right vertical span.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained for WP-E3 Bezier ribbon geometry tests"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BezierRibbon {
    pub(crate) x0: f32,
    pub(crate) x1: f32,
    pub(crate) left_top: f32,
    pub(crate) left_bottom: f32,
    pub(crate) right_top: f32,
    pub(crate) right_bottom: f32,
    pub(crate) ctrl_mid_x: f32,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Retained for WP-E3 Bezier ribbon geometry tests"))]
impl BezierRibbon {
    /// Builds a smooth horizontal S-curve ribbon with midpoint cubic control handles.
    #[must_use]
    pub(crate) const fn new(
        x0: f32,
        width: f32,
        left_top: f32,
        left_bottom: f32,
        right_top: f32,
        right_bottom: f32,
    ) -> Self {
        Self {
            x0,
            x1: x0 + width,
            left_top,
            left_bottom,
            right_top,
            right_bottom,
            ctrl_mid_x: x0 + width * 0.5,
        }
    }

    /// Evaluates the top boundary cubic Bezier point at normalized parameter `t` (`0..=1`).
    #[must_use]
    pub(crate) fn top_point(self, t: f32) -> (f32, f32) {
        eval_cubic_bezier(
            (self.x0, self.left_top),
            (self.ctrl_mid_x, self.left_top),
            (self.ctrl_mid_x, self.right_top),
            (self.x1, self.right_top),
            t,
        )
    }

    /// Evaluates the bottom boundary cubic Bezier point at normalized parameter `t` (`0..=1`).
    #[must_use]
    pub(crate) fn bottom_point(self, t: f32) -> (f32, f32) {
        eval_cubic_bezier(
            (self.x0, self.left_bottom),
            (self.ctrl_mid_x, self.left_bottom),
            (self.ctrl_mid_x, self.right_bottom),
            (self.x1, self.right_bottom),
            t,
        )
    }
}

/// Linear fade/collapse state for one `420ms` `»` hunk revert animation.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by revert animation ticker"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HunkRevertAnim {
    pub(crate) hunk_id: u64,
    pub(crate) started_ms: f32,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by revert animation ticker"))]
impl HunkRevertAnim {
    /// Returns remaining visibility (`1.0` -> `0.0`) and whether the animation is still active.
    #[must_use]
    pub(crate) fn sample(self, now_ms: f32) -> (f32, bool) {
        let elapsed = (now_ms - self.started_ms).max(0.0);
        let t = (elapsed / HUNK_REVERT_ANIM_MS).clamp(0.0, 1.0);
        (1.0 - t, t < 1.0)
    }
}

/// Lane classification for Diff dual-lane overview ruler marks inside `0..12px`.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiffRulerKind {
    Deleted,
    #[cfg_attr(not(test), allow(dead_code, reason = "Emitted by 3-Pane Merge overview ruler"))]
    Conflict,
    Added,
    Modified,
}

/// Positioned overview ruler rectangle strictly contained inside `0..12.0px`.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DiffRulerRect {
    pub(crate) x_px: f32,
    pub(crate) y_px: f32,
    pub(crate) w_px: f32,
    pub(crate) h_px: f32,
    pub(crate) kind: DiffRulerKind,
}

/// Optional interactive `>>` (revert) / `<<` (stage) actions placed on the hunk's top gutter row.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct HunkGutterActions {
    pub(crate) revert_right: Option<BoundAction>,
    pub(crate) revert_hunk_ordinal: usize,
    pub(crate) revert_is_unstage: bool,
    pub(crate) stage_left: Option<BoundAction>,
    pub(crate) stage_hunk_ordinal: usize,
    pub(crate) stage_is_unstage: bool,
}

/// Collects dual-lane overview ruler marks from aligned `DiffViewRow` entries.
#[cfg(test)]
#[allow(dead_code, reason = "Legacy dual-lane ruler helper retained for WP-E3 tests")]
#[must_use]
pub(crate) fn collect_diff_ruler_marks(rows: &[kode_git::DiffViewRow]) -> Vec<(usize, DiffRulerKind)> {
    rows.iter()
        .enumerate()
        .filter_map(|(idx, row)| {
            let kode_git::DiffViewRow::Content { row: inner, .. } = row else {
                return None;
            };
            let kind = match inner {
                kode_git::DiffRow::Added(_) => DiffRulerKind::Added,
                kode_git::DiffRow::Removed(_) => DiffRulerKind::Deleted,
                kode_git::DiffRow::Modified { .. } => DiffRulerKind::Modified,
                kode_git::DiffRow::Equal(_) | kode_git::DiffRow::Gap => return None,
            };
            Some((idx, kind))
        })
        .collect()
}

/// Projects Diff markers strictly into `x=1..5` (del/conflict) and `x=6..10` (add/mod).
#[cfg(test)]
#[must_use]
pub(crate) fn layout_diff_ruler_marks(
    marks: &[(usize, DiffRulerKind)],
    total_rows: usize,
    track_height_px: f32,
) -> Vec<DiffRulerRect> {
    if total_rows == 0 || !track_height_px.is_finite() || track_height_px <= 0.0 {
        return Vec::new();
    }
    let denom = total_rows.max(1) as f32;
    marks
        .iter()
        .map(|&(row, kind)| {
            let (x_px, w_px) = match kind {
                DiffRulerKind::Deleted | DiffRulerKind::Conflict => {
                    (RULER_DEL_CONFLICT_X, RULER_DEL_CONFLICT_W)
                }
                DiffRulerKind::Added | DiffRulerKind::Modified => (RULER_ADD_MOD_X, RULER_ADD_MOD_W),
            };
            let h_px = 2.0_f32.min(track_height_px);
            let y_px = ((row.min(total_rows - 1) as f32 / denom) * track_height_px)
                .clamp(0.0, (track_height_px - h_px).max(0.0));
            DiffRulerRect { x_px, y_px, w_px, h_px, kind }
        })
        .collect()
}

/// Merges overlapping ruler marks and uniformly buckets each lane so tail changes never vanish.
#[cfg(test)]
#[must_use]
pub(crate) fn bucket_ruler_rects(rects: &[DiffRulerRect], max_per_lane: usize) -> Vec<DiffRulerRect> {
    let cap = max_per_lane.max(1);
    let mut left_lane = Vec::new();
    let mut right_lane = Vec::new();
    for &rect in rects {
        match rect.kind {
            DiffRulerKind::Deleted | DiffRulerKind::Conflict => left_lane.push(rect),
            DiffRulerKind::Added | DiffRulerKind::Modified => right_lane.push(rect),
        }
    }
    let mut out = merge_and_bucket_lane(left_lane, cap);
    out.extend(merge_and_bucket_lane(right_lane, cap));
    out
}

#[cfg(test)]
fn merge_and_bucket_lane(mut lane: Vec<DiffRulerRect>, max_ticks: usize) -> Vec<DiffRulerRect> {
    if lane.is_empty() {
        return lane;
    }
    lane.sort_by(|a, b| a.y_px.total_cmp(&b.y_px));
    let mut merged: Vec<DiffRulerRect> = Vec::with_capacity(lane.len().min(max_ticks * 2));
    for rect in lane {
        if let Some(prev) = merged.last_mut()
            && rect.y_px <= prev.y_px + prev.h_px + 1.0
        {
            let bottom = (prev.y_px + prev.h_px).max(rect.y_px + rect.h_px);
            prev.h_px = bottom - prev.y_px;
            if rect.kind == DiffRulerKind::Conflict {
                prev.kind = DiffRulerKind::Conflict;
            }
            continue;
        }
        merged.push(rect);
    }
    if merged.len() <= max_ticks {
        return merged;
    }
    let mut buckets: Vec<DiffRulerRect> = Vec::with_capacity(max_ticks);
    let total = merged.len();
    for b in 0..max_ticks {
        let start = b * total / max_ticks;
        let end = ((b + 1) * total / max_ticks).max(start + 1).min(total);
        let slice = &merged[start..end];
        let y_min = slice[0].y_px;
        let y_max = slice
            .iter()
            .map(|r| r.y_px + r.h_px)
            .fold(y_min + slice[0].h_px, f32::max);
        let kind = slice
            .iter()
            .find(|r| r.kind == DiffRulerKind::Conflict)
            .map_or(slice[0].kind, |r| r.kind);
        buckets.push(DiffRulerRect {
            x_px: slice[0].x_px,
            y_px: y_min,
            w_px: slice[0].w_px,
            h_px: (y_max - y_min).max(2.0),
            kind,
        });
    }
    buckets
}

/// Emits dual-lane overview ruler tick nodes positioned strictly inside `0..12px` track bounds.
#[cfg(test)]
#[allow(dead_code, reason = "Legacy dual-lane ruler emitter replaced by overview_marks ruler")]
pub(crate) fn emit_ruler_ticks(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    rects: &[DiffRulerRect],
) {
    let styles = &context.styles.shell.git_diff;
    let bucketed = bucket_ruler_rects(rects, MAX_RULER_TICKS_PER_LANE);
    for (idx, rect) in bucketed.iter().enumerate() {
        let style = match rect.kind {
            DiffRulerKind::Deleted | DiffRulerKind::Conflict => styles.diff_connector_del,
            DiffRulerKind::Added => styles.diff_connector_add,
            DiffRulerKind::Modified => styles.diff_connector_mod,
        };
        writer.begin_container(parent.child(100 + idx as u64), style);
        kpui::kit::Anchored::apply_box(writer, rect.x_px, rect.y_px, rect.w_px, rect.h_px);
        writer.end();
    }
}

/// Emits the centered `24px` unchanged-lines fold bar with a crisp vector `↕` handle.
pub(crate) fn emit_fold_bar_v5(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    line_count: u64,
    expanded: bool,
    toggle_action: BoundAction,
) {
    let raw_label = if expanded {
        tr_args("git-diff-collapse-unchanged", &[("count", ArgValue::Int(line_count as i64))])
    } else {
        tr_args("git-diff-expand-unchanged", &[("count", ArgValue::Int(line_count as i64))])
    };
    let label = strip_fold_unicode_prefix(&raw_label);
    let style = context.styles.shell.git_diff.diff_fold_bar;
    writer.begin_container(node, style);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        0.0,
        FOLD_BAR_HEIGHT_PX,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.on_click(toggle_action);
    emit_fold_arrow_icon(writer, node.child(2), style, context.shell.theme.colors().text_muted);
    writer.text_styled(node.child(1), context.styles.text.inherit_sm, label);
    writer.end();
}

/// Builds a smooth cubic Bezier connector ribbon for one row inside a multi-row hunk.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained for WP-E3 Bezier ribbon geometry tests"))]
#[must_use]
pub(crate) fn hunk_bezier_ribbon(kind: ConnectorKind, hunk_len: usize, row_height_px: f32) -> BezierRibbon {
    let total_h = hunk_len.max(1) as f32 * row_height_px;
    let mid = total_h * 0.5;
    let pinch_half = 1.5_f32.min(total_h * 0.25);
    match kind {
        ConnectorKind::Added => {
            BezierRibbon::new(0.0, CONNECTOR_WIDTH_PX, mid - pinch_half, mid + pinch_half, 0.0, total_h)
        }
        ConnectorKind::Removed => {
            BezierRibbon::new(0.0, CONNECTOR_WIDTH_PX, 0.0, total_h, mid - pinch_half, mid + pinch_half)
        }
        ConnectorKind::Modified | ConnectorKind::Moved => {
            BezierRibbon::new(0.0, CONNECTOR_WIDTH_PX, 0.0, total_h, 0.0, total_h)
        }
    }
}

/// Builds fill and edge-stroke commands slicing a multi-row Bezier hunk ribbon onto one `22px` row.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained for WP-E3 Bezier ribbon geometry tests"))]
#[must_use]
pub(crate) fn build_hunk_ribbon_commands(
    kind: ConnectorKind,
    row_in_hunk: usize,
    hunk_len: usize,
    row_height_px: f32,
    base_color: Color,
) -> Vec<VectorCommand> {
    let ribbon = hunk_bezier_ribbon(kind, hunk_len, row_height_px);
    let y0 = row_in_hunk as f32 * row_height_px;
    let y1 = y0 + row_height_px;
    let fill = kpui::kit::with_alpha(base_color, 0.24);
    let border = kpui::kit::with_alpha(base_color, 0.68);
    let mut top_pts = Vec::with_capacity(RIBBON_SEGMENTS + 1);
    let mut bot_pts = Vec::with_capacity(RIBBON_SEGMENTS + 1);
    let mut top_edge = Vec::with_capacity(RIBBON_SEGMENTS + 1);
    let mut bot_edge = Vec::with_capacity(RIBBON_SEGMENTS + 1);
    for i in 0..=RIBBON_SEGMENTS {
        let t = i as f32 / RIBBON_SEGMENTS as f32;
        let (tx, ty) = ribbon.top_point(t);
        let (bx, by) = ribbon.bottom_point(t);
        if by <= y0 || ty >= y1 {
            continue;
        }
        top_pts.push(Point::new(Px(tx), Px(ty.clamp(y0, y1) - y0)));
        bot_pts.push(Point::new(Px(bx), Px(by.clamp(y0, y1) - y0)));
        if ty >= y0 - 0.5 && ty <= y1 + 0.5 {
            top_edge.push(Point::new(Px(tx), Px((ty - y0).clamp(0.0, row_height_px))));
        }
        if by >= y0 - 0.5 && by <= y1 + 0.5 {
            bot_edge.push(Point::new(Px(bx), Px((by - y0).clamp(0.0, row_height_px))));
        }
    }
    let mut cmds = Vec::with_capacity(3);
    if top_pts.len() >= 2 && bot_pts.len() >= 2 {
        let mut poly = top_pts;
        poly.extend(bot_pts.into_iter().rev());
        cmds.push(VectorCommand::FillPolygon { points: poly, color: fill });
    }
    if top_edge.len() >= 2 {
        cmds.push(VectorCommand::StrokePolyline { points: top_edge, stroke_width: Px(1.0), color: border });
    }
    if bot_edge.len() >= 2 {
        cmds.push(VectorCommand::StrokePolyline { points: bot_edge, stroke_width: Px(1.0), color: border });
    }
    cmds
}

/// Builds a filled `VectorCommand::FillPolygon` ribbon connecting left/right row spans.
#[cfg(test)]
#[must_use]
pub(crate) fn build_ribbon_polygon(ribbon: BezierRibbon, color: Color, segments: usize) -> VectorCommand {
    let steps = segments.max(2);
    let mut points = Vec::with_capacity((steps + 1) * 2);
    points.extend((0..=steps).map(|i| { let (x, y) = ribbon.top_point(i as f32 / steps as f32); Point::new(Px(x), Px(y)) }));
    points.extend((0..=steps).rev().map(|i| { let (x, y) = ribbon.bottom_point(i as f32 / steps as f32); Point::new(Px(x), Px(y)) }));
    VectorCommand::FillPolygon { points, color }
}

/// Builds the fixed `24px` layout override matching `sbs_center_gutter_layout()`.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained for WP-E3 Bezier ribbon geometry tests"))]
pub(crate) fn connector_ribbon_override(row_height_px: f32) -> Option<kpui::types::LayoutOverride> {
    let flags = kpui::types::LayoutOverrideFlags::FIXED_W | kpui::types::LayoutOverrideFlags::FIXED_H;
    kpui::types::LayoutOverride::new_checked(CONNECTOR_WIDTH_PX, row_height_px, 0.0, 0.0, flags).ok()
}

/// Emits the `24px` center gutter with either a subtle hairline (unchanged row) or curved
/// multi-row Bezier connector ribbon plus interactive `>>` / `<<` arrows on the hunk's top row.
#[allow(dead_code, reason = "Superseded by dual-line-number center_gutter; retained for compatibility")]
#[allow(clippy::too_many_arguments, reason = "Passes ribbon geometry and optional hunk actions without allocating per row")]
pub(crate) fn emit_sbs_center_gutter(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    row_height_px: f32,
    band: Option<(ConnectorKind, usize, usize)>,
    actions: HunkGutterActions,
) {
    let styles = &context.styles.shell.git_diff;
    let colors = context.shell.theme.colors();
    writer.begin_container(node, styles.diff_center_gutter);
    let cmds = match band {
        None => {
            let mid_x = CONNECTOR_WIDTH_PX * 0.5;
            vec![VectorCommand::Line {
                from: Point::new(Px(mid_x), Px(0.0)),
                to: Point::new(Px(mid_x), Px(row_height_px)),
                stroke_width: Px(1.0),
                color: kpui::kit::with_alpha(colors.divider, 0.7),
            }]
        }
        Some((kind, row_in_hunk, hunk_len)) => {
            let base = match kind {
                ConnectorKind::Added => colors.git_a,
                ConnectorKind::Removed => colors.git_d,
                ConnectorKind::Modified => colors.git_m,
                ConnectorKind::Moved => super::overview_marks::moved_accent_color(colors),
            };
            build_hunk_ribbon_commands(kind, row_in_hunk, hunk_len, row_height_px, base)
        }
    };
    writer.canvas(node.child(1), styles.diff_center_gutter, cmds);
    if let Some(ov) = connector_ribbon_override(row_height_px) {
        writer.set_layout_override(ov);
    }
    if actions.revert_right.is_some() || actions.stage_left.is_some() {
        emit_hunk_gutter_arrows(writer, context, node, row_height_px, actions);
    }
    writer.end();
}

#[allow(dead_code, reason = "Retained alongside emit_sbs_center_gutter")]
fn emit_hunk_gutter_arrows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    row_height_px: f32,
    actions: HunkGutterActions,
) {
    let styles = &context.styles.shell.git_diff;
    let arrow_color = kpui::kit::with_alpha(context.shell.theme.colors().text_body, 0.92);
    let y = ((row_height_px - HUNK_ARROW_BTN_H_PX) * 0.5).max(0.0);
    let both = actions.revert_right.is_some() && actions.stage_left.is_some();
    let centered_x = (CONNECTOR_WIDTH_PX - HUNK_ARROW_BTN_W_PX) * 0.5;
    if let Some(revert) = actions.revert_right {
        let x = if both { 0.0 } else { centered_x };
        emit_hunk_arrow_btn(writer, parent.child(2), styles.diff_hunk_arrow_btn, (x, y), true, arrow_color, revert, &tr("git-diff-revert-hunk"));
    }
    if let Some(stage) = actions.stage_left {
        let x = if both { CONNECTOR_WIDTH_PX - HUNK_ARROW_BTN_W_PX } else { centered_x };
        emit_hunk_arrow_btn(writer, parent.child(3), styles.diff_hunk_arrow_btn, (x, y), false, arrow_color, stage, &tr("git-diff-stage-hunk"));
    }
}

#[cfg_attr(not(test), allow(dead_code, reason = "Retained for WP-E3 Bezier ribbon geometry tests"))]
fn eval_cubic_bezier(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), t: f32) -> (f32, f32) {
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
