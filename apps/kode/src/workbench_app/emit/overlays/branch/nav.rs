// @author kongweiguang
#![deny(unsafe_code)]

//! Single-source-of-truth keyboard navigation model for the topbar Branch popup.

use std::collections::BTreeSet;

use kode_git::{BranchEntry, BranchList, score_branch_query};

use super::{create_branch_fallback_label, filter_and_rank_branches};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::shell_state::ShellState;

/// Stable identifier for each top-section quick action row in the Branch popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuickActionId {
    UpdateProject,
    Commit,
    Push,
    NewBranch,
    NewWorktree,
    CheckoutTag,
}

/// Ordered navigable row target shared between emitters and `input/branch.rs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NavTarget {
    QuickAction(QuickActionId),
    MultiRepo(usize),
    MultiRepoBranch {
        repo_index: usize,
        branch: String,
    },
    BranchEntry {
        full_ref: String,
        is_local: bool,
    },
    CreateFallback(String),
}

/// Matches action labels and shortcut hints against the live branch search text.
#[must_use]
pub(crate) fn branch_action_matches(query: &str, label: &str, shortcut: &str) -> bool {
    let needle = query.trim().to_lowercase();
    needle.is_empty()
        || label.to_lowercase().contains(&needle)
        || shortcut.to_lowercase().contains(&needle)
}

/// Returns the ordered quick-action descriptors matching the emitter order.
pub(crate) fn quick_action_specs(alt_held: bool) -> [(QuickActionId, String, &'static str); 6] {
    let update_lbl = if alt_held {
        tr("git-branch-pull-rebase")
    } else {
        tr("git-branch-action-update")
    };
    [
        (QuickActionId::UpdateProject, update_lbl, "Ctrl+T"),
        (
            QuickActionId::Commit,
            tr("git-branch-action-commit"),
            "Ctrl+K",
        ),
        (
            QuickActionId::Push,
            tr("git-branch-action-push"),
            "Ctrl+Shift+K",
        ),
        (
            QuickActionId::NewBranch,
            tr("git-branch-action-new"),
            "Ctrl+Alt+N",
        ),
        (
            QuickActionId::NewWorktree,
            tr("git-branch-action-new-worktree"),
            "",
        ),
        (
            QuickActionId::CheckoutTag,
            tr("git-branch-checkout-tag"),
            "",
        ),
    ]
}

/// Collects every currently visible, interactive row in top-to-bottom visual order.
///
/// Both the popup emitters and keyboard handlers call this helper so `Up`/`Down` highlights
/// and `Enter` activations can never drift from filtered sections, expanded multi-repo
/// branches, or collapsed remote groups.
#[must_use]
pub(crate) fn collect_nav_targets(
    shell: &ShellState,
    branches: &BranchList,
    current_branch_label: &str,
) -> Vec<NavTarget> {
    let query = shell.branch_filter.trim();
    let multi = &shell.w6.git_multi;
    let has_any_repo = !multi.repos.is_empty()
        || !branches.local().is_empty()
        || !branches.remote().is_empty()
        || (!current_branch_label.trim().is_empty() && current_branch_label != "No repository");
    if !has_any_repo {
        return Vec::new();
    }
    let mut targets = Vec::with_capacity(32);
    for (id, label, shortcut) in quick_action_specs(shell.w6.branch_alt_held) {
        if branch_action_matches(query, &label, shortcut) {
            targets.push(NavTarget::QuickAction(id));
        }
    }
    if multi.is_multi_repo() {
        let lower_q = query.to_lowercase();
        for repo in multi
            .repos
            .iter()
            .filter(|repo| {
                lower_q.is_empty()
                    || repo.name.to_lowercase().contains(&lower_q)
                    || repo.branch.to_lowercase().contains(&lower_q)
                    || repo
                        .branches
                        .iter()
                        .any(|b| b.to_lowercase().contains(&lower_q))
            })
            .take(10)
        {
            targets.push(NavTarget::MultiRepo(repo.index));
            if repo.expanded {
                for branch in repo.branches.iter().take(12) {
                    targets.push(NavTarget::MultiRepoBranch {
                        repo_index: repo.index,
                        branch: branch.clone(),
                    });
                }
            }
        }
    }
    push_branch_group_targets(&mut targets, shell, branches, query);
    if create_branch_fallback_label(branches.local(), branches.remote(), query).is_some() {
        targets.push(NavTarget::CreateFallback(query.to_owned()));
    }
    targets
}

/// Appends visible Favorites, Recent, Local, and Remote branch rows matching `query`.
fn push_branch_group_targets(
    targets: &mut Vec<NavTarget>,
    shell: &ShellState,
    branches: &BranchList,
    query: &str,
) {
    let local = branches.local();
    let remote = branches.remote();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let find = |full_ref: &str| -> Option<&BranchEntry> {
        local
            .iter()
            .chain(remote.iter())
            .find(|branch| branch.full_ref() == full_ref)
    };
    let matches_query = |branch: &BranchEntry| {
        query.is_empty()
            || score_branch_query(branch.name(), query).is_some()
            || score_branch_query(branch.full_ref(), query).is_some()
    };
    let is_local_ref = |full_ref: &str| local.iter().any(|item| item.full_ref() == full_ref);
    let prefs = &shell.w6.branch_prefs;
    for full_ref in &prefs.favorites {
        if let Some(branch) = find(full_ref)
            && matches_query(branch)
        {
            seen.insert(branch.full_ref().to_owned());
            targets.push(NavTarget::BranchEntry {
                full_ref: branch.full_ref().to_owned(),
                is_local: is_local_ref(branch.full_ref()),
            });
        }
    }
    for full_ref in &prefs.recent {
        if seen.contains(full_ref) {
            continue;
        }
        if let Some(branch) = find(full_ref)
            && matches_query(branch)
        {
            seen.insert(branch.full_ref().to_owned());
            targets.push(NavTarget::BranchEntry {
                full_ref: branch.full_ref().to_owned(),
                is_local: is_local_ref(branch.full_ref()),
            });
        }
    }
    for branch in filter_and_rank_branches(local, query) {
        if seen.insert(branch.full_ref().to_owned()) {
            targets.push(NavTarget::BranchEntry {
                full_ref: branch.full_ref().to_owned(),
                is_local: true,
            });
        }
    }
    let remote_collapsed = query.is_empty() && shell.w6.branch_remote_collapsed;
    if !remote_collapsed {
        for branch in filter_and_rank_branches(remote, query) {
            if !seen.contains(branch.full_ref()) {
                targets.push(NavTarget::BranchEntry {
                    full_ref: branch.full_ref().to_owned(),
                    is_local: false,
                });
            }
        }
    }
}

/// Checks whether a given quick action is currently highlighted by the keyboard cursor.
#[must_use]
pub(crate) fn is_selected(
    shell: &ShellState,
    branches: &BranchList,
    current_branch_label: &str,
    target: &NavTarget,
) -> bool {
    let Some(idx) = shell.branch_flow.selected_row else {
        return false;
    };
    collect_nav_targets(shell, branches, current_branch_label)
        .get(idx)
        .is_some_and(|item| item == target)
}
