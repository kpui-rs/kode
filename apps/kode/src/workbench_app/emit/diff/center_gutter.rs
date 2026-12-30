// @author kongweiguang
#![deny(unsafe_code)]

//! Unified `108px` center dual-line-number gutter (`left_ln | >> | right_ln | [ ]`) for 1:1 Side-by-Side Diff.

use kode_git::{ConnectorKind, DiffRow, DiffViewRow};
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};
use kpui::types::{Color, Point, Px, VectorCommand};

use super::gutter_widgets::{
    HUNK_ARROW_BTN_H_PX, HUNK_ARROW_BTN_W_PX, emit_hunk_arrow_btn, emit_positioned_checkbox,
    fixed_box,
};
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

/// Builds translucent band fill and edge-border commands matching `git_diff.rs` pane tints.
///
/// Reuses the exact `34/255` (add/del) and `28/255` (mod) tint alphas so the center dual-gutter
/// band connects seamlessly into the adjacent code panes with zero vertical seam across all themes.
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
    let (base, fill_alpha, x0, x1) = match kind {
        ConnectorKind::Added => (colors.git_a, 34.0 / 255.0, ARROW_SLOT_X_PX, DIFF_CENTER_COLUMN_WIDTH_PX),
        ConnectorKind::Removed => (colors.git_d, 34.0 / 255.0, 0.0, RIGHT_LN_X_PX),
        ConnectorKind::Modified => (colors.git_m, 28.0 / 255.0, 0.0, DIFF_CENTER_COLUMN_WIDTH_PX),
    };
    let fill = kpui::kit::with_alpha(base, fill_alpha);
    let border = kpui::kit::with_alpha(base, 0.56);
    let is_top = row_in_hunk == 0;
    let is_bot = row_in_hunk + 1 >= hunk_len.max(1);
    let mut cmds = Vec::with_capacity(4);
    cmds.push(VectorCommand::FillPolygon {
        points: vec![
            Point::new(Px(x0), Px(0.0)),
            Point::new(Px(x1), Px(0.0)),
            Point::new(Px(x1), Px(row_height_px)),
            Point::new(Px(x0), Px(row_height_px)),
        ],
        color: fill,
    });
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
        let arrow_color = kpui::kit::with_alpha(colors.text_body, 0.92);
        let arrow_x = ARROW_SLOT_X_PX + (DIFF_CENTER_BEZIER_WIDTH_PX - HUNK_ARROW_BTN_W_PX) * 0.5;
        let arrow_y = ((item.row_height_px - HUNK_ARROW_BTN_H_PX) * 0.5).max(0.0);
        emit_hunk_arrow_btn(
            writer,
            node.child(2),
            styles.diff_hunk_arrow_btn,
            (arrow_x, arrow_y),
            true,
            arrow_color,
            revert,
            &tr("git-diff-revert-hunk"),
        );
    }

    if let Some(stage) = item.actions.stage_left {
        let checked = item.line_checkbox.is_some_and(|cb| cb.checked);
        emit_positioned_checkbox(
            writer,
            context,
            node.child(3),
            (CHECKBOX_SLOT_X_PX, 0.0),
            checked,
            Some(stage),
            &tr("git-diff-stage-hunk"),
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
