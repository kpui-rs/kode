// @author kongweiguang
#![deny(unsafe_code)]

//! Commit button validation hints, already-pushed amend guard, and undo impact summary.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kode_core::i18n::ArgValue;
use kode_git::{ChangeTreeEntry, StageCheckState};
use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::{tr, tr_args, tr_count};

/// Reason the Commit button cannot currently complete, surfaced next to the action buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommitBlocker {
    /// One or more files have unresolved merge conflicts.
    UnresolvedConflicts { count: usize },
    /// No files are staged and Amend is not enabled.
    NothingStaged,
    /// The commit message is empty or whitespace-only.
    EmptyMessage,
    /// At least one staged file has unsaved edits in an open editor buffer.
    DirtyStagedFiles { first_path: String },
}

/// Inputs used to evaluate the live commit blocker near the Commit button.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CommitBlockerInput<'a> {
    pub(crate) entries: &'a [ChangeTreeEntry],
    pub(crate) message: &'a str,
    pub(crate) amend: bool,
    pub(crate) has_head: bool,
    pub(crate) first_dirty_staged_path: Option<&'a str>,
}

/// Computes the highest-priority reason a commit press will currently be refused.
#[must_use]
pub(crate) fn evaluate_commit_blocker(input: CommitBlockerInput<'_>) -> Option<CommitBlocker> {
    let conflict_count = input
        .entries
        .iter()
        .filter(|entry| entry.stage_state() == StageCheckState::Conflict)
        .count();
    if conflict_count > 0 {
        return Some(CommitBlocker::UnresolvedConflicts {
            count: conflict_count,
        });
    }
    let staged_count = input
        .entries
        .iter()
        .filter(|entry| entry.has_staged_changes())
        .count();
    if !input.amend && staged_count == 0 {
        return Some(CommitBlocker::NothingStaged);
    }
    if input.amend && !input.has_head {
        return Some(CommitBlocker::NothingStaged);
    }
    if input.message.trim().is_empty() {
        return Some(CommitBlocker::EmptyMessage);
    }
    if let Some(path) = input.first_dirty_staged_path {
        return Some(CommitBlocker::DirtyStagedFiles {
            first_path: path.to_owned(),
        });
    }
    None
}

/// Returns `true` when `HEAD` appears to be already pushed to its configured upstream branch.
///
/// Used to warn before amending or undoing a commit that others may already have fetched.
#[must_use]
pub(crate) const fn is_head_already_pushed(has_upstream: bool, ahead_of_upstream: u32) -> bool {
    has_upstream && ahead_of_upstream == 0
}

/// Inputs used to construct an [`UndoImpactSummary`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UndoImpactInput {
    pub(crate) short_oid: Option<String>,
    pub(crate) subject: Option<String>,
    pub(crate) has_partial_staging: bool,
    pub(crate) has_upstream: bool,
    pub(crate) ahead_of_upstream: u32,
    pub(crate) has_parent: bool,
}

/// Impact preview presented before unwinding the latest commit via soft reset.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Used by undo impact confirmation banner follow-up."
    )
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UndoImpactSummary {
    pub(crate) short_oid: Option<String>,
    pub(crate) subject: Option<String>,
    pub(crate) has_partial_staging: bool,
    pub(crate) already_pushed: bool,
    pub(crate) is_root_commit: bool,
}

#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Used by undo impact confirmation banner follow-up."
    )
)]
impl UndoImpactSummary {
    /// Builds a structured undo impact summary from live commit and branch metadata.
    #[must_use]
    pub(crate) fn from_inputs(input: UndoImpactInput) -> Self {
        Self {
            short_oid: input.short_oid,
            subject: input.subject,
            has_partial_staging: input.has_partial_staging,
            already_pushed: is_head_already_pushed(input.has_upstream, input.ahead_of_upstream),
            is_root_commit: !input.has_parent,
        }
    }
}

/// Per-repository commit draft storage so switching workspaces never loses unsent messages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RepoDraftStore {
    drafts: BTreeMap<PathBuf, String>,
}

impl RepoDraftStore {
    /// Saves `text` for `repo_root`, deleting the entry when empty/whitespace-only.
    pub(crate) fn keep(&mut self, repo_root: PathBuf, text: &str) {
        if text.trim().is_empty() {
            self.drafts.remove(&repo_root);
        } else {
            self.drafts.insert(repo_root, text.to_owned());
        }
    }

    /// Restores and removes the saved draft for `repo_root`, if any.
    pub(crate) fn take(&mut self, repo_root: &Path) -> Option<String> {
        self.drafts.remove(repo_root)
    }

    /// Returns the saved draft for `repo_root` without removing it.
    #[cfg(test)]
    pub(crate) fn get(&self, repo_root: &Path) -> Option<&str> {
        self.drafts.get(repo_root).map(String::as_str)
    }

    /// Clears the saved draft for `repo_root` after a successful commit.
    pub(crate) fn clear(&mut self, repo_root: &Path) {
        self.drafts.remove(repo_root);
    }
}

/// Formats a blocker hint using only existing Fluent keys already present in `git.ftl`.
#[must_use]
pub(crate) fn format_blocker_hint(blocker: &CommitBlocker) -> String {
    match blocker {
        CommitBlocker::UnresolvedConflicts { count } => tr_args(
            "git-details-vrow-conflicts",
            &[("count", ArgValue::Int(*count as i64))],
        ),
        CommitBlocker::NothingStaged => tr("git-commit-no-changes"),
        CommitBlocker::EmptyMessage => String::new(),
        CommitBlocker::DirtyStagedFiles { first_path } => tr_args(
            "git-commit-dirty-title",
            &[("path", ArgValue::Str(first_path))],
        ),
    }
}

/// Emits near-button validation hint and already-pushed Amend warning derived from `context`.
#[allow(dead_code, reason = "Retained helper after 1:1 composer simplified footer hints.")]
pub(super) fn emit_commit_hints_for_context(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let composer = &context.shell.commit_composer;
    let current_branch = context
        .view
        .branches
        .local()
        .iter()
        .find(|b| b.is_current());
    let amend_pushed = composer.amend
        && current_branch.is_some_and(|b| {
            is_head_already_pushed(
                b.upstream().is_some(),
                b.ahead().min(u64::from(u32::MAX)) as u32,
            )
        });
    let has_head = composer
        .undo_snapshot
        .as_ref()
        .map_or_else(|| current_branch.is_some(), |snap| !snap.is_unborn);
    let blocker = evaluate_commit_blocker(CommitBlockerInput {
        entries: &context.view.commit_entries,
        message: composer.text(),
        amend: composer.amend,
        has_head,
        first_dirty_staged_path: None,
    });
    let dirty_summary = dirty_changes_summary(
        &context.shell.w6.git_multi,
        context.view.commit_entries.len(),
    );
    if matches!(blocker, Some(CommitBlocker::NothingStaged)) {
        if let Some(summary) = dirty_summary {
            if amend_pushed {
                let warn_text = tr("git-undo-hidden");
                writer.text_styled(node.child(1), context.styles.text.warn, &warn_text);
            }
            writer.text_styled(node.child(2), context.styles.text.dim, &summary);
        } else {
            // The empty changes tree already displays "No changes"; avoid repeating it above Commit (0).
            emit_commit_hints(writer, context, node, None, amend_pushed);
        }
        return;
    }
    emit_commit_hints(writer, context, node, blocker.as_ref(), amend_pushed);
}

/// Summarizes uncommitted/untracked files across multi-repo or single-repo Commit panels so the
/// footer never displays "No changes" when unstaged or untracked entries are present.
#[must_use]
#[cfg_attr(not(test), allow(dead_code, reason = "Retained for single/multi-repo summary unit tests."))]
pub(crate) fn dirty_changes_summary(
    multi: &crate::workbench_app::controller::git_multi_repo::GitMultiRepoUi,
    single_repo_entries: usize,
) -> Option<String> {
    if let Some(summary) = multi_repo_dirty_summary(multi) {
        return Some(summary);
    }
    if multi.is_multi_repo() || single_repo_entries == 0 {
        return None;
    }
    Some(tr_count("git-commit-dirty-count", single_repo_entries as i64))
}

/// Summarizes dirty/untracked files across multi-repo groups so the footer never says "No changes".
#[must_use]
#[cfg_attr(not(test), allow(dead_code, reason = "Retained for single/multi-repo summary unit tests."))]
pub(super) fn multi_repo_dirty_summary(
    multi: &crate::workbench_app::controller::git_multi_repo::GitMultiRepoUi,
) -> Option<String> {
    if !multi.is_multi_repo() {
        return None;
    }
    let mut total_changes = 0_usize;
    let mut dirty_repos = 0_usize;
    for group in &multi.commit_groups {
        if !group.entries.is_empty() {
            total_changes += group.entries.len();
            dirty_repos += 1;
        }
    }
    if total_changes == 0 {
        return None;
    }
    let changes = tr_count("git-commit-dirty-count", total_changes as i64);
    let repos = tr_count("git-commit-dirty-repos-count", dirty_repos as i64);
    Some(tr_args(
        "git-commit-dirty-multi",
        &[
            ("changes", ArgValue::Str(&changes)),
            ("repos", ArgValue::Str(&repos)),
        ],
    ))
}

/// Emits near-button validation hint and already-pushed Amend warning inside the Commit footer.
#[allow(dead_code, reason = "Retained helper after 1:1 composer simplified footer hints.")]
pub(super) fn emit_commit_hints(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    blocker: Option<&CommitBlocker>,
    amend_already_pushed: bool,
) {
    if amend_already_pushed {
        // Reuses verified FTL key `git-undo-hidden` until a dedicated amend-pushed key is added.
        let warn_text = tr("git-undo-hidden");
        writer.text_styled(node.child(1), context.styles.text.warn, &warn_text);
    }
    if let Some(reason) = blocker {
        // The input box already renders its placeholder; suppress duplicate footer text.
        if matches!(reason, CommitBlocker::EmptyMessage) {
            return;
        }
        let style = match reason {
            CommitBlocker::UnresolvedConflicts { .. } => context.styles.text.error,
            CommitBlocker::DirtyStagedFiles { .. } => context.styles.text.warn,
            CommitBlocker::NothingStaged | CommitBlocker::EmptyMessage => context.styles.text.dim,
        };
        let hint = format_blocker_hint(reason);
        if !hint.is_empty() {
            writer.text_styled(node.child(2), style, &hint);
        }
    }
}

impl super::CommitComposerState {
    /// Saves the current repository draft and restores the draft belonging to `next_root`.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Used when switching active workspace roots.")
    )]
    pub(crate) fn switch_repository_draft(&mut self, next_root: PathBuf, now_ms: u64) {
        if self.active_repo_root.as_deref() == Some(next_root.as_path()) {
            return;
        }
        if let Some(prev_root) = self.active_repo_root.take() {
            let draft = if self.amend {
                self.stashed_new_draft.clone().unwrap_or_default()
            } else {
                self.text().to_owned()
            };
            self.repo_drafts.keep(prev_root, &draft);
        }
        self.amend = false;
        self.stashed_new_draft = None;
        self.history_cursor = None;
        let restored = self.repo_drafts.take(&next_root).unwrap_or_default();
        self.replace_all(&restored, now_ms);
        self.active_repo_root = Some(next_root);
    }

    /// Returns the most recently committed message from history, if available.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Exposed for Last Message recall and tests.")
    )]
    pub(crate) fn last_message(&self) -> Option<&str> {
        self.message_history.back().map(String::as_str)
    }

    /// Recalls an older message from history while preserving the unsent draft.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Wired to Up-arrow history recall.")
    )]
    pub(crate) fn recall_history_prev(&mut self, now_ms: u64) -> bool {
        if self.message_history.is_empty() {
            return false;
        }
        let next_idx = match self.history_cursor {
            None => {
                self.stashed_new_draft = Some(self.text().to_owned());
                self.message_history.len() - 1
            }
            Some(0) => return false,
            Some(idx) => idx - 1,
        };
        self.history_cursor = Some(next_idx);
        let msg = self.message_history[next_idx].clone();
        self.replace_all(&msg, now_ms);
        true
    }

    /// Advances forward toward newer history entries, restoring the unsent draft past the end.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Wired to Down-arrow history recall.")
    )]
    pub(crate) fn recall_history_next(&mut self, now_ms: u64) -> bool {
        let Some(curr) = self.history_cursor else {
            return false;
        };
        if curr + 1 < self.message_history.len() {
            let next_idx = curr + 1;
            self.history_cursor = Some(next_idx);
            let msg = self.message_history[next_idx].clone();
            self.replace_all(&msg, now_ms);
        } else {
            self.history_cursor = None;
            let draft = self.stashed_new_draft.take().unwrap_or_default();
            self.replace_all(&draft, now_ms);
        }
        true
    }
}

/// Minimum height reserved for the Commit message box so the composer stays usable in tight docks.
pub(crate) const COMPOSER_BOX_MIN_HEIGHT_PX: f32 = 84.0;
/// Top (`4px`) and bottom (`8px`) outer vertical margins wrapping the bordered message box.
pub(crate) const COMPOSER_BOX_V_MARGINS_PX: f32 = 12.0;
/// Height reserved inside the composer when a critical blocker warning row is rendered.
pub(crate) const COMPOSER_WARNING_HEIGHT_PX: f32 = 22.0;
/// Minimum height reserved for the changes tree when the bottom dock is open.
const MIN_TREE_AREA_HEIGHT_PX: f32 = 148.0;

/// Computes responsive `(message_box_h, total_composer_h)` so the `[Commit] [Commit and Push...] ⚙`
/// action bar stays fully visible at `1280x820` and `1440x900` even with the bottom dock open.
///
/// The Commit body previously placed both the tree and composer on `GrowMinZero`, splitting the
/// dock 50/50 and clipping the action bar whenever the bottom dock shrank the upper row.
#[must_use]
pub(crate) fn compute_composer_layout_heights(
    viewport_h: f32,
    bottom_dock_h: f32,
    ui_font_px: u8,
    warning_visible: bool,
    extra_banners_h: f32,
) -> (f32, f32) {
    use crate::workbench_app::chrome::tokens::{
        PANEL_HEADER_H, SPLITTER_HIT_PX, STATUS_HEIGHT, TOP_BAR, VERTICAL_CHROME_GAPS_PX,
    };
    let header_h = PANEL_HEADER_H.max(f32::from(ui_font_px) + 18.0);
    let bottom_h = if bottom_dock_h.is_finite() && bottom_dock_h > 0.0 {
        bottom_dock_h
    } else {
        0.0
    };
    let splitter_h = if bottom_h > 0.0 { SPLITTER_HIT_PX } else { 0.0 };
    let vp_h = if viewport_h.is_finite() && viewport_h > 0.0 {
        viewport_h
    } else {
        820.0
    };
    let commit_body_h =
        (vp_h - TOP_BAR - STATUS_HEIGHT - VERTICAL_CHROME_GAPS_PX - splitter_h - bottom_h - header_h)
            .max(0.0);
    let toolbar_and_dividers_h = super::COMPOSER_TOOLBAR_HEIGHT_PX + 2.0;
    let fixed_composer_h = super::COMPOSER_TOOLBAR_HEIGHT_PX
        + COMPOSER_BOX_V_MARGINS_PX
        + super::COMPOSER_ACTION_BAR_HEIGHT_PX
        + if warning_visible {
            COMPOSER_WARNING_HEIGHT_PX
        } else {
            0.0
        };
    let avail_for_composer =
        (commit_body_h - toolbar_and_dividers_h - extra_banners_h.max(0.0) - MIN_TREE_AREA_HEIGHT_PX)
            .max(0.0);
    let box_h = (avail_for_composer - fixed_composer_h)
        .clamp(COMPOSER_BOX_MIN_HEIGHT_PX, super::COMPOSER_BOX_HEIGHT_PX);
    (box_h, fixed_composer_h + box_h)
}

/// Estimates vertical space occupied by active Commit banners above the composer.
#[must_use]
pub(crate) fn extra_banners_height(shell: &crate::workbench_app::shell_state::ShellState) -> f32 {
    f32::from(u8::from(shell.pending_push_retry.is_some())) * 76.0
        + f32::from(u8::from(shell.commit_warning.is_some())) * 32.0
        + f32::from(u8::from(shell.update_prompt.is_some())) * 76.0
        + f32::from(u8::from(shell.commit_prompt.is_some())) * 76.0
        + f32::from(u8::from(shell.commit_drawers.pending_discard_path.is_some())) * 56.0
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn composer_keeps_action_bar_visible_with_bottom_dock_open() {
        let (box_closed, total_closed) =
            compute_composer_layout_heights(820.0, 0.0, 13, false, 0.0);
        assert_eq!(box_closed, 196.0);
        assert_eq!(total_closed, 272.0);

        let (box_open, total_open) =
            compute_composer_layout_heights(820.0, 240.0, 13, false, 0.0);
        assert_eq!(box_open, 196.0);
        assert_eq!(total_open, 272.0);
        assert!(820.0 - 40.0 - 24.0 - 4.0 - 240.0 - 31.0 - 30.0 - total_open >= MIN_TREE_AREA_HEIGHT_PX);

        // Tall 332px Git Log dock shrinks the box smoothly while keeping tree + action bar unclipped.
        let (box_tall, total_tall) =
            compute_composer_layout_heights(820.0, 332.0, 13, false, 0.0);
        assert!((84.0..=196.0).contains(&box_tall));
        assert!(box_tall < 196.0);
        assert_eq!(total_tall, 76.0 + box_tall);
        assert!(820.0 - 40.0 - 24.0 - 4.0 - 332.0 - 31.0 - 30.0 - total_tall >= MIN_TREE_AREA_HEIGHT_PX - 0.1);

        // 1440x900 with 332px bottom dock preserves full 196px box.
        let (box_1440, _) = compute_composer_layout_heights(900.0, 332.0, 13, false, 0.0);
        assert_eq!(box_1440, 196.0);
    }
}
