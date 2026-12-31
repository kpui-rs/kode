// @author kongweiguang
#![deny(unsafe_code)]

//! Explorer view options: Name/Type sorting, folders-first grouping, and dotfile visibility.

use std::cmp::Ordering;

use crate::explorer::ExplorerRow;

/// Sibling sort order for the Explorer project tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ExplorerSortMode {
    /// Case-insensitive lexicographic name ordering.
    #[default]
    Name,
    /// Files grouped deterministically by lowercase extension, then case-insensitive name.
    Type,
}

impl ExplorerSortMode {
    /// Returns the alternate sort mode for the toggle shortcut.
    #[must_use]
    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::Name => Self::Type,
            Self::Type => Self::Name,
        }
    }

    /// Returns the canonical JSONC string value stored under `explorer.sortBy`.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Type => "type",
        }
    }

    /// Returns the quoted JSON string literal for `update_jsonc_setting`.
    #[must_use]
    pub(crate) const fn json_literal(self) -> &'static str {
        match self {
            Self::Name => "\"name\"",
            Self::Type => "\"type\"",
        }
    }

    /// Parses `explorer.sortBy` values case-insensitively, returning `None` on unknown strings.
    #[must_use]
    pub(crate) fn from_setting(raw: &str) -> Option<Self> {
        if raw.eq_ignore_ascii_case("name") {
            Some(Self::Name)
        } else if raw.eq_ignore_ascii_case("type") {
            Some(Self::Type)
        } else {
            None
        }
    }

    /// Decodes a compact route payload (`0 = Name`, `1 = Type`).
    #[must_use]
    pub(crate) const fn from_payload(payload: u64) -> Self {
        match payload {
            1 => Self::Type,
            _ => Self::Name,
        }
    }
}

/// Authoritative Explorer view options shared by projection cache, navigation, and menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ExplorerViewOptions {
    pub(crate) sort_mode: ExplorerSortMode,
    pub(crate) show_dotfiles: bool,
    pub(crate) folders_first: bool,
}

impl Default for ExplorerViewOptions {
    fn default() -> Self {
        Self {
            sort_mode: ExplorerSortMode::Name,
            show_dotfiles: true,
            folders_first: true,
        }
    }
}

/// Applies dotfile filtering and sibling sort ordering while keeping parent-child hierarchy intact.
#[must_use]
pub(crate) fn apply_explorer_view_options(
    rows: &[ExplorerRow],
    options: ExplorerViewOptions,
) -> Vec<ExplorerRow> {
    if options.show_dotfiles
        && options.sort_mode == ExplorerSortMode::Name
        && options.folders_first
    {
        return rows.to_vec();
    }
    let filtered = if options.show_dotfiles {
        rows.to_vec()
    } else {
        filter_dotfiles(rows)
    };
    if options.sort_mode == ExplorerSortMode::Name && options.folders_first {
        return filtered;
    }
    sort_subtrees(&filtered, options.sort_mode, options.folders_first)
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

/// Recursively orders sibling subtrees according to `sort_mode` and `folders_first`.
///
/// When depth-0 workspace roots are present, root order is preserved so the primary workspace root
/// stays pinned at row 0 even in multi-root sessions.
fn sort_subtrees(
    rows: &[ExplorerRow],
    sort_mode: ExplorerSortMode,
    folders_first: bool,
) -> Vec<ExplorerRow> {
    let (mut roots, _) = parse_subtrees(rows, 0, None);
    if roots.iter().any(|node| node.row.depth == 0) {
        for node in &mut roots {
            if !node.children.is_empty() {
                sort_siblings(&mut node.children, sort_mode, folders_first);
            }
        }
    } else {
        sort_siblings(&mut roots, sort_mode, folders_first);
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

fn sort_siblings(
    siblings: &mut [Subtree<'_>],
    sort_mode: ExplorerSortMode,
    folders_first: bool,
) {
    siblings.sort_by(|left, right| compare_rows(left.row, right.row, sort_mode, folders_first));
    for node in siblings {
        if !node.children.is_empty() {
            sort_siblings(&mut node.children, sort_mode, folders_first);
        }
    }
}

/// Compares two sibling rows without allocating lowercase copies.
fn compare_rows(
    left: &ExplorerRow,
    right: &ExplorerRow,
    sort_mode: ExplorerSortMode,
    folders_first: bool,
) -> Ordering {
    if folders_first {
        match (left.has_children, right.has_children) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            (true, true) => return compare_name_then_path(left, right),
            (false, false) => {}
        }
    }
    match sort_mode {
        ExplorerSortMode::Name => compare_name_then_path(left, right),
        ExplorerSortMode::Type => {
            // Directories have no file extension even when their name contains a dot (e.g. `v1.0`).
            let ext_l = if left.has_children {
                ""
            } else {
                file_extension_slice(&left.label)
            };
            let ext_r = if right.has_children {
                ""
            } else {
                file_extension_slice(&right.label)
            };
            cmp_ascii_ci(ext_l, ext_r).then_with(|| compare_name_then_path(left, right))
        }
    }
}

fn compare_name_then_path(left: &ExplorerRow, right: &ExplorerRow) -> Ordering {
    cmp_ascii_ci(&left.label, &right.label).then_with(|| left.path.cmp(&right.path))
}

fn cmp_ascii_ci(a: &str, b: &str) -> Ordering {
    a.bytes()
        .map(|ch| ch.to_ascii_lowercase())
        .cmp(b.bytes().map(|ch| ch.to_ascii_lowercase()))
}

fn file_extension_slice(label: &str) -> &str {
    match label.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < label.len() => &label[dot + 1..],
        _ => "",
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
        let opts = ExplorerViewOptions {
            show_dotfiles: false,
            ..ExplorerViewOptions::default()
        };
        let visible = apply_explorer_view_options(&rows, opts);
        let paths: Vec<&str> = visible.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, vec!["", "src", "src/main.rs"]);
    }

    #[test]
    fn sorts_name_type_and_folders_first_matrix_deterministically() {
        let rows = vec![
            mk(1, "", "root", 0, true),
            mk(2, "zeta_dir", "zeta_dir", 1, true),
            mk(3, "alpha.toml", "alpha.toml", 1, false),
            mk(4, "beta.rs", "beta.rs", 1, false),
            mk(5, "gamma.md", "gamma.md", 1, false),
        ];
        let name_ff = apply_explorer_view_options(&rows, ExplorerViewOptions::default());
        assert_eq!(
            name_ff.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
            vec!["", "zeta_dir", "alpha.toml", "beta.rs", "gamma.md"]
        );

        let name_mixed = apply_explorer_view_options(
            &rows,
            ExplorerViewOptions {
                sort_mode: ExplorerSortMode::Name,
                show_dotfiles: true,
                folders_first: false,
            },
        );
        assert_eq!(
            name_mixed.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
            vec!["", "alpha.toml", "beta.rs", "gamma.md", "zeta_dir"]
        );

        let type_ff = apply_explorer_view_options(
            &rows,
            ExplorerViewOptions {
                sort_mode: ExplorerSortMode::Type,
                show_dotfiles: true,
                folders_first: true,
            },
        );
        assert_eq!(
            type_ff.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
            vec!["", "zeta_dir", "gamma.md", "beta.rs", "alpha.toml"]
        );

        let with_dot_dir = vec![
            mk(1, "", "root", 0, true),
            mk(2, "alpha.toml", "alpha.toml", 1, false),
            mk(3, "beta.rs", "beta.rs", 1, false),
            mk(4, "v1.0", "v1.0", 1, true),
            mk(5, "data.json", "data.json", 1, false),
            mk(6, "gamma.md", "gamma.md", 1, false),
        ];
        let type_mixed = apply_explorer_view_options(
            &with_dot_dir,
            ExplorerViewOptions {
                sort_mode: ExplorerSortMode::Type,
                show_dotfiles: true,
                folders_first: false,
            },
        );
        assert_eq!(
            type_mixed.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
            vec!["", "v1.0", "data.json", "gamma.md", "beta.rs", "alpha.toml"]
        );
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
        let opts = ExplorerViewOptions {
            sort_mode: ExplorerSortMode::Type,
            ..ExplorerViewOptions::default()
        };
        let sorted = apply_explorer_view_options(&rows, opts);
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
        let opts = ExplorerViewOptions {
            sort_mode: ExplorerSortMode::Type,
            ..ExplorerViewOptions::default()
        };
        let sorted = apply_explorer_view_options(&rows, opts);
        let paths: Vec<&str> = sorted.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(
            paths,
            vec!["", "a.md", "z.toml", "C:/other", "C:/other/a.md", "C:/other/b.rs"]
        );
    }

    #[test]
    fn sort_mode_setting_codec_round_trips_case_insensitively() {
        assert_eq!(ExplorerSortMode::from_setting("name"), Some(ExplorerSortMode::Name));
        assert_eq!(ExplorerSortMode::from_setting("TYPE"), Some(ExplorerSortMode::Type));
        assert_eq!(ExplorerSortMode::from_setting("unknown"), None);
        assert_eq!(ExplorerSortMode::Name.as_str(), "name");
        assert_eq!(ExplorerSortMode::Type.as_str(), "type");
        assert_eq!(ExplorerSortMode::Name.json_literal(), "\"name\"");
        assert_eq!(ExplorerSortMode::Type.json_literal(), "\"type\"");
    }
}
