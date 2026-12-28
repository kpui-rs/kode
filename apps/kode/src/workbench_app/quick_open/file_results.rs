// @author kongweiguang
#![deny(unsafe_code)]

//! File-result projection for unified Quick Open with duplicate-basename disambiguation.
//!
//! Duplicate file names are ambiguous in a flat result list, so each duplicate row keeps only
//! the shortest trailing parent-directory suffix that uniquely identifies it. This avoids
//! repeating long shared prefixes while still letting users tell identical basenames apart.

use crate::icons::KodeIcon;

use super::mode::{parse_path_with_position, split_relative_dir_and_name};
use super::{MAX_QUERY_RESULTS, QuickOpenItem, QuickOpenItemKind, QuickOpenState};

impl QuickOpenState {
    /// Rebuilds file rows from the committed index snapshot and preserves `:line[:col]` badges.
    ///
    /// This is a pure in-memory projection over `self.index`; it never touches the filesystem and
    /// therefore stays safe to run synchronously on every keystroke.
    pub(super) fn refresh_file_results(&mut self, inner: &str) {
        let target = parse_path_with_position(inner);
        let needle = if target.line.is_some() {
            target.path
        } else {
            inner
        };
        let badge = target
            .line
            .map(|line| match target.col {
                Some(col) => format!(":{line}:{col}"),
                None => format!(":{line}"),
            })
            .unwrap_or_default();
        let inner_empty = inner.is_empty();
        let matches = self.index.search_fuzzy(needle, MAX_QUERY_RESULTS);

        // Group directory subtitles by basename so duplicate names can be disambiguated once.
        let mut dirs_by_name: std::collections::BTreeMap<String, Vec<String>> =
            std::collections::BTreeMap::new();
        for matched in &matches {
            let (dir, name) = split_relative_dir_and_name(&matched.path);
            dirs_by_name
                .entry(name.to_owned())
                .or_default()
                .push(dir.to_owned());
        }

        self.items = matches
            .into_iter()
            .map(|matched| {
                let (dir, name) = split_relative_dir_and_name(&matched.path);
                let name_offset = matched.path.len().saturating_sub(name.len());
                let match_positions = matched
                    .match_positions
                    .iter()
                    .filter_map(|pos| pos.checked_sub(name_offset))
                    .filter(|&rel| name.is_char_boundary(rel))
                    .collect();
                let other_dirs: Vec<&str> = dirs_by_name
                    .get(name)
                    .map(|dirs| dirs.iter().map(String::as_str).collect())
                    .unwrap_or_default();
                let subtitle = shortest_unique_suffix(dir, &other_dirs);
                let is_recent = inner_empty && self.mru.file_rank(&matched.path) != usize::MAX;
                let row_badge = if !badge.is_empty() {
                    badge.clone()
                } else if is_recent {
                    crate::workbench_app::i18n::tr("common-qo-recent-badge")
                } else {
                    String::new()
                };
                QuickOpenItem {
                    title: name.to_owned(),
                    subtitle,
                    badge: row_badge,
                    icon: KodeIcon::File.source(),
                    match_positions,
                    kind: QuickOpenItemKind::File { path: matched.path },
                }
            })
            .collect();
        self.mru.sort_file_items(&mut self.items);
    }
}

/// Returns the shortest trailing parent-directory suffix that is unique among `siblings`.
///
/// `siblings` must contain every directory sharing the same basename (including `dir` itself).
/// When the directory is empty or no shorter suffix is unique, the full directory is returned so
/// the row always shows enough context to disambiguate duplicates.
fn shortest_unique_suffix(dir: &str, siblings: &[&str]) -> String {
    if dir.is_empty() || siblings.len() <= 1 {
        return dir.to_owned();
    }
    let segments: Vec<&str> = dir.split('/').collect();
    for depth in 1..=segments.len() {
        let suffix = segments[segments.len() - depth..].join("/");
        let unique = siblings.iter().all(|other| {
            *other == dir || !(*other == suffix || other.ends_with(&format!("/{suffix}")))
        });
        if unique {
            return suffix;
        }
    }
    dir.to_owned()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kode_core::WorkspaceFileIndex;

    use super::{QuickOpenState, shortest_unique_suffix};
    use crate::workbench_app::quick_open::QuickOpenMode;

    fn state_with(paths: &[&str]) -> QuickOpenState {
        let index = Arc::new(WorkspaceFileIndex::from_paths(
            paths.iter().map(|p| (*p).to_owned()),
            1,
        ));
        let mut state = QuickOpenState::new();
        state.set_workspace_gen(1);
        assert!(state.apply_index_snapshot(index));
        state
    }

    #[test]
    fn duplicate_basenames_keep_only_the_shortest_unique_parent_suffix() {
        let mut state = state_with(&[
            "apps/kode/src/main.rs",
            "crates/kode_core/src/main.rs",
            "unique.rs",
        ]);
        state.open_with_mode(QuickOpenMode::Files);
        state.set_query("main.rs".to_owned());
        let subtitles: Vec<&str> = state
            .items
            .iter()
            .map(|item| item.subtitle.as_str())
            .collect();
        assert!(
            subtitles.contains(&"kode/src"),
            "got subtitles: {subtitles:?}"
        );
        assert!(
            subtitles.contains(&"kode_core/src"),
            "got subtitles: {subtitles:?}"
        );
        assert!(
            !subtitles.iter().any(|s| s == &"apps/kode/src"),
            "shared prefixes must be dropped: {subtitles:?}"
        );
    }

    #[test]
    fn unique_basename_keeps_full_directory_and_empty_dir_stays_empty() {
        assert_eq!(
            shortest_unique_suffix("apps/kode/src", &["apps/kode/src"]),
            "apps/kode/src"
        );
        assert_eq!(shortest_unique_suffix("", &["", "other"]), "");
        assert_eq!(
            shortest_unique_suffix("a/b/c", &["a/b/c", "x/b/c"]),
            "a/b/c"
        );
    }
}
