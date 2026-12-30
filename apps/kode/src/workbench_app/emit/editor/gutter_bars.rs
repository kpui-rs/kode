// @author kongweiguang
#![deny(unsafe_code)]

//! Freshness-gated Git gutter hunk bar descriptors (`3px` visual / `7px` hit) and `InlineDiffPopover`.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use kpui::prelude::{NodeKey, SlotWriter, StyleId};

use super::highlight_styles::EditorHighlightStyles;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::input::splitters::layout_override_fixed_w;

/// Approved Kode v5 Git gutter bar visual and hit-target metrics (logical px).
#[allow(
    dead_code,
    unused_imports,
    reason = "Shared geometry constants consumed by editor gutter emission"
)]
pub(crate) mod metrics {
    pub(crate) use crate::workbench_app::chrome::tokens::{
        GUTTER_BAR_HIT_WIDTH_PX as HIT_WIDTH_PX, GUTTER_BAR_HOVER_WIDTH_PX as HOVER_WIDTH_PX,
        GUTTER_BAR_VISUAL_WIDTH_PX as VISUAL_WIDTH_PX,
        GUTTER_DELETE_WEDGE_HEIGHT_PX as DELETE_WEDGE_HEIGHT_PX,
        GUTTER_POPOVER_MARGIN_PX as POPOVER_MARGIN_PX,
        GUTTER_POPOVER_MAX_WIDTH_PX as MAX_POPOVER_WIDTH_PX,
    };
}

/// Per-line Git working-tree diff classification rendered in the editor gutter.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Constructed once async Git diff worker pushes snapshots"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum GitLineStatus {
    Added,
    Modified,
    Deleted,
}

/// Cached Git hunk payload backing `InlineDiffPopover` preview, Stage, and Revert actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitHunkInfo {
    pub(crate) start_line: u64,
    pub(crate) end_line: u64,
    pub(crate) status: GitLineStatus,
    pub(crate) removed_lines: Vec<String>,
    pub(crate) added_lines: Vec<String>,
}

/// Interactive state for the inline Git hunk diff popover anchored to a clicked gutter bar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct InlineDiffPopoverState {
    pub(crate) open: bool,
    pub(crate) active_hunk_index: usize,
    pub(crate) anchor_line: u64,
}

impl InlineDiffPopoverState {
    /// Opens the popover on the given hunk index and 1-based anchor line.
    #[allow(dead_code, reason = "Driven by gutter bar click action")]
    pub(crate) fn open_hunk(&mut self, index: usize, anchor_line: u64) {
        self.open = true;
        self.active_hunk_index = index;
        self.anchor_line = anchor_line;
    }

    /// Closes the inline diff popover.
    #[allow(dead_code, reason = "Driven by Escape key or close action")]
    pub(crate) fn close(&mut self) {
        self.open = false;
    }

    /// Advances to the next hunk, wrapping around `hunk_count`.
    #[allow(dead_code, reason = "Driven by Next Hunk popover button")]
    pub(crate) fn next_hunk(&mut self, hunk_count: usize) {
        if hunk_count > 0 {
            self.active_hunk_index = (self.active_hunk_index + 1) % hunk_count;
        }
    }

    /// Moves to the previous hunk, wrapping around `hunk_count`.
    #[allow(dead_code, reason = "Driven by Prev Hunk popover button")]
    pub(crate) fn prev_hunk(&mut self, hunk_count: usize) {
        if hunk_count > 0 {
            self.active_hunk_index = (self.active_hunk_index + hunk_count - 1) % hunk_count;
        }
    }

    /// Computes popover width clamped to `min(560px, editor_width - 48px)`.
    #[allow(dead_code, reason = "Used by popover layout emission")]
    #[must_use]
    pub(crate) fn popover_width_px(editor_width_px: f32) -> f32 {
        (editor_width_px - metrics::POPOVER_MARGIN_PX).clamp(0.0, metrics::MAX_POPOVER_WIDTH_PX)
    }
}

/// Revision- and repository-generation-stamped gutter diff snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitGutterSnapshot {
    doc_rev: u64,
    repo_gen: u64,
    line_statuses: BTreeMap<u64, GitLineStatus>,
    hunks: Vec<GitHunkInfo>,
}

impl GitGutterSnapshot {
    /// Creates a stamped Git gutter snapshot for 1-based physical line numbers.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Constructed by async Git diff worker integration")
    )]
    pub(crate) const fn new(
        doc_rev: u64,
        repo_gen: u64,
        line_statuses: BTreeMap<u64, GitLineStatus>,
    ) -> Self {
        Self {
            doc_rev,
            repo_gen,
            line_statuses,
            hunks: Vec::new(),
        }
    }

    /// Attaches parsed hunk payloads supporting `InlineDiffPopover` Stage/Revert actions.
    #[allow(dead_code, reason = "Constructed by async Git diff worker integration")]
    #[must_use]
    pub(crate) fn with_hunks(mut self, hunks: Vec<GitHunkInfo>) -> Self {
        self.hunks = hunks;
        self
    }

    /// Returns the document revision for which these line statuses were computed.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Inspected during snapshot freshness checks")
    )]
    pub(crate) const fn doc_rev(&self) -> u64 {
        self.doc_rev
    }

    /// Returns the repository generation for which these line statuses were computed.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Inspected during snapshot freshness checks")
    )]
    pub(crate) const fn repo_gen(&self) -> u64 {
        self.repo_gen
    }

    /// Returns the attached hunk list.
    #[allow(dead_code, reason = "Inspected by InlineDiffPopover navigation")]
    pub(crate) fn hunks(&self) -> &[GitHunkInfo] {
        &self.hunks
    }

    /// Returns the status for a 1-based `line_number` only if `(doc_rev, repo_gen)` matches.
    pub(crate) fn status_for_line(
        &self,
        active_doc_rev: u64,
        active_repo_gen: u64,
        line_number: u64,
    ) -> Option<GitLineStatus> {
        if self.doc_rev != active_doc_rev || self.repo_gen != active_repo_gen {
            return None;
        }
        self.line_statuses.get(&line_number).copied()
    }

    /// Iterates every recorded line status in ascending line order.
    pub(crate) fn lines_with_status(&self) -> impl Iterator<Item = (u64, GitLineStatus)> + '_ {
        self.line_statuses
            .iter()
            .map(|(&line, &status)| (line, status))
    }

    /// Returns the matching hunk containing `line_number` when `(doc_rev, repo_gen)` matches.
    #[cfg(test)]
    pub(crate) fn hunk_for_line(
        &self,
        active_doc_rev: u64,
        active_repo_gen: u64,
        line_number: u64,
    ) -> Option<(usize, &GitHunkInfo)> {
        if self.doc_rev != active_doc_rev || self.repo_gen != active_repo_gen {
            return None;
        }
        self.hunks
            .iter()
            .enumerate()
            .find(|(_, h)| line_number >= h.start_line && line_number <= h.end_line)
    }
}

/// Emits one slim gutter bar without a click handler (read-only split previews).
#[allow(dead_code, reason = "Retained for read-only split gutter previews")]
pub(crate) fn emit_gutter_bar(
    writer: &mut SlotWriter,
    node: NodeKey,
    status: GitLineStatus,
    styles: &EditorHighlightStyles,
) {
    writer.begin_container(node, style_for_status(status, styles));
    if let Some(over) = layout_override_fixed_w(3.0) {
        writer.set_layout_override(over);
    }
    writer.end();
}

/// One validated gutter bar indicator ready for emission on a visible editor line.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Returned by visible_gutter_bars once wired in emit/editor.rs"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GutterBarDescriptor {
    pub(crate) line_number: u64,
    pub(crate) status: GitLineStatus,
    pub(crate) style: StyleId,
}

/// Maps per-line Git statuses to visible gutter bar descriptors, rejecting stale snapshots.
///
/// If `snapshot` is absent or either `doc_rev` or `repo_gen` differs from the active buffer
/// and repository generation, returns an empty `Vec` so stale diffs never paint on edited text.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Called by emit/editor.rs gutter pass once Git snapshots are wired"
    )
)]
pub(crate) fn visible_gutter_bars(
    snapshot: Option<&GitGutterSnapshot>,
    active_doc_rev: u64,
    active_repo_gen: u64,
    visible_lines: RangeInclusive<u64>,
    styles: &EditorHighlightStyles,
) -> Vec<GutterBarDescriptor> {
    let Some(snapshot) = snapshot else {
        return Vec::new();
    };
    if snapshot.doc_rev != active_doc_rev || snapshot.repo_gen != active_repo_gen {
        return Vec::new();
    }
    snapshot
        .line_statuses
        .range(visible_lines)
        .map(|(&line_number, &status)| GutterBarDescriptor {
            line_number,
            status,
            style: style_for_status(status, styles),
        })
        .collect()
}

/// Resolves the gutter bar style token for a Git line status.
pub(crate) const fn style_for_status(
    status: GitLineStatus,
    styles: &EditorHighlightStyles,
) -> StyleId {
    match status {
        GitLineStatus::Added => styles.git_added_bar,
        GitLineStatus::Modified => styles.git_modified_bar,
        GitLineStatus::Deleted => styles.git_deleted_bar,
    }
}

/// Emits one slim gutter indicator next to the line number, optionally opening its hunk popover.
///
/// Added/modified lines render as a crisp `3px` full-height line; deleted lines render as a
/// small triangle wedge. The surrounding `7px` slot is reserved by the caller so neither marker
/// displaces the line number when Git status appears on a line.
pub(crate) fn emit_gutter_bar_clickable(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    status: GitLineStatus,
    styles: &EditorHighlightStyles,
    on_click: Option<kpui::prelude::BoundAction>,
) {
    let color = style_for_status(status, styles);
    match status {
        GitLineStatus::Deleted => {
            // A compact wedge marker reads as a deletion without shifting surrounding rows.
            writer.begin_container(node, context.styles.shell.frame.fit_row);
            if let Some(action) = on_click {
                writer.on_click(action);
                let label = crate::workbench_app::i18n::tr("git-hunk-label");
                writer.a11y(kpui::prelude::SemanticRole::Button, &label);
            }
            writer.text_styled(node.child(1), color, "◢");
            writer.end();
        }
        GitLineStatus::Added | GitLineStatus::Modified => {
            writer.begin_container(node, color);
            if let Some(over) = layout_override_fixed_w(3.0) {
                writer.set_layout_override(over);
            }
            if let Some(action) = on_click {
                writer.on_click(action);
                let label = crate::workbench_app::i18n::tr("git-hunk-label");
                writer.a11y(kpui::prelude::SemanticRole::Button, &label);
            }
            writer.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_styles() -> EditorHighlightStyles {
        EditorHighlightStyles {
            word_occurrence_bg: StyleId(0),
            find_all_bg: StyleId(1),
            find_active_bg: StyleId(2),
            bracket_match_bg: StyleId(3),
            selection_bg: StyleId(4),
            selection_inactive_bg: StyleId(10),
            diagnostic_error: StyleId(5),
            diagnostic_warning: StyleId(6),
            hover_link: StyleId(20),
            git_added_bar: StyleId(7),
            git_modified_bar: StyleId(8),
            git_deleted_bar: StyleId(9),
            inlay_hint_row: StyleId(21),
            inlay_hint_pill: StyleId(22),
            inlay_hint_text: StyleId(23),
            inlay_hint_gap: StyleId(24),
            line_num_col: StyleId(25),
            fold_pill: StyleId(26),
            fold_pill_text: StyleId(27),
        }
    }

    #[test]
    fn visible_gutter_bars_rejects_stale_doc_rev_and_repo_gen() {
        let mut statuses = BTreeMap::new();
        statuses.insert(2, GitLineStatus::Added);
        statuses.insert(4, GitLineStatus::Modified);
        statuses.insert(8, GitLineStatus::Deleted);
        let snap = GitGutterSnapshot::new(10, 3, statuses);
        let styles = dummy_styles();

        let bars = visible_gutter_bars(Some(&snap), 10, 3, 1..=5, &styles);
        assert_eq!(
            bars,
            vec![
                GutterBarDescriptor {
                    line_number: 2,
                    status: GitLineStatus::Added,
                    style: StyleId(7),
                },
                GutterBarDescriptor {
                    line_number: 4,
                    status: GitLineStatus::Modified,
                    style: StyleId(8),
                },
            ]
        );

        assert!(visible_gutter_bars(Some(&snap), 11, 3, 1..=10, &styles).is_empty());
        assert_eq!(snap.status_for_line(11, 3, 2), None);
        assert!(visible_gutter_bars(Some(&snap), 10, 4, 1..=10, &styles).is_empty());
        assert_eq!(snap.status_for_line(10, 4, 4), None);
        assert!(visible_gutter_bars(None, 10, 3, 1..=10, &styles).is_empty());
        assert_eq!(snap.doc_rev(), 10);
        assert_eq!(snap.repo_gen(), 3);
    }

    #[test]
    fn hunk_lookup_and_popover_navigation_work_within_bounds() {
        let hunk = GitHunkInfo {
            start_line: 10,
            end_line: 14,
            status: GitLineStatus::Modified,
            removed_lines: vec!["let a = 1;".to_string()],
            added_lines: vec!["let a = 2;".to_string()],
        };
        let snap = GitGutterSnapshot::new(5, 2, BTreeMap::new()).with_hunks(vec![hunk.clone()]);
        assert_eq!(snap.hunk_for_line(5, 2, 12), Some((0, &hunk)));
        assert_eq!(snap.hunk_for_line(6, 2, 12), None);
        assert_eq!(snap.hunk_for_line(5, 3, 12), None);
        let mut pop = InlineDiffPopoverState::default();
        pop.open_hunk(0, 12);
        assert!(pop.open);
        pop.next_hunk(2);
        assert_eq!(pop.active_hunk_index, 1);
        pop.prev_hunk(2);
        assert_eq!(pop.active_hunk_index, 0);
        assert_eq!(InlineDiffPopoverState::popover_width_px(900.0), 560.0);
        assert_eq!(InlineDiffPopoverState::popover_width_px(400.0), 352.0);
    }
}
