// @author kongweiguang
#![deny(unsafe_code)]

//! Live Explorer inline filter and `files.exclude` adapter backed by `kode_core::workspace`.

use kode_core::workspace::{FilesExcludeMatcher, matches_tree_filter};

use super::ExplorerRow;

/// Filters already-projected Explorer rows by `files.exclude` rules and inline search query,
/// preserving ancestor directories whenever any descendant file matches.
pub(crate) fn filter_explorer_rows(
    rows: &[ExplorerRow],
    exclude: &FilesExcludeMatcher,
    query: &str,
) -> Vec<ExplorerRow> {
    let mut included = Vec::with_capacity(rows.len());
    let mut ancestors: Vec<(u16, bool)> = Vec::new();
    for row in rows {
        while ancestors.last().is_some_and(|(depth, _)| *depth >= row.depth) {
            ancestors.pop();
        }
        let excluded = exclude.is_excluded(&row.path)
            || ancestors.last().is_some_and(|(_, parent_excluded)| *parent_excluded);
        if !excluded {
            included.push(row);
        }
        if row.has_children {
            ancestors.push((row.depth, excluded));
        }
    }
    if query.trim().is_empty() {
        return included.into_iter().cloned().collect();
    }
    let mut keep = vec![false; included.len()];
    let mut parents: Vec<(u16, usize)> = Vec::new();
    for (index, row) in included.iter().enumerate() {
        while parents.last().is_some_and(|(depth, _)| *depth >= row.depth) {
            parents.pop();
        }
        if matches_tree_filter(&row.path, &row.label, query) {
            keep[index] = true;
            for &(_, parent) in &parents {
                keep[parent] = true;
            }
        }
        if row.has_children {
            parents.push((row.depth, index));
        }
    }
    included
        .into_iter()
        .zip(keep)
        .filter(|&(_, keep)| keep)
        .map(|(row, _)| row.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::workspace::GitFileStatus;
    use kpui::types::RowKey;

    fn sample_row(id: u64, path: &str, label: &str, is_dir: bool) -> ExplorerRow {
        ExplorerRow {
            key: RowKey::new(id).unwrap_or_else(|| panic!("nonzero")),
            path: path.to_owned(),
            label: label.to_owned(),
            depth: if path.contains('/') { 1 } else { 0 },
            expanded: true,
            has_children: is_dir,
            status: GitFileStatus::Clean,
            badge: None,
            selected: false,
            dirty_descendant: false,
        }
    }

    #[test]
    fn filters_excluded_globs_and_keeps_matching_parent_folders() {
        let rows = vec![
            sample_row(1, "src", "src", true),
            sample_row(2, "src/main.rs", "main.rs", false),
            sample_row(3, "target", "target", true),
            sample_row(4, "docs", "docs", true),
            sample_row(5, "docs/guide.md", "guide.md", false),
        ];
        let exclude = FilesExcludeMatcher::with_defaults();
        let filtered = filter_explorer_rows(&rows, &exclude, "main");
        let names: Vec<&str> = filtered.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(names, vec!["src", "main.rs"]);
    }
}
