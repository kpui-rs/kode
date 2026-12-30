// @author kongweiguang
#![deny(unsafe_code)]

//! Brace-aware glob pattern splitting and zero-dependency include/exclude path filtering.
//!
//! Splitting tracks brace nesting and backslash escapes so patterns like
//! `"crates/{a,b}/**/*.rs, !**/target/**"` split cleanly without breaking brace expressions
//! without pulling extra crates into the workspace binary.

/// Maximum patterns produced from brace expansion per entry to prevent combinatorial blowup.
const MAX_EXPANDED_PATTERNS: usize = 64;

/// Splits comma-separated glob patterns while preserving commas inside `{...}` and `\` escapes.
#[must_use]
pub fn split_glob_patterns(text: &str) -> Vec<String> {
    let mut patterns = Vec::new();
    let mut start = 0usize;
    let mut brace_depth = 0usize;
    let mut escaped = false;

    for (idx, ch) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '{' => brace_depth += 1,
            '}' => brace_depth = brace_depth.saturating_sub(1),
            ',' if brace_depth == 0 => {
                let piece = text[start..idx].trim();
                if !piece.is_empty() {
                    patterns.push(piece.to_owned());
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        patterns.push(tail.to_owned());
    }
    patterns
}

/// Compiled include/exclude glob filter applied to normalized `/`-separated relative paths.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobFilter {
    includes: Vec<String>,
    excludes: Vec<String>,
}

impl GlobFilter {
    /// Builds a filter from raw include and exclude pattern lists (supporting `{a,b}` braces).
    #[must_use]
    pub fn new(include_globs: &[String], exclude_globs: &[String]) -> Self {
        let mut includes = Vec::new();
        let mut excludes = Vec::new();
        for raw in include_globs {
            for pattern in split_glob_patterns(raw) {
                if let Some(negated) = pattern.strip_prefix('!') {
                    push_expanded(&mut excludes, negated.trim());
                } else {
                    push_expanded(&mut includes, &pattern);
                }
            }
        }
        for raw in exclude_globs {
            for pattern in split_glob_patterns(raw) {
                let cleaned = pattern.strip_prefix('!').unwrap_or(&pattern).trim();
                push_expanded(&mut excludes, cleaned);
            }
        }
        Self { includes, excludes }
    }

    /// Returns `true` when no include or exclude patterns are active.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.includes.is_empty() && self.excludes.is_empty()
    }

    /// Returns `true` when normalized relative `path` satisfies include rules and avoids excludes.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        let norm = normalize_rel(path);
        if self.excludes.iter().any(|pat| glob_matches(pat, &norm)) {
            return false;
        }
        self.includes.is_empty() || self.includes.iter().any(|pat| glob_matches(pat, &norm))
    }
}

fn normalize_rel(path: &str) -> String {
    let slash = path.replace('\\', "/");
    slash.strip_prefix("./").unwrap_or(&slash).to_owned()
}

fn push_expanded(out: &mut Vec<String>, pattern: &str) {
    if pattern.is_empty() {
        return;
    }
    for expanded in expand_braces(&normalize_rel(pattern)) {
        if !expanded.is_empty() {
            out.push(expanded);
        }
    }
}

/// Expands flat or nested `{a,b}` groups up to [`MAX_EXPANDED_PATTERNS`].
fn expand_braces(pattern: &str) -> Vec<String> {
    let mut results = vec![pattern.to_owned()];
    let mut index = 0usize;
    while index < results.len() && results.len() < MAX_EXPANDED_PATTERNS {
        let current = results[index].clone();
        let Some((open, close, alts)) = find_innermost_brace_group(&current) else {
            index += 1;
            continue;
        };
        let prefix = &current[..open];
        let suffix = &current[close + 1..];
        let mut expanded = Vec::with_capacity(alts.len());
        for alt in alts {
            if results.len() + expanded.len() > MAX_EXPANDED_PATTERNS {
                break;
            }
            expanded.push(format!("{prefix}{alt}{suffix}"));
        }
        results.splice(index..=index, expanded);
    }
    results
}

fn find_innermost_brace_group(text: &str) -> Option<(usize, usize, Vec<String>)> {
    let mut last_open: Option<usize> = None;
    let mut escaped = false;
    for (idx, ch) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '{' => last_open = Some(idx),
            '}' => {
                if let Some(open) = last_open {
                    let body = &text[open + 1..idx];
                    return Some((open, idx, split_unescaped_commas(body)));
                }
            }
            _ => {}
        }
    }
    None
}

fn split_unescaped_commas(text: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut start = 0usize;
    let mut escaped = false;
    for (idx, ch) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == ',' {
            items.push(text[start..idx].to_owned());
            start = idx + 1;
        }
    }
    items.push(text[start..].to_owned());
    items
}

/// Matches a normalized glob pattern (`**`, `*`, `?`, bare filename) against a relative path.
fn glob_matches(pattern: &str, path: &str) -> bool {
    // A bare pattern without `/` matches the basename (matching standard ripgrep UX for `*.rs`).
    if !pattern.contains('/') {
        let basename = path.rsplit('/').next().unwrap_or(path);
        return wildcard_match(pattern.as_bytes(), basename.as_bytes());
    }
    wildcard_match(pattern.as_bytes(), path.as_bytes())
}

/// Deterministic O(P*T) glob matcher supporting `**/` (zero or more dirs), `**`, `*`, and `?`.
fn wildcard_match(pat: &[u8], text: &[u8]) -> bool {
    let n = pat.len();
    let m = text.len();
    // `dp[j]` tracks whether `pat[..i]` matches `text[..j]`.
    let mut prev = vec![false; m + 1];
    let mut curr = vec![false; m + 1];
    prev[0] = true;

    let mut i = 0usize;
    while i < n {
        curr.fill(false);
        if i + 1 < n && pat[i] == b'*' && pat[i + 1] == b'*' {
            let step = if i + 2 < n && pat[i + 2] == b'/' {
                3
            } else {
                2
            };
            // `**` / `**/` matches zero or more arbitrary bytes (including `/`).
            let mut matched = false;
            for j in 0..=m {
                matched |= prev[j];
                curr[j] = matched;
            }
            i += step;
        } else if pat[i] == b'*' {
            // Single `*` matches zero or more non-`/` bytes.
            curr[0] = prev[0];
            for j in 1..=m {
                curr[j] = prev[j] || (curr[j - 1] && text[j - 1] != b'/');
            }
            i += 1;
        } else if pat[i] == b'?' {
            for j in 1..=m {
                curr[j] = prev[j - 1] && text[j - 1] != b'/';
            }
            i += 1;
        } else {
            let pb = pat[i];
            for j in 1..=m {
                curr[j] = prev[j - 1] && byte_eq_ci(pb, text[j - 1]);
            }
            i += 1;
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[m]
}

#[inline]
fn byte_eq_ci(a: u8, b: u8) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::{GlobFilter, split_glob_patterns};

    #[test]
    fn splits_commas_while_preserving_braces_and_escapes() {
        let parts = split_glob_patterns(r"crates/{a,b}/**/*.rs, !**/target/**, foo\,bar.txt");
        assert_eq!(
            parts,
            vec![
                r"crates/{a,b}/**/*.rs",
                r"!**/target/**",
                r"foo\,bar.txt",
            ]
        );
    }

    #[test]
    fn matches_brace_expanded_includes_and_excludes() {
        let filter = GlobFilter::new(
            &["crates/{core,ui}/**/*.{rs,toml}".to_owned()],
            &["**/target/**".to_owned(), "**/*_test.rs".to_owned()],
        );
        assert!(filter.matches("crates/core/src/lib.rs"));
        assert!(filter.matches("crates/ui/Cargo.toml"));
        assert!(!filter.matches("crates/other/src/lib.rs"));
        assert!(!filter.matches("crates/core/target/debug/gen.rs"));
        assert!(!filter.matches("crates/ui/src/bar_test.rs"));
    }

    #[test]
    fn bare_extension_and_inline_negation_work() {
        let filter = GlobFilter::new(&["*.rs, !mod.rs".to_owned()], &[]);
        assert!(filter.matches("src/engine.rs"));
        assert!(filter.matches("lib.rs"));
        assert!(!filter.matches("src/mod.rs"));
        assert!(!filter.matches("README.md"));
    }

    #[test]
    fn global_search_engine_applies_include_and_exclude_globs() {
        use std::sync::Arc;
        use std::time::Duration;

        use crate::search::{GlobalSearchEngine, SearchQuery};
        use crate::workspace::StdWorkspaceFs;

        let dir = std::env::temp_dir().join(format!("kode-feat5-glob-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(dir.join("docs")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(dir.join("src/main.rs"), "needle in rs\n").unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(dir.join("src/skip.rs"), "needle skipped\n").unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(dir.join("docs/note.md"), "needle in md\n").unwrap_or_else(|e| panic!("{e}"));

        let engine = GlobalSearchEngine::new(Arc::new(StdWorkspaceFs::new(&dir)), 2);
        let query = SearchQuery::new("needle")
            .with_include_globs(["**/*.{rs,md}".to_owned()])
            .with_exclude_globs(["**/skip.rs".to_owned()]);
        let sub = engine.start_search(query).unwrap_or_else(|e| panic!("{e}"));
        let mut paths = Vec::new();
        while let Ok(Some(batch)) = sub.recv_timeout(Duration::from_secs(2)) {
            for hit in batch.hits {
                paths.push(hit.path);
            }
            if batch.complete {
                break;
            }
        }
        paths.sort();
        assert_eq!(paths, vec!["docs/note.md", "src/main.rs"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
