// @author kongweiguang
#![deny(unsafe_code)]

//! VS Code-style `files.exclude` glob filtering and parent-preserving live File Tree search.

use std::collections::BTreeMap;

use super::gitignore::glob_matches;

/// Ordered `files.exclude` glob map supporting explicit `true` (hide) / `false` (keep) entries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesExcludeMatcher {
    rules: BTreeMap<String, bool>,
}

impl FilesExcludeMatcher {
    /// Creates an empty matcher that excludes nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a matcher pre-populated with standard noisy directories (`**/.git`, `**/target`, `**/node_modules`).
    #[must_use]
    pub fn with_defaults() -> Self {
        let mut matcher = Self::new();
        matcher.set_rule("**/.git", true);
        matcher.set_rule("**/target", true);
        matcher.set_rule("**/node_modules", true);
        matcher
    }

    /// Inserts or overrides one `files.exclude` pattern rule.
    pub fn set_rule(&mut self, pattern: impl Into<String>, excluded: bool) {
        let pat = pattern.into().trim().replace('\\', "/");
        if !pat.is_empty() {
            self.rules.insert(pat, excluded);
        }
    }

    /// Returns whether `relative_path` should be hidden by `files.exclude`.
    ///
    /// Explicit `false` overrides take precedence when a matching rule disables exclusion.
    #[must_use]
    pub fn is_excluded(&self, relative_path: &str) -> bool {
        let norm = relative_path.replace('\\', "/");
        let trimmed = norm.trim_matches('/');
        if trimmed.is_empty() {
            return false;
        }
        let basename = trimmed.rsplit('/').next().unwrap_or(trimmed);
        let mut matched_exclude = false;
        for (pattern, &enabled) in &self.rules {
            let pat = pattern.trim_end_matches('/');
            let matched = glob_matches(pat.as_bytes(), trimmed.as_bytes())
                || pat.strip_prefix("**/").is_some_and(|tail| {
                    glob_matches(tail.as_bytes(), basename.as_bytes())
                        || glob_matches(tail.as_bytes(), trimmed.as_bytes())
                })
                || (!pat.contains('/') && glob_matches(pat.as_bytes(), basename.as_bytes()));
            if matched {
                if !enabled {
                    return false;
                }
                matched_exclude = true;
            }
        }
        matched_exclude
    }
}

/// Checks whether a tree entry directly matches a live inline File Tree filter query.
#[must_use]
pub fn matches_tree_filter(relative_path: &str, label: &str, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    let path_lower = relative_path.replace('\\', "/").to_ascii_lowercase();
    let label_lower = label.to_ascii_lowercase();
    if label_lower.contains(&q) || path_lower.contains(&q) {
        return true;
    }
    // Support whitespace-separated multi-term narrowing (e.g. "src main").
    q.split_whitespace().all(|term| path_lower.contains(term))
}

/// Filters `(relative_path, label, is_dir)` rows for live tree search while preserving ancestor dirs.
#[must_use]
pub fn filter_tree_paths_preserving_parents(
    entries: &[(String, String, bool)],
    query: &str,
) -> Vec<bool> {
    let q = query.trim();
    if q.is_empty() {
        return vec![true; entries.len()];
    }
    let mut keep = vec![false; entries.len()];
    for (idx, (path, label, is_dir)) in entries.iter().enumerate() {
        if !*is_dir && matches_tree_filter(path, label, q) {
            keep[idx] = true;
            let norm = path.replace('\\', "/");
            let mut prefix = norm.as_str();
            while let Some((parent, _)) = prefix.rsplit_once('/') {
                prefix = parent;
                for (p_idx, (cand_path, _, cand_is_dir)) in entries.iter().enumerate() {
                    if *cand_is_dir && cand_path.replace('\\', "/") == parent {
                        keep[p_idx] = true;
                    }
                }
            }
        } else if *is_dir && matches_tree_filter(path, label, q) {
            keep[idx] = true;
        }
    }
    keep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_exclude_supports_globs_and_false_overrides() {
        let mut matcher = FilesExcludeMatcher::with_defaults();
        matcher.set_rule("*.log", true);
        matcher.set_rule("dist", true);
        matcher.set_rule("important.log", false);

        assert!(matcher.is_excluded(".git"));
        assert!(matcher.is_excluded("crates/app/target"));
        assert!(matcher.is_excluded("logs/debug.log"));
        assert!(matcher.is_excluded("dist"));
        assert!(!matcher.is_excluded("important.log"));
        assert!(!matcher.is_excluded("src/main.rs"));
    }

    #[test]
    fn live_tree_filter_preserves_matching_ancestors() {
        let rows = vec![
            ("src".to_owned(), "src".to_owned(), true),
            ("src/ui".to_owned(), "ui".to_owned(), true),
            ("src/ui/button.rs".to_owned(), "button.rs".to_owned(), false),
            ("docs".to_owned(), "docs".to_owned(), true),
            ("docs/readme.md".to_owned(), "readme.md".to_owned(), false),
        ];
        let keep = filter_tree_paths_preserving_parents(&rows, "ui button");
        assert_eq!(keep, vec![true, true, true, false, false]);
        assert_eq!(
            filter_tree_paths_preserving_parents(&rows, "  "),
            vec![true; 5]
        );
    }
}
