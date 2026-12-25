// @author kongweiguang
#![deny(unsafe_code)]

//! Horizontal scroll, word-wrap, fold expansion, hunk navigation, and Jump-to-Source helpers.

use std::cell::RefCell;
use std::collections::BTreeMap;

use kode_git::{DiffCompareMode, DiffRow, DiffViewLayout, DiffViewRow};

use super::super::GitLogController;
use super::max_diff_scroll_row;
use crate::workbench_app::emit::diff::unified::{visual_row_count, visual_row_offset};

/// Leading context rows preserved above a navigated hunk so surrounding code stays visible.
pub(crate) const DIFF_HUNK_SCROLL_CONTEXT_ROWS: usize = 3;

/// Default horizontal step used by Shift+Wheel scrolling when callers pass line increments.
#[allow(
    dead_code,
    reason = "Exposed for Integration Owner Shift+Wheel routing"
)]
pub(crate) const DIFF_HORIZONTAL_SCROLL_COLS: isize = 6;

/// Per-viewer horizontal scroll and soft-wrap preferences synchronized to the Diff emitter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiffViewViewportState {
    pub(crate) scroll_col: usize,
    pub(crate) word_wrap: bool,
}

impl DiffViewViewportState {
    /// Shifts `scroll_col` horizontally while keeping wrap mode pinned at column 0.
    #[allow(
        dead_code,
        reason = "Exposed for Integration Owner Shift+Wheel routing"
    )]
    pub(crate) fn scroll_horizontal(&mut self, delta_cols: isize) -> usize {
        if self.word_wrap {
            self.scroll_col = 0;
            return 0;
        }
        self.scroll_col = self.scroll_col.saturating_add_signed(delta_cols);
        self.scroll_col
    }

    /// Toggles soft wrapping and resets `scroll_col` to 0 when wrapping becomes enabled.
    #[allow(
        dead_code,
        reason = "Exposed for Integration Owner word-wrap toggle routing"
    )]
    pub(crate) fn toggle_word_wrap(&mut self) -> bool {
        self.word_wrap = !self.word_wrap;
        if self.word_wrap {
            self.scroll_col = 0;
        }
        self.word_wrap
    }

    /// Explicitly updates soft wrapping and clears horizontal offset when enabled.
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

thread_local! {
    /// Per-thread viewport state keyed by controller instance address so `GitLogController`
    /// remains free of extra fields until Integration Owner hoists them onto the shared struct.
    static VIEWPORT_STATES: RefCell<BTreeMap<usize, DiffViewViewportState>> =
        const { RefCell::new(BTreeMap::new()) };

    /// Most recently projected viewport state consumed by the Diff emitter on the UI thread.
    static ACTIVE_VIEWPORT_SNAPSHOT: RefCell<DiffViewViewportState> =
        const { RefCell::new(DiffViewViewportState { scroll_col: 0, word_wrap: false }) };
}

fn controller_key(controller: &GitLogController) -> usize {
    std::ptr::from_ref(controller) as usize
}

/// Publishes the active controller's viewport state for `emit::diff` on the current thread.
pub(super) fn sync_active_viewport_snapshot(controller: &GitLogController) {
    let state = controller.current_diff_viewport_state();
    ACTIVE_VIEWPORT_SNAPSHOT.with(|cell| {
        *cell.borrow_mut() = state;
    });
}

/// Produces localized toolbar badges and revision header labels for the active comparison mode.
pub(super) fn localized_diff_sides(
    mode: &DiffCompareMode,
) -> (&'static str, &'static str, String, String) {
    match mode {
        DiffCompareMode::IndexVsWorktree => (
            "暂存区",
            "工作区",
            "暂存区 (Index)".to_owned(),
            "工作区 (Worktree)".to_owned(),
        ),
        DiffCompareMode::HeadVsIndex => (
            "HEAD",
            "暂存区",
            "HEAD".to_owned(),
            "暂存区 (Index)".to_owned(),
        ),
        DiffCompareMode::HeadVsWorktree => (
            "HEAD",
            "工作区",
            "HEAD".to_owned(),
            "工作区 (Worktree)".to_owned(),
        ),
        DiffCompareMode::CommitVsParent { commit, parent } => {
            let right: String = commit.as_str().chars().take(7).collect();
            let left = parent.as_ref().map_or_else(
                || "空提交".to_owned(),
                |oid| oid.as_str().chars().take(7).collect(),
            );
            ("父提交", "当前提交", left, right)
        }
        _ => {
            let (left, right) = mode.side_badges();
            (left, right, left.to_owned(), right.to_owned())
        }
    }
}

/// Computes the vertical scroll offset placing `target_row` into view with leading context.
pub(crate) fn hunk_scroll_row_with_context(
    target_row: usize,
    total_rows: usize,
    visible_rows: usize,
    context_rows: usize,
) -> usize {
    let desired = target_row.saturating_sub(context_rows);
    desired.min(max_diff_scroll_row(total_rows, visible_rows))
}

/// Preserves viewport position cleanly when a fold block expands above or below the top row.
#[allow(
    dead_code,
    reason = "Used by expand_diff_fold and exposed for Integration Owner routing"
)]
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
#[allow(
    dead_code,
    reason = "Used by jump_to_source_location and exposed for Integration Owner F4 routing"
)]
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
#[allow(
    dead_code,
    reason = "Used by jump_to_source_location for Integration Owner F4 routing"
)]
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
    /// Reads the viewport state last synced by `diff_projection` for `emit::diff`.
    pub(crate) fn active_diff_viewport_state() -> DiffViewViewportState {
        ACTIVE_VIEWPORT_SNAPSHOT.with(|cell| *cell.borrow())
    }

    /// Returns the horizontal scroll offset and soft-wrap flag for this controller.
    pub(crate) fn current_diff_viewport_state(&self) -> DiffViewViewportState {
        let key = controller_key(self);
        VIEWPORT_STATES.with(|map| map.borrow().get(&key).copied().unwrap_or_default())
    }

    /// Returns the current horizontal grapheme scroll offset for non-wrapped diff lines.
    #[allow(
        dead_code,
        reason = "Exposed for Integration Owner Shift+Wheel routing"
    )]
    pub(crate) fn diff_scroll_col(&self) -> usize {
        self.current_diff_viewport_state().scroll_col
    }

    /// Returns whether soft word wrapping is currently enabled in the Diff viewer.
    #[allow(
        dead_code,
        reason = "Exposed for Integration Owner word-wrap toggle routing"
    )]
    pub(crate) fn diff_word_wrap(&self) -> bool {
        self.current_diff_viewport_state().word_wrap
    }

    /// Horizontally scrolls non-wrapped diff panes in lockstep by `delta_cols` graphemes.
    ///
    /// Returns the updated `scroll_col`. When `word_wrap` is enabled, offset stays pinned at `0`.
    #[allow(
        dead_code,
        reason = "Exposed for Integration Owner Shift+Wheel routing"
    )]
    pub(crate) fn scroll_horizontal(&mut self, delta_cols: isize) -> usize {
        let key = controller_key(self);
        let updated = VIEWPORT_STATES.with(|map| {
            let mut map = map.borrow_mut();
            let entry = map.entry(key).or_default();
            entry.scroll_horizontal(delta_cols);
            *entry
        });
        ACTIVE_VIEWPORT_SNAPSHOT.with(|cell| *cell.borrow_mut() = updated);
        updated.scroll_col
    }

    /// Toggles soft word wrap for the Diff viewer and resets horizontal scrolling when enabled.
    #[allow(
        dead_code,
        reason = "Exposed for Integration Owner word-wrap toggle routing"
    )]
    pub(crate) fn toggle_word_wrap(&mut self) -> bool {
        let key = controller_key(self);
        let updated = VIEWPORT_STATES.with(|map| {
            let mut map = map.borrow_mut();
            let entry = map.entry(key).or_default();
            entry.toggle_word_wrap();
            *entry
        });
        ACTIVE_VIEWPORT_SNAPSHOT.with(|cell| *cell.borrow_mut() = updated);
        self.clamp_diff_scroll();
        updated.word_wrap
    }

    /// Explicitly sets soft word wrap for the Diff viewer.
    #[allow(
        dead_code,
        reason = "Public helper ready for settings sync and Integration Owner wiring"
    )]
    pub(crate) fn set_diff_word_wrap(&mut self, enabled: bool) {
        let key = controller_key(self);
        let updated = VIEWPORT_STATES.with(|map| {
            let mut map = map.borrow_mut();
            let entry = map.entry(key).or_default();
            entry.set_word_wrap(enabled);
            *entry
        });
        ACTIVE_VIEWPORT_SNAPSHOT.with(|cell| *cell.borrow_mut() = updated);
        self.clamp_diff_scroll();
    }

    /// Resets horizontal scrolling back to column 0 while preserving the user's wrap toggle.
    pub(super) fn reset_diff_horizontal_scroll(&mut self) {
        let key = controller_key(self);
        let updated = VIEWPORT_STATES.with(|map| {
            let mut map = map.borrow_mut();
            let entry = map.entry(key).or_default();
            entry.reset_scroll_col();
            *entry
        });
        ACTIVE_VIEWPORT_SNAPSHOT.with(|cell| *cell.borrow_mut() = updated);
    }

    /// Explicitly expands one collapsed unchanged fold block without losing viewport position.
    ///
    /// Returns `Some(true)` when newly expanded, `Some(false)` when already expanded, and
    /// `None` if `fold_id` does not exist in the active diff document.
    #[allow(
        dead_code,
        reason = "Exposed for Integration Owner clickable fold routing"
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

    /// Navigates to the next visible hunk (`F7`) and scrolls it into view with context.
    #[allow(dead_code, reason = "Exposed for Integration Owner F7 key routing")]
    pub(crate) fn next_hunk(&mut self) {
        self.step_hunk(1);
    }

    /// Navigates to the previous visible hunk (`Shift+F7`) and scrolls it into view with context.
    #[allow(
        dead_code,
        reason = "Exposed for Integration Owner Shift+F7 key routing"
    )]
    pub(crate) fn prev_hunk(&mut self) {
        self.step_hunk(-1);
    }

    /// Returns the source jump target `(relative_path, line_1based, col_1based)` for `F4`.
    #[allow(dead_code, reason = "Exposed for Integration Owner F4 key routing")]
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

    /// Releases thread-local viewport state when a controller is dropped in long-lived sessions.
    pub(super) fn clear_viewport_entry(&self) {
        let key = controller_key(self);
        VIEWPORT_STATES.with(|map| {
            map.borrow_mut().remove(&key);
        });
    }
}
