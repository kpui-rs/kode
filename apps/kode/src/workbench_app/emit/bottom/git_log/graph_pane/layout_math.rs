// @author kongweiguang
#![deny(unsafe_code)]

//! Exact pixel math keeping Git Log commit-row timestamps unclipped at narrow viewports.

use kode_git::MAX_VISIBLE_LANES;

use super::super::canvas_graph::LANE_WIDTH_PX;
use super::super::{LOG_BRANCHES_WIDTH_PX, LOG_RAIL_WIDTH_PX};
use crate::workbench_app::chrome::tokens::{
    DEFAULT_GIT_DETAILS_WIDTH_PX, MIN_GIT_REFS_WIDTH_PX, SPLITTER_HIT_PX, STRIPE_W,
};
use crate::workbench_app::layout_prefs::GitPaneVisibility;

/// Minimum rendered width enforced by `refs_pane::emit_refs_pane`.
pub(in crate::workbench_app::emit::bottom::git_log) const RENDERED_MIN_REFS_W_PX: f32 = 180.0;
/// Minimum rendered width enforced by `details_pane::emit`.
pub(in crate::workbench_app::emit::bottom::git_log) const RENDERED_MIN_DETAILS_W_PX: f32 = 300.0;
/// Fixed width of the Author column inside each 22px commit row.
pub(super) const AUTHOR_COL_WIDTH_PX: f32 = 104.0;
/// Fixed width of the `YYYY-MM-DD HH:mm` Timestamp column inside each 22px commit row.
pub(super) const DATE_COL_WIDTH_PX: f32 = 118.0;
/// Horizontal padding (`6 + 8`) + `3px` repo stripe + `6px` gaps between row children.
const ROW_CHROME_WITH_BADGES_PX: f32 = 14.0 + 3.0 + 36.0;
const ROW_CHROME_NO_BADGES_PX: f32 = 14.0 + 3.0 + 30.0;
/// Conservative average advance per ASCII display column for proportional UI fonts.
const SUBJECT_PX_PER_COL: f32 = 7.5;
/// Extra safety gutter ensuring timestamps never kiss or clip past the right clip edge.
const RIGHT_SAFETY_MARGIN_PX: f32 = 8.0;

/// Computes the exact rendered width available to the center Git Log list pane.
///
/// Mirrors `emit.rs`, `refs_pane.rs`, `details_pane.rs`, and `emit_git_splitter` identically so
/// `list_w` never overestimates available horizontal room at `1280x820` or custom pane widths.
#[must_use]
pub(super) fn compute_git_log_list_width(
    viewport_width: f32,
    panes: GitPaneVisibility,
    effective_refs_w: f32,
    effective_details_w: f32,
) -> f32 {
    let refs_w = if panes.refs_visible {
        effective_refs_w.max(RENDERED_MIN_REFS_W_PX)
    } else {
        0.0
    };
    let details_w = if panes.details_visible {
        effective_details_w.max(RENDERED_MIN_DETAILS_W_PX)
    } else {
        0.0
    };
    let outer_stripes = 2.0 * STRIPE_W;
    let rail_and_divider = LOG_RAIL_WIDTH_PX + 1.0;
    let refs_and_splitter = if panes.refs_visible {
        refs_w + SPLITTER_HIT_PX
    } else {
        0.0
    };
    let details_and_splitter = if panes.details_visible {
        details_w + SPLITTER_HIT_PX
    } else {
        0.0
    };
    let raw = viewport_width
        - outer_stripes
        - rail_and_divider
        - refs_and_splitter
        - details_and_splitter;
    raw.max(MIN_GIT_REFS_WIDTH_PX + 110.0)
}

/// Computes the fallback list width when `w10` layout preferences are absent.
#[must_use]
pub(super) fn fallback_git_log_list_width(
    viewport_width: f32,
    panes: GitPaneVisibility,
) -> f32 {
    compute_git_log_list_width(
        viewport_width,
        panes,
        LOG_BRANCHES_WIDTH_PX,
        DEFAULT_GIT_DETAILS_WIDTH_PX,
    )
}

/// Computes the safe maximum display-column budget for the commit subject before truncation.
#[must_use]
pub(super) fn compute_subject_cols(
    list_w: f32,
    lanes: usize,
    badges_w: f32,
    has_badges: bool,
) -> usize {
    let graph_w = (lanes.clamp(1, MAX_VISIBLE_LANES) as f32) * LANE_WIDTH_PX;
    let chrome = if has_badges {
        ROW_CHROME_WITH_BADGES_PX
    } else {
        ROW_CHROME_NO_BADGES_PX
    };
    let remaining_for_subject = list_w
        - graph_w
        - AUTHOR_COL_WIDTH_PX
        - DATE_COL_WIDTH_PX
        - chrome
        - badges_w
        - RIGHT_SAFETY_MARGIN_PX;
    if remaining_for_subject <= SUBJECT_PX_PER_COL * 6.0 {
        return 6;
    }
    (remaining_for_subject / SUBJECT_PX_PER_COL).floor() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_1280_list_width_accounts_for_real_min_panes_and_splitters() {
        let panes = GitPaneVisibility { refs_visible: true, details_visible: true };
        let list_w = compute_git_log_list_width(1280.0, panes, 164.0, 300.0);
        // 1280 - 80 stripes - 29 rail+div - 184 refs+split - 304 details+split = 683
        assert!((list_w - 683.0).abs() < 0.01);
        // Subject + badges + author + date + chrome + safety must never exceed list_w.
        let badges_w = 120.0;
        let cols = compute_subject_cols(list_w, 2, badges_w, true);
        let row_used = cols as f32 * SUBJECT_PX_PER_COL
            + badges_w
            + 2.0 * LANE_WIDTH_PX
            + AUTHOR_COL_WIDTH_PX
            + DATE_COL_WIDTH_PX
            + ROW_CHROME_WITH_BADGES_PX
            + RIGHT_SAFETY_MARGIN_PX;
        assert!(
            row_used <= list_w + 0.01,
            "row_used={row_used} exceeded list_w={list_w}"
        );
    }

    #[test]
    fn wide_custom_panes_shrink_subject_so_timestamp_never_clips() {
        let panes = GitPaneVisibility { refs_visible: true, details_visible: true };
        let list_w = compute_git_log_list_width(1280.0, panes, 230.0, 340.0);
        // 1280 - 80 - 29 - 234 - 344 = 593
        assert!((list_w - 593.0).abs() < 0.01);
        let badges_w = 110.0;
        let cols = compute_subject_cols(list_w, 3, badges_w, true);
        let row_used = cols as f32 * SUBJECT_PX_PER_COL
            + badges_w
            + 3.0 * LANE_WIDTH_PX
            + AUTHOR_COL_WIDTH_PX
            + DATE_COL_WIDTH_PX
            + ROW_CHROME_WITH_BADGES_PX
            + RIGHT_SAFETY_MARGIN_PX;
        assert!(row_used <= list_w + 0.01);
        assert!(cols < 40);
    }

    #[test]
    fn collapsing_refs_and_details_expands_subject_budget() {
        let both_open = compute_git_log_list_width(
            1280.0,
            GitPaneVisibility { refs_visible: true, details_visible: true },
            164.0,
            300.0,
        );
        let refs_closed = compute_git_log_list_width(
            1280.0,
            GitPaneVisibility { refs_visible: false, details_visible: true },
            164.0,
            300.0,
        );
        let both_closed = compute_git_log_list_width(
            1280.0,
            GitPaneVisibility { refs_visible: false, details_visible: false },
            164.0,
            300.0,
        );
        assert!(refs_closed > both_open + 180.0);
        assert!(both_closed > refs_closed + 300.0);
    }
}
