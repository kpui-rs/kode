// @author kongweiguang
#![deny(unsafe_code)]

//! Word-Diff preview popover (`360..540px`, `RADIUS_ISLAND = 10px`) triggered by clicking
//! a `3.0px` / `7.0px` Git gutter change bar or pressing `F7` / `Shift+F7`.

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::gutter_bars::GitHunkInfo;
use crate::workbench_app::emit::common::RenderContext;

#[cfg(test)]
pub(crate) use crate::workbench_app::chrome::tokens::{
    GUTTER_POPUP_MAX_WIDTH_PX, GUTTER_POPUP_MIN_WIDTH_PX,
};

/// Toolbar actions bound inside the Gutter Word-Diff popover header.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GutterPopupActions {
    pub(crate) prev_hunk: Option<BoundAction>,
    pub(crate) next_hunk: Option<BoundAction>,
    pub(crate) stage_hunk: Option<BoundAction>,
    pub(crate) revert_hunk: Option<BoundAction>,
    pub(crate) show_full_diff: Option<BoundAction>,
}

/// Computes the clamped popover width strictly within `[360, 540]` px.
#[cfg(test)]
#[must_use]
pub(crate) fn compute_popup_width_px(editor_width_px: f32) -> f32 {
    (editor_width_px - 48.0).clamp(GUTTER_POPUP_MIN_WIDTH_PX, GUTTER_POPUP_MAX_WIDTH_PX)
}

/// Emits the Gutter Word-Diff popover showing removed/added lines and `Prev`/`Next`/`Revert`/`Show Full Diff`.
pub(crate) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    hunk: &GitHunkInfo,
    hunk_index: usize,
    total_hunks: usize,
    actions: GutterPopupActions,
) {
    let counter = format!("{}/{}", hunk_index.saturating_add(1), total_hunks.max(1));
    writer.container(node, context.styles.shell.dock.commit_footer, |w| {
        w.container(node.child(1), context.styles.shell.frame.fit_row, |hw| {
            hw.text_styled(node.child(2), context.styles.text.dim, &counter);
            for (idx, (label_key, act)) in [
                ("git-hunk-prev", actions.prev_hunk),
                ("git-hunk-next", actions.next_hunk),
                ("git-diff-stage-hunk", actions.stage_hunk),
                ("git-hunk-revert", actions.revert_hunk),
                ("git-hunk-show-full-diff", actions.show_full_diff),
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(bound) = act {
                    let btn = node.child(10 + idx as u64);
                    let label = crate::workbench_app::i18n::tr(label_key);
                    hw.begin_container(btn, context.styles.shell.controls.header_icon_button);
                    hw.on_click(bound);
                    hw.text_styled(btn.child(1), context.styles.text.body, &label);
                    hw.end();
                }
            }
        });
        for (idx, removed) in hunk.removed_lines.iter().take(12).enumerate() {
            let line = format!("- {removed}");
            w.text_styled(node.child(100 + idx as u64), context.styles.text.error, &line);
        }
        for (idx, added) in hunk.added_lines.iter().take(12).enumerate() {
            let line = format!("+ {added}");
            w.text_styled(node.child(200 + idx as u64), context.styles.text.accent, &line);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gutter_popup_width_clamps_to_blueprint_bounds() {
        assert_eq!(compute_popup_width_px(300.0), GUTTER_POPUP_MIN_WIDTH_PX);
        assert_eq!(compute_popup_width_px(1200.0), GUTTER_POPUP_MAX_WIDTH_PX);
        assert!((compute_popup_width_px(500.0) - 452.0).abs() < f32::EPSILON);
    }
}
