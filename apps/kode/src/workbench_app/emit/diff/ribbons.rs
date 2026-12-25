// @author kongweiguang
#![deny(unsafe_code)]

//! Approved v5 `108px` center Ln+Bezier column geometry, `420ms` revert anim, and dual-lane ruler.

use kode_core::i18n::ArgValue;
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr_args;

/// Left line-number sub-column width (right-aligned, tabular numerals).
pub(crate) const LEFT_LN_WIDTH_PX: f32 = 36.0;
/// Center cubic Bezier ribbon width inside the Diff center column.
pub(crate) const CENTER_BEZIER_WIDTH_PX: f32 = 18.0;
/// Right line-number sub-column width (left-aligned, tabular numerals).
pub(crate) const RIGHT_LN_WIDTH_PX: f32 = 36.0;
/// Partial line-staging checkbox slot width (`12x12` centered box).
pub(crate) const CHECKBOX_SLOT_WIDTH_PX: f32 = 18.0;
/// Total Approved v5 center column width (`36 + 18 + 36 + 18 = 108.0px`).
pub(crate) const CENTER_COLUMN_WIDTH_PX: f32 =
    LEFT_LN_WIDTH_PX + CENTER_BEZIER_WIDTH_PX + RIGHT_LN_WIDTH_PX + CHECKBOX_SLOT_WIDTH_PX;
/// Height of the `N unchanged lines` fold bar with centered `↕` handle.
pub(crate) const FOLD_BAR_HEIGHT_PX: f32 = 24.0;
/// Duration of the `»` hunk revert fade/collapse animation in milliseconds.
pub(crate) const HUNK_REVERT_ANIM_MS: f32 = 420.0;

/// Embedded dual-lane overview ruler constants strictly inside `SCROLLBAR_HIT = 12.0px`.
pub(crate) const RULER_TRACK_WIDTH_PX: f32 = 12.0;
pub(crate) const RULER_DEL_CONFLICT_X: f32 = 1.0;
pub(crate) const RULER_DEL_CONFLICT_W: f32 = 4.0;
pub(crate) const RULER_ADD_MOD_X: f32 = 6.0;
pub(crate) const RULER_ADD_MOD_W: f32 = 4.0;

const _: () = assert!((CENTER_COLUMN_WIDTH_PX - 108.0).abs() < f32::EPSILON);
const _: () = assert!(RULER_DEL_CONFLICT_X + RULER_DEL_CONFLICT_W <= 5.0);
const _: () = assert!(RULER_ADD_MOD_X + RULER_ADD_MOD_W <= 10.0);
const _: () = assert!(RULER_ADD_MOD_X + RULER_ADD_MOD_W <= RULER_TRACK_WIDTH_PX);

/// Closed cubic Bezier ribbon polygon linking a left vertical span to a right vertical span.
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiffRulerKind {
    Deleted,
    #[cfg_attr(not(test), allow(dead_code, reason = "Emitted by 3-Pane Merge overview ruler"))]
    Conflict,
    Added,
    Modified,
}

/// Positioned overview ruler rectangle strictly contained inside `0..12.0px`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DiffRulerRect {
    pub(crate) x_px: f32,
    pub(crate) y_px: f32,
    pub(crate) w_px: f32,
    pub(crate) h_px: f32,
    pub(crate) kind: DiffRulerKind,
}

/// Collects dual-lane overview ruler marks from aligned `DiffViewRow` entries.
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
            DiffRulerRect {
                x_px,
                y_px,
                w_px,
                h_px,
                kind,
            }
        })
        .collect()
}

/// Emits dual-lane overview ruler tick nodes positioned strictly inside `0..12px` track bounds.
pub(crate) fn emit_ruler_ticks(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    rects: &[DiffRulerRect],
) {
    let styles = &context.styles.shell.git_diff;
    for (idx, rect) in rects.iter().take(64).enumerate() {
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

/// Emits the Approved v5 `24px` unchanged-lines fold bar with centered `↕` handle.
pub(crate) fn emit_fold_bar_v5(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    line_count: u64,
    expanded: bool,
    toggle_action: BoundAction,
) {
    let label = if expanded {
        tr_args(
            "git-diff-collapse-unchanged",
            &[("count", ArgValue::Int(line_count as i64))],
        )
    } else {
        tr_args(
            "git-diff-expand-unchanged",
            &[("count", ArgValue::Int(line_count as i64))],
        )
    };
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
    writer.text_styled(node.child(1), context.styles.text.inherit_sm, &label);
    writer.end();
}

/// Builds a filled `VectorCommand::FillPolygon` ribbon connecting left/right row spans.
#[must_use]
pub(crate) fn build_ribbon_polygon(
    ribbon: BezierRibbon,
    color: kpui::types::Color,
    segments: usize,
) -> kpui::types::VectorCommand {
    let steps = segments.max(2);
    let mut points = Vec::with_capacity((steps + 1) * 2);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let (x, y) = ribbon.top_point(t);
        points.push(kpui::types::Point::new(kpui::types::Px(x), kpui::types::Px(y)));
    }
    for i in (0..=steps).rev() {
        let t = i as f32 / steps as f32;
        let (x, y) = ribbon.bottom_point(t);
        points.push(kpui::types::Point::new(kpui::types::Px(x), kpui::types::Px(y)));
    }
    kpui::types::VectorCommand::FillPolygon { points, color }
}

/// Emits a live `SlotKind::Canvas` cubic Bezier connector ribbon in the side-by-side Diff gutter.
pub(crate) fn emit_connector_ribbon(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: kpui::prelude::StyleId,
    color: kpui::types::Color,
    row_height_px: f32,
) {
    let ribbon = BezierRibbon::new(0.0, CENTER_BEZIER_WIDTH_PX, 1.0, row_height_px - 1.0, 1.0, row_height_px - 1.0);
    let cmd = build_ribbon_polygon(ribbon, color, 6);
    writer.canvas(node, style, vec![cmd]);
    if let Ok(ov) = kpui::types::LayoutOverride::new_checked(
        CENTER_BEZIER_WIDTH_PX,
        row_height_px,
        0.0,
        0.0,
        kpui::types::LayoutOverrideFlags::FIXED_W | kpui::types::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
}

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
