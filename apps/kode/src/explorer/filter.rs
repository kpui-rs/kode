// @author kongweiguang
#![deny(unsafe_code)]

//! Live Explorer inline filter and `files.exclude` adapter backed by `kode_core::workspace`.

#[cfg(test)]
use kode_core::workspace::GitFileStatus;
use kode_core::workspace::{FilesExcludeMatcher, matches_tree_filter};
#[cfg(test)]
use kpui::types::RowKey;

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

/// Filters Explorer rows while also revealing matching descendants from `index_paths` inside
/// collapsed folders, without modifying the controller's saved `expanded` state.
#[cfg(test)]
#[must_use]
pub(crate) fn filter_explorer_rows_with_index(
    rows: &[ExplorerRow],
    exclude: &FilesExcludeMatcher,
    query: &str,
    index_paths: &[String],
) -> Vec<ExplorerRow> {
    if query.trim().is_empty() {
        return filter_explorer_rows(rows, exclude, query);
    }
    let mut base = filter_explorer_rows(rows, exclude, query);
    let mut present: std::collections::BTreeSet<String> =
        base.iter().map(|r| r.path.clone()).collect();
    let mut extra_key: u64 = 1_u64 << 59;
    let mut next_key = || {
        extra_key = extra_key.saturating_add(1);
        RowKey::new(extra_key)
    };
    let mut added_any = false;
    for raw_path in index_paths {
        let normalized = raw_path.trim().replace('\\', "/");
        let path = normalized.trim_matches('/');
        if path.is_empty() || exclude.is_excluded(path) {
            continue;
        }
        let leaf = path.rsplit('/').next().unwrap_or(path);
        if !matches_tree_filter(path, leaf, query) || present.contains(path) {
            continue;
        }
        // Insert missing ancestors in order before appending the matching descendant.
        let segments: Vec<&str> = path.split('/').collect();
        let mut accum = String::new();
        for (depth_idx, seg) in segments.iter().enumerate() {
            if !accum.is_empty() {
                accum.push('/');
            }
            accum.push_str(seg);
            if present.contains(&accum) {
                continue;
            }
            let is_dir = depth_idx + 1 < segments.len();
            if let Some(key) = next_key() {
                base.push(ExplorerRow {
                    key,
                    path: accum.clone(),
                    label: (*seg).to_owned(),
                    depth: u16::try_from(depth_idx + 1).unwrap_or(u16::MAX),
                    expanded: is_dir,
                    has_children: is_dir,
                    status: GitFileStatus::Clean,
                    badge: None,
                    selected: false,
                    dirty_descendant: false,
                });
                present.insert(accum.clone());
                added_any = true;
            }
        }
    }
    if added_any {
        base.sort_by(|left, right| {
            if left.path.is_empty() {
                return std::cmp::Ordering::Less;
            }
            if right.path.is_empty() {
                return std::cmp::Ordering::Greater;
            }
            left.path.cmp(&right.path)
        });
    }
    base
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
