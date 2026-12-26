// @author kongweiguang
#![deny(unsafe_code)]

//! Live Explorer inline filter and `files.exclude` adapter backed by `kode_core::workspace`.

use kode_core::workspace::{FilesExcludeMatcher, filter_tree_paths_preserving_parents};

use super::ExplorerRow;

/// Filters already-projected Explorer rows by `files.exclude` rules and inline search query,
/// preserving ancestor directories whenever any descendant file matches.
#[allow(
    dead_code,
    reason = "Live Explorer inline filter adapter ready for toolbar input binding"
)]
pub(crate) fn filter_explorer_rows(
    rows: &[ExplorerRow],
    exclude: &FilesExcludeMatcher,
    query: &str,
) -> Vec<ExplorerRow> {
    let after_exclude: Vec<&ExplorerRow> = rows
        .iter()
        .filter(|row| !exclude.is_excluded(&row.path))
        .collect();
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return after_exclude.into_iter().cloned().collect();
    }
    let tuple_rows: Vec<(String, String, bool)> = after_exclude
        .iter()
        .map(|row| (row.path.clone(), row.label.clone(), row.has_children))
        .collect();
    let keep = filter_tree_paths_preserving_parents(&tuple_rows, trimmed);
    after_exclude
        .into_iter()
        .zip(keep)
        .filter(|&(_, k)| k)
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
