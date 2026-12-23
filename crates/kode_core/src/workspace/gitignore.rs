// @author kongweiguang

//! Pure Rust `.gitignore` parsing and nested path matching.

/// One parsed ignore rule scoped to the directory containing its source file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct IgnoreRule {
    base: String,
    pattern: String,
    negated: bool,
    directory_only: bool,
    match_component: bool,
}

/// Ordered ignore rules loaded from root and nested `.gitignore` files.
#[derive(Clone, Debug, Default)]
pub struct GitignoreMatcher {
    rules: Vec<IgnoreRule>,
}

impl GitignoreMatcher {
    /// Creates a matcher with the mandatory `.git/` exclusion.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces rules previously loaded for `directory` and appends the new file's rules.
    pub fn add_file(
        &mut self,
        directory: &str,
        contents: &str,
    ) -> Result<(), super::WorkspaceError> {
        let base = super::types::normalize_relative_path(directory)?;
        self.rules.retain(|rule| rule.base != base);
        for raw_line in contents.lines() {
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
                pattern: pattern.to_owned(),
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

    /// Returns whether a normalized path is ignored by the last applicable rule.
    #[must_use]
    pub fn is_ignored(&self, path: &str, is_dir: bool) -> bool {
        let Ok(path) = super::types::normalize_relative_path(path) else {
            return true;
        };
        if path.split('/').any(|component| component == ".git") {
            return true;
        }
        if path.is_empty() {
            return false;
        }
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
fn glob_matches(pattern: &[u8], text: &[u8]) -> bool {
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
    use super::GitignoreMatcher;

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
}
