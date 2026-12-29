// @author kongweiguang
#![deny(unsafe_code)]

//! Width-aware topbar pill budgeting and localized branch labels.
//!
//! The topbar lays out with real flex content sizes.  Fixed eight-character cutoffs
//! silently disagreed with DirectWrite advances and caused either overlap or unused
//! space across the 420..1600px window sweep.  This module owns the measured budget
//! in one place so emission and tests share the exact same arithmetic.

use kode_git::{BranchList, RepoOpState};

use crate::workbench_app::chrome::tokens;
use crate::workbench_app::font_metrics::{
    text_width_px, truncate_prefix_with_ellipsis, ui_char_width_px,
};
use crate::workbench_app::i18n::{display_branch_label, tr};

/// Search (28) + gap (4) + Settings (28) + spacer (8) + three 40px flush caption controls.
const TOPBAR_RIGHT_CONTROLS_PX: f32 = 188.0;
/// Two 6px topbar gaps + menu slot (40px) + two 4px pill gaps (flush 0px right padding).
const TOPBAR_FIXED_RESERVE_PX: f32 = TOPBAR_RIGHT_CONTROLS_PX + 60.0;
/// Divider (1px) + four 4px gaps + three 28px Git quick-action buttons.
const TOPBAR_GIT_ACTIONS_PX: f32 = 101.0;
/// Badge container is a fixed 20x20 square.
const PROJECT_BADGE_PX: f32 = 20.0;
/// Visual icon square used by badge, branch glyph, and chevrons.
const TOPBAR_ICON_PX: f32 = 16.0;

/// Resolved pill text and widths for one viewport.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PillPlan {
    pub(crate) project_text: String,
    pub(crate) branch_text: String,
    pub(crate) show_branch: bool,
    pub(crate) show_aux: bool,
    pub(crate) show_git_actions: bool,
    pub(crate) project_width: f32,
    pub(crate) branch_width: f32,
    pub(crate) total_width: f32,
}

/// Returns the measured pixel budget available to the two topbar pills.
#[must_use]
pub(crate) fn pill_budget_px(viewport_width: f32) -> f32 {
    if !viewport_width.is_finite() {
        return 0.0;
    }
    (viewport_width - TOPBAR_FIXED_RESERVE_PX).max(0.0)
}

/// Plans project and branch pill text without ever exceeding the measured budget.
///
/// Full names win while they fit; otherwise the available text width is shared in
/// proportion to each label's natural width and truncated with a single ellipsis.
#[allow(
    clippy::too_many_lines,
    reason = "Single measured budget pass keeps emission and tests in lockstep"
)]
#[must_use]
pub(crate) fn plan_pills(
    viewport_width: f32,
    project_label: &str,
    branch_label: &str,
    aux_label: &str,
    has_git_repo: bool,
) -> PillPlan {
    let fs = tokens::font_scale();
    let gap = tokens::CONTROL_GAP.0;
    let pad = tokens::CONTROL_GAP.0 + tokens::spacing().s6().0;
    let project_font = fs.base().0;
    let branch_font = fs.sm().0;
    let project_overhead = PROJECT_BADGE_PX + TOPBAR_ICON_PX + pad + 2.0 * gap;
    let available = pill_budget_px(viewport_width);
    let project_natural = text_width_px(project_label, project_font);
    if branch_label.trim().is_empty() {
        let project_budget = (available - project_overhead).max(0.0).min(project_natural);
        let project_text =
            truncate_prefix_with_ellipsis(project_label, project_budget, project_font);
        let project_width = project_overhead + text_width_px(&project_text, project_font);
        return PillPlan {
            project_text,
            branch_text: String::new(),
            show_branch: false,
            show_aux: false,
            show_git_actions: false,
            project_width,
            branch_width: 0.0,
            total_width: project_width,
        };
    }
    let branch_overhead = 2.0 * TOPBAR_ICON_PX + pad + 2.0 * gap;
    let branch_aux_overhead = branch_overhead + gap;
    let branch_natural = text_width_px(branch_label, branch_font);
    let aux_natural = text_width_px(aux_label, branch_font);
    let project_ellipsis = ui_char_width_px(project_font, false);
    let branch_ellipsis = ui_char_width_px(branch_font, false);

    let full_with_aux =
        project_overhead + project_natural + branch_aux_overhead + branch_natural + aux_natural;
    let show_aux = !aux_label.is_empty() && full_with_aux <= available;
    let branch_fixed = if show_aux {
        branch_aux_overhead + aux_natural
    } else {
        branch_overhead
    };
    let full_width = project_overhead + project_natural + branch_fixed + branch_natural;
    if full_width <= available {
        let project_width = project_overhead + project_natural;
        let branch_width = branch_fixed + branch_natural;
        let show_git_actions = has_git_repo && full_width + TOPBAR_GIT_ACTIONS_PX <= available;
        return PillPlan {
            project_text: project_label.to_owned(),
            branch_text: branch_label.to_owned(),
            show_branch: true,
            show_aux,
            show_git_actions,
            project_width,
            branch_width,
            total_width: project_width + branch_width,
        };
    }

    let project_min = project_overhead + project_ellipsis;
    let branch_min = branch_fixed + branch_ellipsis;
    let show_branch = available >= project_min + branch_min;
    let text_available = (available - project_overhead - branch_fixed).max(0.0);
    let full_text = project_natural + branch_natural;
    let mut project_budget = if full_text > 0.0 {
        text_available * project_natural / full_text
    } else {
        0.0
    };
    project_budget = if project_natural <= project_ellipsis {
        project_natural
    } else {
        project_budget.clamp(project_ellipsis, project_natural)
    };
    let branch_lower = branch_ellipsis.min(branch_natural);
    let mut branch_budget = (text_available - project_budget)
        .max(branch_lower)
        .min(branch_natural);
    let leftover = text_available - project_budget - branch_budget;
    if leftover > 0.0 {
        let project_room = project_natural - project_budget;
        let add_project = leftover.min(project_room);
        project_budget += add_project;
        branch_budget += (leftover - add_project).min(branch_natural - branch_budget);
    }
    let project_text = truncate_prefix_with_ellipsis(project_label, project_budget, project_font);
    let branch_text = if show_branch {
        truncate_prefix_with_ellipsis(branch_label, branch_budget, branch_font)
    } else {
        String::new()
    };
    let project_width = project_overhead + text_width_px(&project_text, project_font);
    let branch_width = if show_branch {
        branch_fixed + text_width_px(&branch_text, branch_font)
    } else {
        0.0
    };
    PillPlan {
        project_text,
        branch_text,
        show_branch,
        show_aux: show_aux && show_branch,
        show_git_actions: false,
        project_width,
        branch_width,
        total_width: project_width + branch_width,
    }
}

/// Maps a non-normal repository operation to its existing Fluent label key.
#[must_use]
pub(crate) const fn repo_op_label_key(state: RepoOpState) -> Option<&'static str> {
    match state {
        RepoOpState::Normal => None,
        RepoOpState::Merge => Some("git-op-merge-name"),
        RepoOpState::Rebase => Some("git-op-rebase-name"),
        RepoOpState::CherryPick => Some("git-op-cherry-name"),
        RepoOpState::Revert => Some("git-op-revert-name"),
        RepoOpState::Bisect => Some("git-op-bisect-name"),
        RepoOpState::ApplyMailbox => Some("git-op-am-name"),
        _ => None,
    }
}

/// Builds the compact auxiliary branch label from real upstream divergence and repo state.
///
/// No upstream means no synthetic `0` counts.  Merge/rebase state remains visible even
/// when the branch has no tracking branch.
#[must_use]
pub(crate) fn branch_aux_label(branches: &BranchList, state: RepoOpState) -> String {
    let mut parts = Vec::new();
    if let Some(current) = branches.local().iter().find(|branch| branch.is_current())
        && current.upstream().is_some()
    {
        if current.behind() > 0 {
            parts.push(format!("↓{}", current.behind()));
        }
        if current.ahead() > 0 {
            parts.push(format!("↑{}", current.ahead()));
        }
    }
    if let Some(key) = repo_op_label_key(state) {
        parts.push(tr(key));
    }
    parts.join(" ")
}

/// Resolves the branch pill text, including the localized detached-HEAD sentinel.
#[must_use]
pub(crate) fn branch_display_label(branch: &str) -> String {
    if branch == "detached" {
        tr("git-branch-detached")
    } else {
        display_branch_label(branch)
    }
}

/// Builds the tooltip label that always exposes the complete branch name.
#[must_use]
pub(crate) fn branch_tooltip_label(branch: &str, aux_label: &str) -> String {
    let display = branch_display_label(branch);
    if aux_label.is_empty() {
        display
    } else {
        format!("{display} · {aux_label}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width_of_fit(text: &str, font: f32) -> f32 {
        text_width_px(text, font)
    }

    #[test]
    fn width_sweep_never_exceeds_budget_and_shows_both_pills_at_420() {
        let project = "personal-projects";
        let branch = "feature/wave-8.5b-polish";
        let mut previous_total = 0.0;
        for width in 420..=1600 {
            let plan = plan_pills(width as f32, project, branch, "↓2 ↑1", true);
            assert!(
                plan.total_width <= pill_budget_px(width as f32) + 0.01,
                "width {width}"
            );
            assert!(plan.show_branch, "branch must stay visible at {width}");
            assert!(
                plan.total_width + 0.01 >= previous_total,
                "pills must not jump narrower"
            );
            previous_total = plan.total_width;
        }
    }

    #[test]
    fn long_cjk_labels_truncate_on_measured_pixels() {
        let project = "个人工作台超长项目名称测试";
        let branch = "功能分支/超长中文分支名称需要优雅省略";
        let plan = plan_pills(420.0, project, branch, "", true);
        assert!(plan.show_branch);
        assert!(plan.total_width <= pill_budget_px(420.0) + 0.01);
        assert!(plan.project_text.ends_with('…') || plan.project_text == project);
        assert!(plan.branch_text.ends_with('…') || plan.branch_text == branch);
        assert!(
            width_of_fit(&plan.project_text, tokens::font_scale().base().0) <= plan.project_width
        );
        assert!(width_of_fit(&plan.branch_text, tokens::font_scale().sm().0) <= plan.branch_width);
    }

    #[test]
    fn aux_counts_collapse_before_names_when_space_is_tight() {
        let wide = plan_pills(1600.0, "kode", "main", "↓2 ↑3", true);
        assert!(wide.show_aux);
        assert!(wide.show_git_actions);
        assert_eq!(wide.project_text, "kode");
        assert_eq!(wide.branch_text, "main");
        assert!(!plan_pills(1600.0, "kode", "No repository", "", false).show_git_actions);

        let narrow = plan_pills(
            420.0,
            "personal-projects",
            "feature/long-branch-name",
            "↓2 ↑3",
            true,
        );
        assert!(!narrow.show_aux);
        assert!(!narrow.show_git_actions);
        assert!(narrow.show_branch);
    }

    #[test]
    fn no_upstream_has_no_fake_counts_and_merge_state_stays_visible() {
        let branches = BranchList::default();
        assert_eq!(branch_aux_label(&branches, RepoOpState::Normal), "");
        assert_eq!(
            branch_aux_label(&branches, RepoOpState::Merge),
            tr("git-op-merge-name")
        );
        assert_eq!(repo_op_label_key(RepoOpState::Normal), None);
        assert_eq!(
            repo_op_label_key(RepoOpState::ApplyMailbox),
            Some("git-op-am-name")
        );
    }

    #[test]
    fn blank_branch_hides_branch_pill_and_git_actions() {
        let plan = plan_pills(1280.0, "kode", "   ", "", false);
        assert!(!plan.show_branch);
        assert!(!plan.show_aux);
        assert!(!plan.show_git_actions);
        assert_eq!(plan.branch_width, 0.0);
        assert!(plan.branch_text.is_empty());
        assert_eq!(plan.project_text, "kode");
    }

    #[test]
    fn detached_and_no_repo_labels_are_localized() {
        assert_eq!(branch_display_label("detached"), tr("git-branch-detached"));
        assert_eq!(branch_display_label("No repository"), tr("git-no-repo"));
        assert_eq!(
            branch_tooltip_label("feature/x", "Merge"),
            format!("feature/x · Merge")
        );
    }
}
