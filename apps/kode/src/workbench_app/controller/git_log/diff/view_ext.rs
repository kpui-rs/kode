// @author kongweiguang
#![deny(unsafe_code)]

//! Horizontal scroll, word-wrap, fold expansion, hunk navigation, and Jump-to-Source helpers.

use kode_git::{DiffCompareMode, DiffRow, DiffViewLayout, DiffViewRow};

use super::super::GitLogController;
use super::max_diff_scroll_row;
use crate::workbench_app::emit::diff::unified::{visual_row_count, visual_row_offset};
use crate::workbench_app::i18n::tr;

/// Leading context rows preserved above a navigated hunk so surrounding code stays visible.
#[allow(dead_code, reason = "Retained alongside centered hunk scroll helper")]
pub(crate) const DIFF_HUNK_SCROLL_CONTEXT_ROWS: usize = 3;

/// Default horizontal step used by Shift+Wheel scrolling when callers pass line increments.
pub(crate) const DIFF_HORIZONTAL_SCROLL_COLS: isize = 6;

/// Per-viewer horizontal scroll and soft-wrap preferences stored directly on `GitLogController`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiffViewViewportState {
    pub(crate) scroll_col: usize,
    pub(crate) word_wrap: bool,
}

impl DiffViewViewportState {
    /// Shifts `scroll_col` horizontally while keeping wrap mode pinned at column 0.
    pub(crate) fn scroll_horizontal(&mut self, delta_cols: isize) -> usize {
        if self.word_wrap {
            self.scroll_col = 0;
            return 0;
        }
        self.scroll_col = self.scroll_col.saturating_add_signed(delta_cols);
        self.scroll_col
    }

    /// Toggles soft wrapping and resets `scroll_col` to 0 when wrapping becomes enabled.
    pub(crate) fn toggle_word_wrap(&mut self) -> bool {
        self.word_wrap = !self.word_wrap;
        if self.word_wrap {
            self.scroll_col = 0;
        }
        self.word_wrap
    }

    /// Explicitly updates soft wrapping and clears horizontal offset when enabled.
    #[allow(
        dead_code,
        reason = "Retained for settings synchronization of Diff soft wrap"
    )]
    pub(crate) fn set_word_wrap(&mut self, enabled: bool) {
        self.word_wrap = enabled;
        if enabled {
            self.scroll_col = 0;
        }
    }

    /// Resets horizontal scrolling back to column 0 (used on file open, close, or mode switch).
    pub(crate) fn reset_scroll_col(&mut self) {
        self.scroll_col = 0;
    }
}

/// Returns standalone file labels when comparing arbitrary CLI files, else localized Git labels.
pub(super) fn localized_diff_sides_for(
    mode: &DiffCompareMode,
    standalone: Option<&(String, String)>,
) -> (String, String, String, String) {
    if let Some((left, right)) = standalone {
        return (left.clone(), right.clone(), left.clone(), right.clone());
    }
    localized_diff_sides(mode)
}

/// Produces localized toolbar badges and revision header labels for the active comparison mode.
pub(super) fn localized_diff_sides(
    mode: &DiffCompareMode,
) -> (String, String, String, String) {
    match mode {
        DiffCompareMode::IndexVsWorktree => (
            tr("git-diff-side-index"),
            tr("git-diff-side-worktree"),
            tr("git-diff-side-index-full"),
            tr("git-diff-side-worktree-full"),
        ),
        DiffCompareMode::HeadVsIndex => (
            "HEAD".to_owned(),
            tr("git-diff-side-index"),
            "HEAD".to_owned(),
            tr("git-diff-side-index-full"),
        ),
        DiffCompareMode::HeadVsWorktree => (
            "HEAD".to_owned(),
            tr("git-diff-side-worktree"),
            "HEAD".to_owned(),
            tr("git-diff-side-worktree-full"),
        ),
        DiffCompareMode::CommitVsParent { commit, parent } => {
            let right: String = commit.as_str().chars().take(7).collect();
            let left = parent
                .as_ref()
                .map_or_else(|| tr("git-diff-side-empty"), |oid| oid.as_str().chars().take(7).collect());
            (tr("git-diff-side-parent"), tr("git-diff-side-current"), left, right)
        }
        DiffCompareMode::RefVsWorktree { git_ref } => {
            let short = crate::workbench_app::emit::overlays::compare_branch::short_branch_label(git_ref);
            (
                short.to_owned(),
                tr("git-diff-side-worktree"),
                short.to_owned(),
                tr("git-diff-side-worktree-full"),
            )
        }
        _ => {
            let (left, right) = mode.side_badges();
            (left.to_owned(), right.to_owned(), left.to_owned(), right.to_owned())
        }
    }
}

/// Computes the vertical scroll offset placing `target_row` into view with leading context.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Retained alongside centered hunk scroll helper for unit coverage")
)]
pub(crate) fn hunk_scroll_row_with_context(
    target_row: usize,
    total_rows: usize,
    visible_rows: usize,
    context_rows: usize,
) -> usize {
    let desired = target_row.saturating_sub(context_rows);
    desired.min(max_diff_scroll_row(total_rows, visible_rows))
}

/// Computes the vertical scroll offset that centers `target_row` in the visible Diff viewport.
pub(crate) fn hunk_scroll_row_centered(
    target_row: usize,
    total_rows: usize,
    visible_rows: usize,
) -> usize {
    let half = visible_rows.max(1) / 2;
    target_row
        .saturating_sub(half)
        .min(max_diff_scroll_row(total_rows, visible_rows))
}

/// Preserves viewport position cleanly when a fold block expands above or below the top row.
pub(crate) fn fold_expansion_scroll_row(
    current_scroll_row: usize,
    fold_bar_row: usize,
    expanded_line_count: usize,
    total_rows_after: usize,
    visible_rows: usize,
) -> usize {
    let shifted = if fold_bar_row < current_scroll_row {
        current_scroll_row.saturating_add(expanded_line_count)
    } else {
        current_scroll_row
    };
    shifted.min(max_diff_scroll_row(total_rows_after, visible_rows))
}

/// Resolves a 1-based `(line, column)` editor jump target for a single diff row.
pub(crate) fn jump_target_for_row(row: &DiffViewRow) -> Option<(u64, u64)> {
    match row {
        DiffViewRow::Content { row: content, .. } => match content {
            DiffRow::Equal(line) => Some((line.new_line_number().max(1), 1)),
            DiffRow::Added(line) => Some((line.line_number().max(1), 1)),
            DiffRow::Removed(line) => Some((line.line_number().max(1), 1)),
            DiffRow::Modified { new, .. } => Some((new.line_number().max(1), 1)),
            DiffRow::Gap => None,
        },
        DiffViewRow::UnchangedFold {
            preview_start_line, ..
        } => Some(((*preview_start_line).max(1), 1)),
    }
}

/// Resolves the best 1-based `(line, column)` jump target for the active hunk or visible window.
fn resolve_jump_target(
    rows: &[DiffViewRow],
    active_hunk_row: Option<usize>,
    scroll_row: usize,
    layout: DiffViewLayout,
) -> Option<(u64, u64)> {
    if let Some(idx) = active_hunk_row
        && let Some(target) = rows.get(idx).and_then(jump_target_for_row)
    {
        return Some(target);
    }
    let start = if layout == DiffViewLayout::Unified {
        rows.iter()
            .scan(0_usize, |cursor, row| {
                let here = *cursor;
                let span = match row {
                    DiffViewRow::Content {
                        row: DiffRow::Modified { .. },
                        ..
                    } => 2,
                    DiffViewRow::Content {
                        row: DiffRow::Gap, ..
                    } => 0,
                    _ => 1,
                };
                *cursor = cursor.saturating_add(span);
                Some((here, row))
            })
            .find_map(|(pos, row)| (pos >= scroll_row).then_some(row))
    } else {
        rows.get(scroll_row)
    };
    start
        .and_then(jump_target_for_row)
        .or_else(|| rows.iter().find_map(jump_target_for_row))
}

impl GitLogController {
    /// Returns the horizontal scroll offset and soft-wrap flag for this controller.
    pub(crate) const fn current_diff_viewport_state(&self) -> DiffViewViewportState {
        self.diff_viewport
    }

    /// Returns the current horizontal grapheme scroll offset for non-wrapped diff lines.
    #[cfg(test)]
    pub(crate) const fn diff_scroll_col(&self) -> usize {
        self.diff_viewport.scroll_col
    }

    /// Returns whether soft word wrapping is currently enabled in the Diff viewer.
    #[cfg(test)]
    pub(crate) const fn diff_word_wrap(&self) -> bool {
        self.diff_viewport.word_wrap
    }

    /// Horizontally scrolls non-wrapped diff panes in lockstep by `delta_cols` graphemes.
    ///
    /// Returns the updated `scroll_col`. When `word_wrap` is enabled, offset stays pinned at `0`.
    pub(crate) fn scroll_horizontal(&mut self, delta_cols: isize) -> usize {
        self.diff_viewport.scroll_horizontal(delta_cols)
    }

    /// Toggles soft word wrap for the Diff viewer and resets horizontal scrolling when enabled.
    pub(crate) fn toggle_word_wrap(&mut self) -> bool {
        let wrapped = self.diff_viewport.toggle_word_wrap();
        self.clamp_diff_scroll();
        wrapped
    }

    /// Explicitly sets soft word wrap for the Diff viewer.
    #[allow(
        dead_code,
        reason = "Retained for settings synchronization of Diff soft wrap"
    )]
    pub(crate) fn set_diff_word_wrap(&mut self, enabled: bool) {
        self.diff_viewport.set_word_wrap(enabled);
        self.clamp_diff_scroll();
    }

    /// Resets horizontal scrolling back to column 0 while preserving the user's wrap toggle.
    pub(super) fn reset_diff_horizontal_scroll(&mut self) {
        self.diff_viewport.reset_scroll_col();
    }

    /// Explicitly expands one collapsed unchanged fold block without losing viewport position.
    ///
    /// Returns `Some(true)` when newly expanded, `Some(false)` when already expanded, and
    /// `None` if `fold_id` does not exist in the active diff document.
    #[allow(
        dead_code,
        reason = "Exposed for clickable fold expansion verification and callers"
    )]
    pub(crate) fn expand_diff_fold(&mut self, fold_id: u64) -> Option<bool> {
        let (prev_id, prev_idx) = (self.diff_active_hunk_id, self.diff_active_hunk);
        let (fold_bar_row, line_count, expanded_now, total_after) = {
            let doc = self.diff_doc.as_mut()?;
            let meta = doc
                .folds()
                .into_iter()
                .find(|entry| entry.fold_id == fold_id)?;
            if meta.expanded {
                return Some(false);
            }
            let before_rows = doc.visible_rows();
            let bar_logical = before_rows
                .iter()
                .position(|row| matches!(row, DiffViewRow::UnchangedFold { fold_id: id, .. } if *id == fold_id))
                .unwrap_or(0);
            let bar_visual = visual_row_offset(&before_rows, bar_logical, self.diff_layout);
            let expanded = doc.toggle_fold(fold_id)?;
            let after_rows = doc.visible_rows();
            let total_after = visual_row_count(&after_rows, self.diff_layout);
            (bar_visual, meta.line_count as usize, expanded, total_after)
        };
        if expanded_now {
            self.diff_scroll_row = fold_expansion_scroll_row(
                self.diff_scroll_row,
                fold_bar_row,
                line_count,
                total_after,
                self.diff_visible_rows,
            );
        } else {
            self.clamp_diff_scroll();
        }
        self.reconcile_active_hunk(prev_id, prev_idx);
        Some(expanded_now)
    }

    /// Jumps directly to the exact visible hunk ordinal `hunk_idx` (clamped) with leading context.
    pub(crate) fn scroll_to_hunk(&mut self, hunk_idx: usize) {
        let Some(doc) = &self.diff_doc else {
            return;
        };
        let visible_ids = doc.visible_hunk_ids();
        if visible_ids.is_empty() {
            self.diff_active_hunk = 0;
            self.diff_active_hunk_id = None;
            self.diff_scroll_row = 0;
            return;
        }
        let target = hunk_idx.min(visible_ids.len() - 1);
        let target_id = visible_ids[target];
        self.diff_active_hunk = target;
        self.diff_active_hunk_id = Some(target_id);
        let rows = doc.visible_rows();
        let logical_row = doc.visible_hunk_row_position(target_id).unwrap_or(0);
        let target_row = visual_row_offset(&rows, logical_row, self.diff_layout);
        let total = crate::workbench_app::emit::diff::unified::visual_row_count_wrapped(
            &rows,
            self.diff_layout,
            self.diff_viewport.word_wrap,
        );
        self.diff_scroll_row = hunk_scroll_row_centered(
            target_row,
            total,
            self.diff_visible_rows,
        );
    }

    /// Navigates to the next visible hunk (`F7`) and scrolls it into view with context.
    pub(crate) fn next_hunk(&mut self) {
        self.step_hunk(1);
    }

    /// Navigates to the previous visible hunk (`Shift+F7`) and scrolls it into view with context.
    pub(crate) fn prev_hunk(&mut self) {
        self.step_hunk(-1);
    }

    /// Returns the source jump target `(relative_path, line_1based, col_1based)` for `F4`.
    pub(crate) fn jump_to_source_location(&self) -> Option<(String, u64, u64)> {
        let doc = self.diff_doc.as_ref()?;
        let rows = doc.visible_rows();
        let active_hunk_row = self
            .diff_active_hunk_id
            .and_then(|id| doc.visible_hunk_row_position(id));
        let (line, col) = resolve_jump_target(
            &rows,
            active_hunk_row,
            self.diff_scroll_row,
            self.diff_layout,
        )?;
        Some((doc.path().to_owned(), line, col))
    }

    /// Opens one file from the selected commit using that commit's owning repository root.
    pub(crate) fn open_commit_file_by_index(&mut self, index: usize) -> Result<(), String> {
        let Some(details) = self.selected_details.clone() else {
            return Err("no commit is selected".to_owned());
        };
        let Some(file) = details.files.get(index) else {
            return Err("selected commit file is unavailable".to_owned());
        };
        self.diff_file_list = details
            .files
            .iter()
            .map(|f| (f.path.clone(), f.old_path.clone()))
            .collect();
        self.diff_file_index = index;
        let mode = DiffCompareMode::CommitVsParent {
            commit: details.oid.clone(),
            parent: details.parents.get(details.selected_parent_index).cloned(),
        };
        let owner_root = self
            .selected_handle
            .and_then(|h| self.e4.commit_repos.get(&h).map(|meta| meta.root.clone()));
        if let Some(root) = owner_root
            && self
                .repo
                .as_ref()
                .is_none_or(|active| active.worktree_dir() != root)
        {
            let owner_repo = kode_git::GitCliRepo::open(&root).map_err(|e| e.to_string())?;
            return self.open_diff_path_in_repo(
                &owner_repo,
                &file.path,
                file.old_path.as_deref(),
                mode,
            );
        }
        self.open_diff_path_with_old_path(&file.path, file.old_path.as_deref(), mode)
    }

    /// Opens a read-only diff comparing a commit's first changed file against the local worktree.
    ///
    /// Resolves the commit's owning sub-repository from `e4.commit_repos` so multi-repo workspaces
    /// compare against the exact sub-repo rather than the active primary repository.
    pub(crate) fn open_commit_diff_with_local(
        &mut self,
        handle: kode_git::CommitHandle,
    ) -> Result<String, String> {
        let Some(oid) = self.paginator.handles().resolve(handle).cloned() else {
            return Err(tr("git-commit-not-in-list"));
        };
        let owner_root = self.commit_repo_root_for(handle);
        let owner_repo = kode_git::GitCliRepo::open(&owner_root).map_err(|e| e.to_string())?;
        let details = match self.selected_details.clone() {
            Some(existing) if self.selected_handle == Some(handle) && existing.oid == oid => {
                existing
            }
            _ => kode_git::load_commit_details(&owner_repo, &oid, 0).map_err(|e| e.to_string())?,
        };
        let Some(file) = details.files.first() else {
            return Err(tr("git-w22-diff-local-empty"));
        };
        let commit_spec = format!("{}:{}", oid.as_str(), file.path);
        let show_args = [
            std::ffi::OsString::from("-C"),
            owner_repo.worktree_dir().as_os_str().to_os_string(),
            std::ffi::OsString::from("show"),
            std::ffi::OsString::from(&commit_spec),
        ];
        let commit_text = kode_git::GitCommandIsolation::build_command(
            kode_git::GitOpKind::ReadOnly,
            &owner_repo,
            false,
            show_args,
        )
        .ok()
        .and_then(|mut cmd| {
            cmd.env("GIT_OPTIONAL_LOCKS", "0")
                .env("GIT_TERMINAL_PROMPT", "0");
            cmd.output().ok()
        })
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
        let local_path = owner_repo.worktree_dir().join(&file.path);
        let local_text = std::fs::read_to_string(&local_path).unwrap_or_default();
        self.diff_snapshot_seq = self.diff_snapshot_seq.saturating_add(1);
        let seq = self.diff_snapshot_seq;
        let mode = DiffCompareMode::CommitVsParent {
            commit: oid.clone(),
            parent: None,
        };
        let mut doc = kode_git::DiffDocument::compute(
            seq,
            file.path.clone(),
            mode,
            &commit_text,
            &local_text,
            kode_git::RepositoryRevision::new(seq),
            kode_buffer::DocumentRevision::new(1),
        )
        .map_err(|e| e.to_string())?;
        let policy = if self.ignore_whitespace {
            kode_git::DiffWhitespacePolicy::IgnoreWhitespace
        } else {
            kode_git::DiffWhitespacePolicy::Exact
        };
        doc.set_whitespace_policy(policy);
        self.diff_file_list = details
            .files
            .iter()
            .map(|f| (f.path.clone(), f.old_path.clone()))
            .collect();
        self.diff_file_index = 0;
        let short_oid: String = oid.as_str().chars().take(7).collect();
        let local_label = tr("git-diff-side-worktree-full");
        self.set_standalone_diff_doc_with_sides(doc, short_oid, local_label);
        Ok(file.path.clone())
    }
}
