// @author kongweiguang
#![deny(unsafe_code)]

//! Freshness-gated Git gutter hunk bar descriptors keyed by `(doc_rev, repo_gen)`.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use kpui::prelude::{NodeKey, SlotWriter, StyleId};

use super::highlight_styles::EditorHighlightStyles;

/// Per-line Git working-tree diff classification rendered in the editor gutter.
#[allow(
    dead_code,
    reason = "Variants constructed by Integration Owner once Git hunk diff snapshots are wired"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum GitLineStatus {
    Added,
    Modified,
    Deleted,
}

/// Revision- and repository-generation-stamped gutter diff snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitGutterSnapshot {
    doc_rev: u64,
    repo_gen: u64,
    line_statuses: BTreeMap<u64, GitLineStatus>,
}

impl GitGutterSnapshot {
    /// Creates a stamped Git gutter snapshot for 1-based physical line numbers.
    #[allow(
        dead_code,
        reason = "Constructed by controller/git integration once wired to editor emission"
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
        }
    }

    /// Returns the document revision for which these line statuses were computed.
    #[allow(
        dead_code,
        reason = "Inspected by Integration Owner during cache validation"
    )]
    pub(crate) const fn doc_rev(&self) -> u64 {
        self.doc_rev
    }

    /// Returns the repository generation for which these line statuses were computed.
    #[allow(
        dead_code,
        reason = "Inspected by Integration Owner during cache validation"
    )]
    pub(crate) const fn repo_gen(&self) -> u64 {
        self.repo_gen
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
}

/// One validated gutter bar indicator ready for emission on a visible editor line.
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
#[allow(
    dead_code,
    reason = "Exposed for Integration Owner and unit-tested directly against stale diffs"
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

/// Emits one slim gutter indicator bar next to the line number.
pub(crate) fn emit_gutter_bar(
    writer: &mut SlotWriter,
    node: NodeKey,
    status: GitLineStatus,
    styles: &EditorHighlightStyles,
) {
    writer.begin_container(node, style_for_status(status, styles));
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_styles() -> EditorHighlightStyles {
        EditorHighlightStyles {
            find_all_bg: StyleId(1),
            find_active_bg: StyleId(2),
            bracket_match_bg: StyleId(3),
            selection_bg: StyleId(4),
            diagnostic_error: StyleId(5),
            diagnostic_warning: StyleId(6),
            git_added_bar: StyleId(7),
            git_modified_bar: StyleId(8),
            git_deleted_bar: StyleId(9),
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

        // Matching `(doc_rev, repo_gen)` returns only visible range bars.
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

        // Stale `doc_rev` must return empty.
        assert!(visible_gutter_bars(Some(&snap), 11, 3, 1..=10, &styles).is_empty());
        assert_eq!(snap.status_for_line(11, 3, 2), None);

        // Stale `repo_gen` must return empty.
        assert!(visible_gutter_bars(Some(&snap), 10, 4, 1..=10, &styles).is_empty());
        assert_eq!(snap.status_for_line(10, 4, 4), None);

        // Absent snapshot returns empty.
        assert!(visible_gutter_bars(None, 10, 3, 1..=10, &styles).is_empty());
    }
}
