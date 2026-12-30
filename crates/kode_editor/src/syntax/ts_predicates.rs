// @author kongweiguang
#![deny(unsafe_code)]

//! Pure-Rust Tree-sitter query predicate evaluator and sweep-line capture precedence flattener.

pub use super::ts_regex::regex_is_match;
use crate::HighlightSpan;

/// One parsed predicate attached to a `TSQuery` pattern index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatternPredicate {
    /// `#eq?` / `#not-eq?` comparing captured source text to a literal string.
    EqCaptureString { capture_id: u32, value: String, negated: bool },
    /// `#eq?` / `#not-eq?` comparing two captured node texts.
    EqCaptureCapture { lhs: u32, rhs: u32, negated: bool },
    /// `#any-of?` / `#not-any-of?` checking membership against a literal set.
    AnyOf { capture_id: u32, values: Vec<String>, negated: bool },
    /// `#match?` / `#not-match?` matching a captured node against a lightweight regex.
    Match { capture_id: u32, pattern: String, negated: bool },
    /// `#set! <key> <value>` metadata (used by `injections.scm` for `injection.language`).
    SetProperty { key: String, value: String },
}

/// Captured byte range emitted by a single query match prior to overlap resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScoredCapture {
    pub start_byte: u32,
    pub end_byte: u32,
    pub pattern_index: u16,
    pub specificity: u8,
    pub token_kind: u16,
}

/// Resolved language injection range extracted from `injections.scm`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InjectionRegion {
    pub language: String,
    pub start_byte: usize,
    pub end_byte: usize,
}

/// Raw predicate step decoupled from C structs so `ts_predicates` stays 100% safe Rust.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PredicateToken {
    Capture(u32),
    Str(String),
}

/// Decodes raw predicate tokens (op name followed by capture/string arguments) into typed rules.
#[must_use]
pub fn decode_predicate_group(tokens: &[PredicateToken]) -> Option<PatternPredicate> {
    let PredicateToken::Str(op) = tokens.first()? else {
        return None;
    };
    let args = &tokens[1..];
    match op.as_str() {
        "eq?" | "not-eq?" => {
            let negated = op == "not-eq?";
            match (args.first(), args.get(1)) {
                (Some(PredicateToken::Capture(lhs)), Some(PredicateToken::Str(value))) => {
                    Some(PatternPredicate::EqCaptureString {
                        capture_id: *lhs,
                        value: value.clone(),
                        negated,
                    })
                }
                (Some(PredicateToken::Capture(lhs)), Some(PredicateToken::Capture(rhs))) => {
                    Some(PatternPredicate::EqCaptureCapture { lhs: *lhs, rhs: *rhs, negated })
                }
                _ => None,
            }
        }
        "any-of?" | "not-any-of?" => {
            let PredicateToken::Capture(capture_id) = args.first()? else { return None };
            let values = args[1..]
                .iter()
                .filter_map(|t| match t {
                    PredicateToken::Str(s) => Some(s.clone()),
                    PredicateToken::Capture(_) => None,
                })
                .collect();
            Some(PatternPredicate::AnyOf {
                capture_id: *capture_id,
                values,
                negated: op == "not-any-of?",
            })
        }
        "match?" | "not-match?" | "vim-match?" | "not-vim-match?" => {
            let (Some(PredicateToken::Capture(capture_id)), Some(PredicateToken::Str(pattern))) =
                (args.first(), args.get(1))
            else {
                return None;
            };
            Some(PatternPredicate::Match {
                capture_id: *capture_id,
                pattern: pattern.clone(),
                negated: op.starts_with("not-"),
            })
        }
        "set!" => {
            let PredicateToken::Str(key) = args.first()? else { return None };
            let value = match args.get(1) {
                Some(PredicateToken::Str(v)) => v.clone(),
                _ => String::new(),
            };
            Some(PatternPredicate::SetProperty { key: key.clone(), value })
        }
        _ => None,
    }
}

/// Evaluates all filtering predicates for one match against UTF-8 `source`.
#[must_use]
pub fn predicates_match(
    predicates: &[PatternPredicate],
    source: &str,
    captured_ranges: &[(u32, usize, usize)],
) -> bool {
    let find_text = |id: u32| -> Option<&str> {
        let &(_, s, e) = captured_ranges.iter().find(|&&(cid, _, _)| cid == id)?;
        source.get(s..e)
    };
    for pred in predicates {
        let ok = match pred {
            PatternPredicate::EqCaptureString { capture_id, value, negated } => {
                find_text(*capture_id).is_some_and(|t| (t == value.as_str()) ^ negated)
            }
            PatternPredicate::EqCaptureCapture { lhs, rhs, negated } => {
                matches!((find_text(*lhs), find_text(*rhs)), (Some(a), Some(b)) if (a == b) ^ negated)
            }
            PatternPredicate::AnyOf { capture_id, values, negated } => {
                find_text(*capture_id).is_some_and(|t| values.iter().any(|v| v == t) ^ negated)
            }
            PatternPredicate::Match { capture_id, pattern, negated } => {
                find_text(*capture_id).is_some_and(|t| regex_is_match(pattern, t) ^ negated)
            }
            PatternPredicate::SetProperty { .. } => true,
        };
        if !ok {
            return false;
        }
    }
    true
}

/// Extracts `#set! injection.language "..."` from a pattern's predicate list.
#[must_use]
pub fn injection_language_property(predicates: &[PatternPredicate]) -> Option<&str> {
    predicates.iter().find_map(|p| match p {
        PatternPredicate::SetProperty { key, value }
            if key == "injection.language" && !value.is_empty() =>
        {
            Some(value.as_str())
        }
        _ => None,
    })
}

/// Sweep-line flattens overlapping captures into sorted, non-overlapping `HighlightSpan`s.
///
/// Precedence mirrors Tree-sitter highlight queries: higher `specificity` wins first, then later
/// `pattern_index`, then narrower byte span (so inner expressions override outer wrappers).
#[must_use]
pub fn flatten_scored_captures(captures: &[ScoredCapture]) -> Vec<HighlightSpan> {
    if captures.is_empty() {
        return Vec::new();
    }
    let mut bounds: Vec<u32> = Vec::with_capacity(captures.len().saturating_mul(2));
    for c in captures {
        if c.end_byte > c.start_byte {
            bounds.push(c.start_byte);
            bounds.push(c.end_byte);
        }
    }
    bounds.sort_unstable();
    bounds.dedup();
    if bounds.len() < 2 {
        return Vec::new();
    }
    let mut sorted: Vec<ScoredCapture> =
        captures.iter().copied().filter(|c| c.end_byte > c.start_byte).collect();
    sorted.sort_unstable_by_key(|c| (c.start_byte, c.end_byte));
    let (mut out, mut active, mut cursor) = (Vec::<HighlightSpan>::with_capacity(sorted.len()), Vec::<ScoredCapture>::new(), 0usize);
    for pair in bounds.windows(2) {
        let (s, e) = (pair[0], pair[1]);
        if e <= s {
            continue;
        }
        active.retain(|c| c.end_byte > s);
        while cursor < sorted.len() && sorted[cursor].start_byte <= s {
            if sorted[cursor].end_byte > s {
                active.push(sorted[cursor]);
            }
            cursor += 1;
        }
        let Some(winner) = active.iter().copied().max_by_key(|c| {
            (c.specificity, c.pattern_index, u32::MAX - c.end_byte.saturating_sub(c.start_byte))
        }) else {
            continue;
        };
        if let Some(last) = out.last_mut()
            && last.token_kind == winner.token_kind
            && last.end_byte == s
        {
            last.end_byte = e;
        } else {
            out.push(HighlightSpan::new(s, e, winner.token_kind, 0));
        }
    }
    out
}

/// Overlays higher-priority injected-language spans onto base spans without overlap.
#[must_use]
pub fn overlay_injected_spans(
    base: &[HighlightSpan],
    injected: &[HighlightSpan],
    region_start: u32,
    region_end: u32,
) -> Vec<HighlightSpan> {
    if injected.is_empty() || region_end <= region_start {
        return base.to_vec();
    }
    let mut out = Vec::with_capacity(base.len() + injected.len());
    for &b in base {
        if b.end_byte <= region_start || b.start_byte >= region_end {
            out.push(b);
            continue;
        }
        if b.start_byte < region_start {
            out.push(HighlightSpan::new(b.start_byte, region_start, b.token_kind, b.flags));
        }
        if b.end_byte > region_end {
            out.push(HighlightSpan::new(region_end, b.end_byte, b.token_kind, b.flags));
        }
    }
    out.extend_from_slice(injected);
    out.sort_unstable_by_key(|s| (s.start_byte, s.end_byte));
    out
}

/// Normalizes common fenced-code / injection language aliases to canonical grammar IDs.
#[must_use]
pub fn canonical_injection_lang(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "rs" | "rust" => Some("rust"),
        "toml" => Some("toml"),
        "json" | "jsonc" | "json5" => Some("json"),
        "md" | "markdown" => Some("markdown"),
        "ts" | "tsx" | "typescript" | "js" | "jsx" | "javascript" => Some("typescript"),
        "py" | "python" | "python3" => Some("python"),
        "c" | "h" => Some("c"),
        "sh" | "bash" | "shell" | "zsh" => Some("bash"),
        "yml" | "yaml" => Some("yaml"),
        "html" | "htm" | "xml" => Some("html"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatten_prefers_higher_specificity_and_later_pattern() {
        let captures = [
            ScoredCapture { start_byte: 0, end_byte: 10, pattern_index: 0, specificity: 0, token_kind: 1 },
            ScoredCapture { start_byte: 3, end_byte: 6, pattern_index: 2, specificity: 4, token_kind: 5 },
            ScoredCapture { start_byte: 0, end_byte: 3, pattern_index: 5, specificity: 4, token_kind: 2 },
        ];
        assert_eq!(
            flatten_scored_captures(&captures),
            vec![
                HighlightSpan::new(0, 3, 2, 0),
                HighlightSpan::new(3, 6, 5, 0),
                HighlightSpan::new(6, 10, 1, 0),
            ]
        );
    }

    #[test]
    fn regex_matches_common_treesitter_predicates() {
        assert!(regex_is_match("^[A-Z]", "String"));
        assert!(!regex_is_match("^[A-Z]", "foo"));
        assert!(regex_is_match("^[A-Z][A-Z\\d_]+$", "MAX_SIZE_2"));
        assert!(!regex_is_match("^[A-Z][A-Z\\d_]+$", "MaxSize"));
        assert!(regex_is_match("^on[a-z]+$", "onclick"));
        assert!(!regex_is_match("^on[a-z]+$", "class"));
        assert!(regex_is_match("^///", "/// doc"));
        assert!(regex_is_match("^(style|script)$", "style"));
    }
}
