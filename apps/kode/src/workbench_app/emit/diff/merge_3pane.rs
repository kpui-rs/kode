// @author kongweiguang
#![deny(unsafe_code)]

//! Full-width 3-Pane Merge workbench (`PANE_MIN = 240px`, dual `48px` Bezier transfer ribbons, `44px` footer).

use kode_core::i18n::ArgValue;
use kode_git::ThreeWayMergeState;
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::ribbons::BezierRibbon;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::{tr, tr_args};

/// Minimum width of each pane inside the full-width 3-Pane Merge view (logical px).
#[cfg_attr(not(test), allow(dead_code, reason = "Layout constraint used by 3-Pane Merge splitter sizing"))]
pub(crate) const MERGE_PANE_MIN_W_PX: f32 = 240.0;
/// Width of each curved Bezier transfer ribbon between adjacent merge panes (logical px).
#[cfg_attr(not(test), allow(dead_code, reason = "Used by merge_transfer_ribbon geometry helper"))]
pub(crate) const MERGE_TRANSFER_RIBBON_W_PX: f32 = 48.0;
/// Height of the bottom 3-Pane Merge footer bar (`Apply & Mark Resolved`).
#[cfg_attr(not(test), allow(dead_code, reason = "Footer height constant matching v5 merge spec"))]
pub(crate) const MERGE_FOOTER_HEIGHT_PX: f32 = 44.0;

/// Saved side/bottom dock visibility restored when exiting the full-width 3-Pane Merge view.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by controller entering/exiting 3-Pane Merge"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DockCollapseSnapshot {
    pub(crate) left_open: bool,
    pub(crate) right_open: bool,
    pub(crate) bottom_open: bool,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by controller entering/exiting 3-Pane Merge"))]
impl DockCollapseSnapshot {
    /// Captures live dock visibility before entering full-width 3-Pane Merge.
    #[allow(clippy::fn_params_excessive_bools, reason = "Represents left, right, and bottom dock open states directly")]
    #[must_use]
    pub(crate) const fn capture(left_open: bool, right_open: bool, bottom_open: bool) -> Self {
        Self {
            left_open,
            right_open,
            bottom_open,
        }
    }

    /// Returns the collapsed visibility flags used while 3-Pane Merge is active.
    #[must_use]
    pub(crate) const fn collapsed_for_merge() -> (bool, bool, bool) {
        (false, false, false)
    }

    /// Returns the saved visibility tuple to restore when exiting 3-Pane Merge.
    #[must_use]
    pub(crate) const fn restore(self) -> (bool, bool, bool) {
        (self.left_open, self.right_open, self.bottom_open)
    }
}

/// Computes `git add -- <path>` arguments issued on the Write Lane when `unresolved == 0`.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by Write Lane auto-stage after Apply & Mark Resolved"))]
#[must_use]
pub(crate) fn auto_stage_args_for_resolved(path: &str) -> Vec<String> {
    vec!["add".to_owned(), "--".to_owned(), path.to_owned()]
}

/// Builds left or right `48.0px` cubic Bezier transfer ribbon geometry for a merge chunk.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by kpui_canvas 48px merge transfer pass"))]
#[must_use]
pub(crate) const fn merge_transfer_ribbon(
    x0: f32,
    src_top: f32,
    src_bottom: f32,
    dst_top: f32,
    dst_bottom: f32,
) -> BezierRibbon {
    BezierRibbon::new(
        x0,
        MERGE_TRANSFER_RIBBON_W_PX,
        src_top,
        src_bottom,
        dst_top,
        dst_bottom,
    )
}

/// Fluent keys exposed by the inline editor conflict action strip above `<<<<<<<` markers.
pub(crate) const INLINE_CONFLICT_ACTION_KEYS: [&str; 4] = [
    "git-merge-inline-accept-current",
    "git-merge-inline-accept-incoming",
    "git-merge-inline-accept-both",
    "git-merge-inline-3pane",
];

/// Emits the compact inline conflict action strip above a `<<<<<<<` marker in the editor.
pub(crate) fn emit_inline_conflict_strip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    unresolved_count: usize,
    actions: [Option<BoundAction>; 4],
) {
    let styles = &context.styles.shell.git_diff;
    let badge = tr_args(
        "git-merge-inline-remaining",
        &[("count", ArgValue::Int(unresolved_count as i64))],
    );
    writer.container(node, styles.diff_fold_bar, |writer| {
        for (idx, key) in INLINE_CONFLICT_ACTION_KEYS.iter().enumerate() {
            let chip = node.child(idx as u64 + 1);
            writer.begin_container(chip, styles.log_chip);
            if let Some(bound) = actions[idx] {
                writer.on_click(bound);
            }
            let label = tr(key);
            writer.text_styled(chip.child(1), context.styles.text.inherit_sm, &label);
            writer.end();
        }
        writer.text_styled(node.child(10), context.styles.text.warn, &badge);
    });
}

/// Emits the full-width 3-Pane Merge shell header and `44px` footer summary.
pub(crate) fn emit_merge_3pane_shell(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &ThreeWayMergeState,
    apply_action: Option<BoundAction>,
    cancel_action: Option<BoundAction>,
) {
    let styles = &context.styles.shell.git_diff;
    let (resolved, unresolved) = state.conflict_counts();
    let header_title = if state.no_common_ancestor {
        tr("git-merge-header-no-base")
    } else if state.readonly_commit_review {
        tr("git-merge-header-readonly")
    } else {
        tr("git-merge-header-editable")
    };
    writer.container(node, styles.diff_scroll, |writer| {
        let hdr = node.child(1);
        writer.container(hdr, styles.diff_header_row, |writer| {
            writer.text_styled(hdr.child(1), context.styles.text.muted, &header_title);
        });
        let footer = node.child(2);
        writer.container(footer, styles.diff_toolbar, |writer| {
            let status = tr_args(
                "git-merge-footer-status",
                &[
                    ("resolved", ArgValue::Int(resolved as i64)),
                    ("remaining", ArgValue::Int(unresolved as i64)),
                ],
            );
            writer.text_styled(footer.child(1), context.styles.text.muted, &status);
            if let Some(cancel) = cancel_action {
                writer.begin_container(footer.child(2), styles.log_chip);
                writer.on_click(cancel);
                let cancel_label = tr("common-cancel");
                writer.text_styled(footer.child(2).child(1), context.styles.text.inherit_sm, &cancel_label);
                writer.end();
            }
            if !state.readonly_commit_review && unresolved == 0 {
                writer.begin_container(footer.child(3), styles.log_chip_active);
                if let Some(apply) = apply_action {
                    writer.on_click(apply);
                }
                let apply_label = tr("git-merge-apply-resolved");
                writer.text_styled(
                    footer.child(3).child(1),
                    context.styles.text.inherit_sm,
                    &apply_label,
                );
                writer.end();
            }
        });
    });
}
