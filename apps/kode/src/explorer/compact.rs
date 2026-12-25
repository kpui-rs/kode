// @author kongweiguang

//! Pure Explorer tree row helpers for upward Git dirty propagation and single-child compaction.

use kode_core::workspace::GitFileStatus;

use super::ExplorerRow;

/// Returns whether a Git file status represents an active uncommitted change.
///
/// Ignored and clean entries do not propagate dirty indicators to ancestor directories.
#[must_use]
pub const fn is_dirty_status(status: GitFileStatus) -> bool {
    matches!(
        status,
        GitFileStatus::Modified
            | GitFileStatus::Added
            | GitFileStatus::Deleted
            | GitFileStatus::Untracked
            | GitFileStatus::Conflict
    )
}

/// Severity ranking used when merging Git statuses across compacted directory segments.
const fn status_severity(status: GitFileStatus) -> u8 {
    match status {
        GitFileStatus::Clean => 0,
        GitFileStatus::Ignored => 1,
        GitFileStatus::Untracked => 2,
        GitFileStatus::Added => 3,
        GitFileStatus::Modified => 4,
        GitFileStatus::Deleted => 5,
        GitFileStatus::Conflict => 6,
    }
}

/// Returns the higher-severity Git status between two directory segments.
const fn max_status(left: GitFileStatus, right: GitFileStatus) -> GitFileStatus {
    if status_severity(right) > status_severity(left) {
        right
    } else {
        left
    }
}

/// Propagates dirty Git state upward so parent directories display a dirty indicator dot.
///
/// Operates in one reverse preorder pass with O(depth) stack memory and preserves each row's
/// direct `status` and `badge`.
pub fn propagate_dirty_status(rows: &mut [ExplorerRow]) {
    let mut dirty_at_depth: Vec<bool> = Vec::new();
    for row in rows.iter_mut().rev() {
        let depth = usize::from(row.depth);
        let child_dirty = dirty_at_depth.get(depth + 1).copied().unwrap_or(false);
        dirty_at_depth.truncate(depth + 1);
        if row.has_children {
            row.dirty_descendant = row.dirty_descendant || child_dirty;
        }
        let subtree_dirty = is_dirty_status(row.status) || row.dirty_descendant;
        if dirty_at_depth.len() <= depth {
            dirty_at_depth.resize(depth + 1, false);
        }
        if subtree_dirty {
            dirty_at_depth[depth] = true;
        }
    }
}

/// Collapses chains of expanded non-root directories containing exactly one child directory
/// and zero files, preserving the deepest directory's `path` and `key` for all actions.
///
/// Git dirty propagation should run before compaction so dirty descendants inside collapsed
/// chains mark the compacted row accurately.
#[must_use]
pub fn compact_tree_rows(rows: &[ExplorerRow]) -> Vec<ExplorerRow> {
    let mut source = rows.to_vec();
    propagate_dirty_status(&mut source);

    let mut result = Vec::with_capacity(source.len());
    // Stack of `(original_depth, depth_shift)` tracking collapsed ancestor depth adjustments.
    let mut shift_stack: Vec<(u16, u16)> = Vec::new();
    let mut index = 0;

    while index < source.len() {
        let mut row = source[index].clone();
        let original_depth = row.depth;
        while shift_stack
            .last()
            .is_some_and(|&(anc_depth, _)| anc_depth >= original_depth)
        {
            shift_stack.pop();
        }
        let inherited_shift = shift_stack.last().map_or(0, |&(_, shift)| shift);
        row.depth = original_depth.saturating_sub(inherited_shift);

        let mut absorbed_levels: u16 = 0;
        let mut chain_end_depth = original_depth;
        let mut cursor = index + 1;

        while can_compact_parent(&row) {
            let Some(sole_child_idx) = find_sole_direct_child_dir(&source, cursor, chain_end_depth)
            else {
                break;
            };
            let child = &source[sole_child_idx];
            row.label.push('/');
            row.label.push_str(&child.label);
            row.path.clone_from(&child.path);
            row.key = child.key;
            row.expanded = child.expanded;
            row.has_children = child.has_children;
            row.selected = row.selected || child.selected;
            row.status = max_status(row.status, child.status);
            row.badge = row.status.badge_text();
            row.dirty_descendant = row.dirty_descendant || child.dirty_descendant;

            chain_end_depth = child.depth;
            absorbed_levels = absorbed_levels.saturating_add(1);
            cursor = sole_child_idx + 1;
        }

        if absorbed_levels > 0 {
            shift_stack.push((
                chain_end_depth,
                inherited_shift.saturating_add(absorbed_levels),
            ));
        }
        result.push(row);
        index = cursor;
    }

    result
}

/// Returns whether a directory row is eligible to absorb a single child directory.
fn can_compact_parent(row: &ExplorerRow) -> bool {
    row.depth > 0 && !row.path.is_empty() && row.has_children && row.expanded
}

/// Returns the index of the sole direct child if it exists, is a directory, and no sibling
/// files or directories share the same parent level.
fn find_sole_direct_child_dir(
    rows: &[ExplorerRow],
    start: usize,
    parent_depth: u16,
) -> Option<usize> {
    let child_depth = parent_depth.saturating_add(1);
    let mut sole_child: Option<usize> = None;
    let mut idx = start;
    while idx < rows.len() {
        let depth = rows[idx].depth;
        if depth <= parent_depth {
            break;
        }
        if depth == child_depth {
            if sole_child.is_some() || !rows[idx].has_children {
                return None;
            }
            sole_child = Some(idx);
        }
        idx += 1;
    }
    sole_child
}

#[cfg(test)]
mod tests {
    use super::*;
    use kpui::types::RowKey;

    #[derive(Clone, Copy)]
    enum RowKind {
        File,
        DirClosed,
        DirOpen,
    }

    fn make_row(
        id: u64,
        path: &str,
        label: &str,
        depth: u16,
        kind: RowKind,
        status: GitFileStatus,
    ) -> ExplorerRow {
        let (has_children, expanded) = match kind {
            RowKind::File => (false, false),
            RowKind::DirClosed => (true, false),
            RowKind::DirOpen => (true, true),
        };
        ExplorerRow {
            key: RowKey::new(id).unwrap_or_else(|| panic!("non-zero key")),
            path: path.to_string(),
            label: label.to_string(),
            depth,
            expanded,
            has_children,
            status,
            badge: status.badge_text(),
            selected: false,
            dirty_descendant: false,
        }
    }

    #[test]
    fn compacts_single_child_dir_chain_and_preserves_deepest_target() {
        let rows = vec![
            make_row(1, "", "repo", 0, RowKind::DirOpen, GitFileStatus::Clean),
            make_row(2, "src", "src", 1, RowKind::DirOpen, GitFileStatus::Clean),
            make_row(
                3,
                "src/main",
                "main",
                2,
                RowKind::DirOpen,
                GitFileStatus::Clean,
            ),
            make_row(
                4,
                "src/main/java",
                "java",
                3,
                RowKind::DirOpen,
                GitFileStatus::Clean,
            ),
            make_row(
                5,
                "src/main/java/App.java",
                "App.java",
                4,
                RowKind::File,
                GitFileStatus::Modified,
            ),
            make_row(
                6,
                "Cargo.toml",
                "Cargo.toml",
                1,
                RowKind::File,
                GitFileStatus::Clean,
            ),
        ];

        let compacted = compact_tree_rows(&rows);
        assert_eq!(compacted.len(), 4);
        assert_eq!(compacted[0].path, "");
        assert_eq!(compacted[0].depth, 0);
        assert!(compacted[0].dirty_descendant);

        assert_eq!(compacted[1].label, "src/main/java");
        assert_eq!(compacted[1].path, "src/main/java");
        assert_eq!(compacted[1].key, rows[3].key);
        assert_eq!(compacted[1].depth, 1);
        assert!(compacted[1].dirty_descendant);

        assert_eq!(compacted[2].label, "App.java");
        assert_eq!(compacted[2].depth, 2);

        assert_eq!(compacted[3].label, "Cargo.toml");
        assert_eq!(compacted[3].depth, 1);
    }

    #[test]
    fn stops_compaction_when_directory_has_file_or_multiple_dirs() {
        let rows = vec![
            make_row(1, "", "repo", 0, RowKind::DirOpen, GitFileStatus::Clean),
            make_row(2, "a", "a", 1, RowKind::DirOpen, GitFileStatus::Clean),
            make_row(3, "a/b", "b", 2, RowKind::DirOpen, GitFileStatus::Clean),
            make_row(4, "a/b/c", "c", 3, RowKind::DirClosed, GitFileStatus::Clean),
            make_row(
                5,
                "a/b/file.rs",
                "file.rs",
                3,
                RowKind::File,
                GitFileStatus::Clean,
            ),
            make_row(6, "x", "x", 1, RowKind::DirOpen, GitFileStatus::Clean),
            make_row(7, "x/y1", "y1", 2, RowKind::DirClosed, GitFileStatus::Clean),
            make_row(8, "x/y2", "y2", 2, RowKind::DirClosed, GitFileStatus::Clean),
        ];

        let compacted = compact_tree_rows(&rows);
        let paths: Vec<(&str, &str, u16)> = compacted
            .iter()
            .map(|r| (r.path.as_str(), r.label.as_str(), r.depth))
            .collect();
        assert_eq!(
            paths,
            vec![
                ("", "repo", 0),
                ("a/b", "a/b", 1),
                ("a/b/c", "c", 2),
                ("a/b/file.rs", "file.rs", 2),
                ("x", "x", 1),
                ("x/y1", "y1", 2),
                ("x/y2", "y2", 2),
            ]
        );
    }

    #[test]
    fn propagates_dirty_dot_upward_and_ignores_clean_or_ignored_siblings() {
        let mut rows = vec![
            make_row(1, "", "repo", 0, RowKind::DirOpen, GitFileStatus::Clean),
            make_row(
                2,
                "clean",
                "clean",
                1,
                RowKind::DirOpen,
                GitFileStatus::Clean,
            ),
            make_row(
                3,
                "clean/ign.log",
                "ign.log",
                2,
                RowKind::File,
                GitFileStatus::Ignored,
            ),
            make_row(
                4,
                "dirty",
                "dirty",
                1,
                RowKind::DirOpen,
                GitFileStatus::Clean,
            ),
            make_row(
                5,
                "dirty/nested",
                "nested",
                2,
                RowKind::DirOpen,
                GitFileStatus::Clean,
            ),
            make_row(
                6,
                "dirty/nested/new.rs",
                "new.rs",
                3,
                RowKind::File,
                GitFileStatus::Untracked,
            ),
        ];

        propagate_dirty_status(&mut rows);
        assert!(rows[0].dirty_descendant);
        assert!(!rows[1].dirty_descendant);
        assert!(!rows[2].dirty_descendant);
        assert!(rows[3].dirty_descendant);
        assert!(rows[4].dirty_descendant);
        assert!(!rows[5].dirty_descendant);
    }

    #[test]
    fn selection_on_outer_collapsed_dir_survives_compaction() {
        let mut rows = vec![
            make_row(1, "", "repo", 0, RowKind::DirOpen, GitFileStatus::Clean),
            make_row(2, "pkg", "pkg", 1, RowKind::DirOpen, GitFileStatus::Clean),
            make_row(
                3,
                "pkg/core",
                "core",
                2,
                RowKind::DirClosed,
                GitFileStatus::Clean,
            ),
        ];
        rows[1].selected = true;
        let compacted = compact_tree_rows(&rows);
        assert_eq!(compacted.len(), 2);
        assert_eq!(compacted[1].label, "pkg/core");
        assert_eq!(compacted[1].path, "pkg/core");
        assert!(compacted[1].selected);
    }
}
