// @author kongweiguang

//! Shared Explorer/Search ignore parsing, configurable defaults, and explicit browse opt-in.

use std::collections::BTreeSet;

/// Traversal policy for product defaults and parsed ignore rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum IgnoreTraversal {
    /// Apply `.gitignore` rules and configurable product-default directories.
    #[default]
    RespectRules,
    /// Allow explicit browsing of ignored directories; `.git` remains protected.
    BrowseIgnored,
}

/// One parsed ignore rule scoped to the directory containing its source file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct IgnoreRule {
    base: String,
    pattern: String,
    negated: bool,
    directory_only: bool,
    match_component: bool,
}

/// Ordered ignore rules plus configurable product-default directory names.
#[derive(Clone, Debug)]
pub struct GitignoreMatcher {
    rules: Vec<IgnoreRule>,
    default_directories: BTreeSet<String>,
}

impl Default for GitignoreMatcher {
    /// Creates the shared standard configuration with `target` and `node_modules` defaults.
    fn default() -> Self {
        Self::new()
    }
}

impl GitignoreMatcher {
    /// Creates a matcher with standard product defaults and mandatory `.git` exclusion.
    #[must_use]
    pub fn new() -> Self {
        let mut matcher = Self::empty();
        matcher.default_directories.insert("target".to_string());
        matcher
            .default_directories
            .insert("node_modules".to_string());
        matcher
    }

    /// Creates a matcher with no product-default directories; `.git` is still excluded.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            rules: Vec::new(),
            default_directories: BTreeSet::new(),
        }
    }

    /// Adds one direct-child directory name to the configurable product defaults.
    pub fn add_default_directory(&mut self, name: &str) -> Result<(), super::WorkspaceError> {
        let normalized = super::types::normalize_relative_path(name)?;
        if normalized.is_empty() || normalized.contains('/') {
            return Err(super::WorkspaceError::InvalidRelativePath(name.to_string()));
        }
        self.default_directories.insert(normalized);
        Ok(())
    }

    /// Removes one product default and returns whether it was present.
    pub fn remove_default_directory(&mut self, name: &str) -> bool {
        self.default_directories.remove(name.trim_end_matches('/'))
    }

    /// Iterates over configured product-default directory names in deterministic order.
    pub fn default_directories(&self) -> impl Iterator<Item = &str> {
        self.default_directories.iter().map(String::as_str)
    }

    /// Replaces rules previously loaded for `directory` and appends the new file's rules.
    pub fn add_file(
        &mut self,
        directory: &str,
        contents: &str,
    ) -> Result<(), super::WorkspaceError> {
        let base = super::types::normalize_relative_path(directory)?;
        self.rules.retain(|rule| rule.base != base);
        for raw_line in crate::decode_text_input(contents).lines() {
            let line = raw_line.trim_end_matches([' ', '\t', '\r']);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (negated, mut pattern) = if let Some(rest) = line.strip_prefix('!') {
                (true, rest)
            } else {
                (false, line)
            };
            if pattern.is_empty() || pattern == "!" {
                continue;
            }
            if let Some(escaped) = pattern.strip_prefix("\\!") {
                pattern = escaped;
            } else if let Some(escaped) = pattern.strip_prefix("\\#") {
                pattern = escaped;
            }
            let anchored = pattern.starts_with('/');
            pattern = pattern.strip_prefix('/').unwrap_or(pattern);
            let directory_only = pattern.ends_with('/');
            pattern = pattern.trim_end_matches('/');
            if pattern.is_empty() {
                continue;
            }
            let match_component = !anchored && !pattern.contains('/');
            self.rules.push(IgnoreRule {
                base: base.clone(),
                pattern: pattern.to_string(),
                negated,
                directory_only,
                match_component,
            });
        }
        Ok(())
    }

    /// Removes rules previously loaded for one directory.
    pub fn remove_file(&mut self, directory: &str) -> Result<(), super::WorkspaceError> {
        let base = super::types::normalize_relative_path(directory)?;
        self.rules.retain(|rule| rule.base != base);
        Ok(())
    }

    /// Returns whether a normalized path is ignored under `RespectRules`.
    #[must_use]
    pub fn is_ignored(&self, path: &str, is_dir: bool) -> bool {
        self.is_ignored_with_policy(path, is_dir, IgnoreTraversal::RespectRules)
    }

    /// Applies the selected traversal policy while always protecting Git metadata.
    #[must_use]
    pub fn is_ignored_with_policy(
        &self,
        path: &str,
        is_dir: bool,
        policy: IgnoreTraversal,
    ) -> bool {
        let Ok(path) = super::types::normalize_relative_path(path) else {
            return true;
        };
        if path.split('/').any(|component| component == ".git") {
            return true;
        }
        if path.is_empty() || policy == IgnoreTraversal::BrowseIgnored {
            return false;
        }
        if self.is_default_ignored(&path, is_dir) {
            return true;
        }
        self.is_ignored_by_rules(&path, is_dir)
    }

    /// Checks configurable directory defaults before ordered `.gitignore` rules.
    fn is_default_ignored(&self, path: &str, is_dir: bool) -> bool {
        let components: Vec<_> = path.split('/').collect();
        components.iter().enumerate().any(|(index, component)| {
            self.default_directories.contains(*component)
                && (index + 1 < components.len() || is_dir)
        })
    }

    /// Evaluates ordered rules for every directory prefix and the final path.
    fn is_ignored_by_rules(&self, path: &str, is_dir: bool) -> bool {
        let components: Vec<_> = path.split('/').collect();
        for end in 1..=components.len() {
            let prefix = components[..end].join("/");
            let prefix_is_dir = end < components.len() || is_dir;
            let mut ignored = false;
            for rule in &self.rules {
                if rule_matches(rule, &prefix, prefix_is_dir) {
                    ignored = !rule.negated;
                }
            }
            if ignored {
                return true;
            }
        }
        false
    }
}

/// Checks one rule against a directory prefix or final path component.
fn rule_matches(rule: &IgnoreRule, path: &str, is_dir: bool) -> bool {
    if rule.directory_only && !is_dir {
        return false;
    }
    let local = if rule.base.is_empty() {
        path
    } else if let Some(local) = path.strip_prefix(&rule.base) {
        let Some(local) = local.strip_prefix('/') else {
            return false;
        };
        local
    } else {
        return false;
    };
    if local.is_empty() {
        return false;
    }
    if rule.match_component {
        local
            .split('/')
            .any(|component| glob_matches(rule.pattern.as_bytes(), component.as_bytes()))
    } else {
        glob_matches(rule.pattern.as_bytes(), local.as_bytes())
    }
}

/// Matches `*`, `?`, and `**` with slash-aware dynamic programming.
pub(crate) fn glob_matches(pattern: &[u8], text: &[u8]) -> bool {
    let Some(width) = text.len().checked_add(1) else {
        return false;
    };
    let Some(cell_count) = pattern
        .len()
        .checked_add(1)
        .and_then(|height| height.checked_mul(width))
    else {
        return false;
    };
    if cell_count > 4_000_000 {
        return false;
    }
    let mut table = vec![false; cell_count];
    let at = |pattern_at: usize, text_at: usize| pattern_at * width + text_at;
    table[at(pattern.len(), text.len())] = true;
    for pattern_at in (0..pattern.len()).rev() {
        let is_star = pattern[pattern_at] == b'*';
        let double_star = is_star
            && pattern
                .get(pattern_at + 1)
                .is_some_and(|byte| *byte == b'*');
        let star_len = if double_star { 2 } else { usize::from(is_star) };
        let optional_directory = double_star
            && pattern
                .get(pattern_at + 2)
                .is_some_and(|byte| *byte == b'/');
        for text_at in (0..=text.len()).rev() {
            let result = if is_star {
                let skip_at = pattern_at + star_len + usize::from(optional_directory);
                table[at(skip_at, text_at)]
                    || text.get(text_at).is_some_and(|byte| {
                        (double_star || *byte != b'/') && table[at(pattern_at, text_at + 1)]
                    })
            } else if pattern[pattern_at] == b'?' {
                text.get(text_at)
                    .is_some_and(|byte| *byte != b'/' && table[at(pattern_at + 1, text_at + 1)])
            } else {
                text.get(text_at).is_some_and(|byte| {
                    *byte == pattern[pattern_at] && table[at(pattern_at + 1, text_at + 1)]
                })
            };
            table[at(pattern_at, text_at)] = result;
        }
    }
    table[0]
}

#[cfg(test)]
mod tests {
    use super::{GitignoreMatcher, IgnoreTraversal};

    /// Covers comments, negation, anchoring, directory rules, globstars, nested bases, and `.git`.
    #[test]
    fn matches_required_root_and_nested_patterns() {
        let mut matcher = GitignoreMatcher::new();
        matcher
            .add_file(
                "",
                "# generated\n*.log\n!keep.log\n/build\ntarget/\n**/*.tmp\n",
            )
            .unwrap_or_else(|error| panic!("root rules were rejected: {error}"));
        matcher
            .add_file("src/generated", "cache/\n!keep.rs\n")
            .unwrap_or_else(|error| panic!("nested rules were rejected: {error}"));
        assert!(matcher.is_ignored("out.log", false));
        assert!(!matcher.is_ignored("keep.log", false));
        assert!(matcher.is_ignored("build", true));
        assert!(!matcher.is_ignored("src/build", true));
        assert!(matcher.is_ignored("target", true));
        assert!(matcher.is_ignored("src/target/object.o", false));
        assert!(matcher.is_ignored("a/file.tmp", false));
        assert!(matcher.is_ignored("src/generated/cache/data.rs", false));
        assert!(!matcher.is_ignored("src/generated/keep.rs", false));
        assert!(matcher.is_ignored(".git/config", false));
        assert!(matcher.is_ignored("vendor/.git/objects/1", false));
    }

    /// Keeps a nested rule from leaking into a sibling directory.
    #[test]
    fn nested_rules_are_relative_to_their_source_directory() {
        let mut matcher = GitignoreMatcher::new();
        matcher
            .add_file("src", "private.txt\n")
            .unwrap_or_else(|error| panic!("nested rules were rejected: {error}"));
        assert!(matcher.is_ignored("src/private.txt", false));
        assert!(!matcher.is_ignored("tests/private.txt", false));
    }

    /// Verifies configurable product defaults and explicit ignored-directory browsing.
    #[test]
    fn defaults_are_configurable_and_explicit_browsing_still_protects_git() {
        let mut matcher = GitignoreMatcher::new();
        assert!(matcher.is_ignored("target/output.rs", false));
        assert!(matcher.is_ignored("src/node_modules", true));
        assert!(!matcher.is_ignored("target", false));
        assert!(!matcher.is_ignored_with_policy(
            "node_modules/package/index.js",
            false,
            IgnoreTraversal::BrowseIgnored,
        ));
        assert!(matcher.is_ignored_with_policy(
            ".git/config",
            false,
            IgnoreTraversal::BrowseIgnored,
        ));
        assert!(matcher.remove_default_directory("target/"));
        assert!(!matcher.is_ignored("target/output.rs", false));
        matcher
            .add_default_directory("target")
            .unwrap_or_else(|error| panic!("default rejected: {error}"));
        assert!(matcher.is_ignored("target/output.rs", false));
        assert!(!GitignoreMatcher::empty().is_ignored("node_modules/package", false));
    }
}
