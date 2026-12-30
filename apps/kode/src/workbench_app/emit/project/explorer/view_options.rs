// @author kongweiguang
#![deny(unsafe_code)]

//! Explorer view options: Name/Type sorting and dotfile visibility applied to tree projections.

use std::cmp::Ordering;

use crate::explorer::ExplorerRow;

/// Sibling sort order for the Explorer project tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ExplorerSortMode {
    /// Lexicographic folders-then-files ordering from the workspace projection.
    #[default]
    Name,
    /// Folders first, then files grouped by lowercase extension and name.
    Type,
}

impl ExplorerSortMode {
    /// Returns the alternate sort mode for the `⋯` menu toggle.
    #[must_use]
    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::Name => Self::Type,
            Self::Type => Self::Name,
        }
    }
}

/// Authoritative Explorer view options shared by projection cache, navigation, and menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ExplorerViewOptions {
    pub(crate) sort_mode: ExplorerSortMode,
    pub(crate) show_dotfiles: bool,
}

impl Default for ExplorerViewOptions {
    fn default() -> Self {
        Self {
            sort_mode: ExplorerSortMode::Name,
            show_dotfiles: true,
        }
    }
}

/// Applies dotfile filtering and sibling sort ordering while keeping parent-child hierarchy intact.
#[must_use]
pub(crate) fn apply_explorer_view_options(
    rows: &[ExplorerRow],
    sort_mode: ExplorerSortMode,
    show_dotfiles: bool,
) -> Vec<ExplorerRow> {
    if show_dotfiles && sort_mode == ExplorerSortMode::Name {
        return rows.to_vec();
    }
    let filtered = if show_dotfiles {
        rows.to_vec()
    } else {
        filter_dotfiles(rows)
    };
    if sort_mode == ExplorerSortMode::Name {
        return filtered;
    }
    sort_subtrees_by_type(&filtered)
}

/// Removes non-root dotfile entries (including compacted `.github/workflows`) and their descendants.
fn filter_dotfiles(rows: &[ExplorerRow]) -> Vec<ExplorerRow> {
    let mut out = Vec::with_capacity(rows.len());
    let mut hidden_depth: Option<u16> = None;
    for row in rows {
        if let Some(depth) = hidden_depth {
            if row.depth > depth {
                continue;
            }
            hidden_depth = None;
        }
        if row.depth > 0 && row.label.starts_with('.') {
            if row.has_children {
                hidden_depth = Some(row.depth);
            }
            continue;
        }
        out.push(row.clone());
    }
    out
}

/// Tree node capturing one row and its contiguous descendant slice during sibling re-sorting.
struct Subtree<'a> {
    row: &'a ExplorerRow,
    children: Vec<Self>,
}

/// Recursively orders sibling subtrees with folders first, then files by lowercase extension/name.
///
/// When depth-0 workspace roots are present, root order is preserved so the primary workspace root
/// stays pinned at row 0 even in multi-root sessions.
fn sort_subtrees_by_type(rows: &[ExplorerRow]) -> Vec<ExplorerRow> {
    let (mut roots, _) = parse_subtrees(rows, 0, None);
    if roots.iter().any(|node| node.row.depth == 0) {
        for node in &mut roots {
            if !node.children.is_empty() {
                sort_siblings(&mut node.children);
            }
        }
    } else {
        sort_siblings(&mut roots);
    }
    let mut out = Vec::with_capacity(rows.len());
    for node in &roots {
        flatten_subtree(node, &mut out);
    }
    out
}

fn parse_subtrees<'a>(
    rows: &'a [ExplorerRow],
    mut idx: usize,
    parent_depth: Option<u16>,
) -> (Vec<Subtree<'a>>, usize) {
    let mut list = Vec::new();
    while idx < rows.len() {
        let row = &rows[idx];
        if let Some(pd) = parent_depth
            && row.depth <= pd
        {
            break;
        }
        let my_depth = row.depth;
        let (children, next_idx) = parse_subtrees(rows, idx + 1, Some(my_depth));
        list.push(Subtree { row, children });
        idx = next_idx;
    }
    (list, idx)
}

fn sort_siblings(siblings: &mut [Subtree<'_>]) {
    siblings.sort_by(|left, right| compare_rows_by_type(left.row, right.row));
    for node in siblings {
        if !node.children.is_empty() {
            sort_siblings(&mut node.children);
        }
    }
}

fn compare_rows_by_type(left: &ExplorerRow, right: &ExplorerRow) -> Ordering {
    // Directories always precede files.
    match (left.has_children, right.has_children) {
        (true, false) => return Ordering::Less,
        (false, true) => return Ordering::Greater,
        (true, true) => {
            return left
                .label
                .to_ascii_lowercase()
                .cmp(&right.label.to_ascii_lowercase())
                .then_with(|| left.path.cmp(&right.path));
        }
        (false, false) => {}
    }
    let ext_l = file_extension_lower(&left.label);
    let ext_r = file_extension_lower(&right.label);
    ext_l
        .cmp(&ext_r)
        .then_with(|| {
            left.label
                .to_ascii_lowercase()
                .cmp(&right.label.to_ascii_lowercase())
        })
        .then_with(|| left.path.cmp(&right.path))
}

fn file_extension_lower(label: &str) -> String {
    match label.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < label.len() => label[dot + 1..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

fn flatten_subtree(node: &Subtree<'_>, out: &mut Vec<ExplorerRow>) {
    out.push(node.row.clone());
    for child in &node.children {
        flatten_subtree(child, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::workspace::GitFileStatus;
    use kpui::types::RowKey;

    fn mk(id: u64, path: &str, label: &str, depth: u16, is_dir: bool) -> ExplorerRow {
        ExplorerRow {
            key: RowKey::new(id).unwrap_or_else(|| panic!("nonzero")),
            path: path.to_owned(),
            label: label.to_owned(),
            depth,
            expanded: is_dir,
            has_children: is_dir,
            status: GitFileStatus::Clean,
            badge: None,
            selected: false,
            dirty_descendant: false,
        }
    }

    #[test]
    fn hides_dotfiles_and_dot_directory_descendants() {
        let rows = vec![
            mk(1, "", "root", 0, true),
            mk(2, ".gitignore", ".gitignore", 1, false),
            mk(3, ".github", ".github", 1, true),
            mk(4, ".github/ci.yml", "ci.yml", 2, false),
            mk(5, "src", "src", 1, true),
            mk(6, "src/main.rs", "main.rs", 2, false),
        ];
        let visible = apply_explorer_view_options(&rows, ExplorerSortMode::Name, false);
        let paths: Vec<&str> = visible.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, vec!["", "src", "src/main.rs"]);
    }

    #[test]
    fn sorts_by_type_keeping_folders_first_and_hierarchy_intact() {
        let rows = vec![
            mk(1, "", "root", 0, true),
            mk(2, "z.toml", "z.toml", 1, false),
            mk(3, "a.rs", "a.rs", 1, false),
            mk(4, "b.md", "b.md", 1, false),
            mk(5, "src", "src", 1, true),
            mk(6, "src/z.rs", "z.rs", 2, false),
            mk(7, "src/a.md", "a.md", 2, false),
            mk(8, "c.rs", "c.rs", 1, false),
        ];
        let sorted = apply_explorer_view_options(&rows, ExplorerSortMode::Type, true);
        let paths: Vec<&str> = sorted.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(
            paths,
            vec!["", "src", "src/a.md", "src/z.rs", "b.md", "a.rs", "c.rs", "z.toml"]
        );
    }

    #[test]
    fn sorts_children_without_reordering_distinct_depth_zero_roots() {
        let rows = vec![
            mk(1, "", "primary", 0, true),
            mk(2, "z.toml", "z.toml", 1, false),
            mk(3, "a.md", "a.md", 1, false),
            mk(4, "C:/other", "alpha-secondary", 0, true),
            mk(5, "C:/other/b.rs", "b.rs", 1, false),
            mk(6, "C:/other/a.md", "a.md", 1, false),
        ];
        let sorted = apply_explorer_view_options(&rows, ExplorerSortMode::Type, true);
        let paths: Vec<&str> = sorted.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(
            paths,
            vec!["", "a.md", "z.toml", "C:/other", "C:/other/a.md", "C:/other/b.rs"]
        );
    }
}
