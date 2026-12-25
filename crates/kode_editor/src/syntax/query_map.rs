// @author kongweiguang
#![deny(unsafe_code)]

//! Externalized `.scm` highlight query capture parser and theme-token slot mapping.
//!
//! Keeps capture-to-theme mappings independent of the concrete parser backend (pure-Rust
//! `GrammarEngine` / `FastLexer` today, or optional `tree-sitter` backend if enabled).
//! Missing or malformed query files degrade gracefully to default built-in mappings.

use std::collections::BTreeMap;

use super::{
    TOKEN_COMMENT, TOKEN_KEYWORD, TOKEN_MARKDOWN_CODE, TOKEN_NUMBER, TOKEN_STRING, TOKEN_TAG,
    TOKEN_TYPE,
};
use crate::HighlightSpan;

/// Parsed `.scm` highlight query mapping capture names (`@keyword`) to token slots.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HighlightQueryTable {
    captures: BTreeMap<String, u16>,
    keywords: Vec<String>,
}

impl HighlightQueryTable {
    /// Parses a `.scm` highlight query document without panicking on unknown syntax.
    #[must_use]
    pub fn parse_scm(source: &str) -> Self {
        let mut captures = BTreeMap::new();
        let mut keywords = Vec::new();
        for raw_line in source.lines() {
            let line = raw_line.split(';').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[')
                && let Some(end_bracket) = line.find(']')
            {
                let inner = &line[1..end_bracket];
                for token in extract_quoted_literals(inner) {
                    if !keywords.contains(&token) {
                        keywords.push(token);
                    }
                }
            }
            for capture in extract_capture_names(line) {
                if let Some(slot) = capture_to_token_kind(&capture) {
                    captures.insert(capture, slot);
                }
            }
        }
        Self { captures, keywords }
    }

    /// Resolves a capture name (with or without leading `@`) to a `TOKEN_*` slot.
    #[must_use]
    pub fn token_for_capture(&self, capture: &str) -> Option<u16> {
        let normalized = capture.trim().trim_start_matches('@');
        self.captures
            .get(normalized)
            .copied()
            .or_else(|| capture_to_token_kind(normalized))
    }

    /// Returns all parsed capture-to-slot mappings in deterministic alphabetical order.
    #[must_use]
    pub const fn captures(&self) -> &BTreeMap<String, u16> {
        &self.captures
    }

    /// Returns literal keyword entries extracted from bracketed query groups.
    #[must_use]
    pub fn keywords(&self) -> &[String] {
        &self.keywords
    }
}

/// Maps standard Tree-sitter / `.scm` highlight capture names onto `kode_editor` token slots.
#[must_use]
pub fn capture_to_token_kind(capture: &str) -> Option<u16> {
    let base = capture.trim().trim_start_matches('@');
    let root = base.split('.').next().unwrap_or(base);
    match root {
        "comment" => Some(TOKEN_COMMENT),
        "keyword" | "boolean" | "conditional" | "repeat" | "storageclass" => Some(TOKEN_KEYWORD),
        "string" | "character" => Some(TOKEN_STRING),
        "number" | "float" | "constant" => Some(TOKEN_NUMBER),
        "type" | "constructor" | "class" | "interface" | "enum" => Some(TOKEN_TYPE),
        "tag" | "attribute" | "property" => Some(TOKEN_TAG),
        "code" | "markup" => Some(TOKEN_MARKDOWN_CODE),
        "function" | "method" => Some(TOKEN_TYPE),
        _ => None,
    }
}

fn extract_capture_names(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(idx) = rest.find('@') {
        let after = &rest[idx + 1..];
        let name: String = after
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.'))
            .collect();
        if !name.is_empty() {
            out.push(name);
            rest = &after[after.len().min(out.last().map_or(0, String::len))..];
        } else {
            rest = after;
        }
    }
    out
}

fn extract_quoted_literals(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '"' {
            continue;
        }
        let mut lit = String::new();
        for inner in chars.by_ref() {
            if inner == '"' {
                break;
            }
            lit.push(inner);
        }
        if !lit.is_empty() {
            out.push(lit);
        }
    }
    out
}

/// Backend-agnostic syntax engine boundary allowing `GrammarEngine`, `FastLexer`,
/// or an optional `tree-sitter` backend to plug in with identical span output.
pub trait PluggableSyntaxEngine: Send + Sync {
    /// Human-readable backend identifier (e.g. `"grammar-engine"`, `"tree-sitter"`).
    fn backend_name(&self) -> &'static str;

    /// Tokenizes one logical line using an optional externalized `.scm` query table.
    ///
    /// Returns line-relative `HighlightSpan`s (`u32` byte offsets) so sources above `4 GiB`
    /// remain safely addressable.
    fn highlight_line(
        &self,
        language_id: &str,
        line: &str,
        queries: Option<&HighlightQueryTable>,
    ) -> Vec<HighlightSpan>;
}

/// Default graceful fallback engine returning plain unhighlighted spans when no backend
/// matches or an external `.scm` query file is missing.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlainFallbackEngine;

impl PluggableSyntaxEngine for PlainFallbackEngine {
    fn backend_name(&self) -> &'static str {
        "plain-fallback"
    }

    fn highlight_line(
        &self,
        _language_id: &str,
        _line: &str,
        _queries: Option<&HighlightQueryTable>,
    ) -> Vec<HighlightSpan> {
        Vec::new()
    }
}

/// Loads one `.scm` query from disk when present, degrading gracefully to `HighlightQueryTable::default()`.
#[must_use]
pub fn load_query_table_or_default(path: &std::path::Path) -> HighlightQueryTable {
    std::fs::read_to_string(path)
        .map(|src| HighlightQueryTable::parse_scm(&src))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms standard `.scm` queries extract both capture slots and literal keywords cleanly.
    #[test]
    fn parses_scm_captures_and_keywords_deterministically() {
        let scm = r#"
            ; sample query
            (line_comment) @comment
            (function_item name: (identifier) @function)
            (macro_invocation macro: (identifier) @function.macro)
            ["fn" "let" "match"] @keyword
        "#;
        let table = HighlightQueryTable::parse_scm(scm);
        assert_eq!(table.token_for_capture("@comment"), Some(TOKEN_COMMENT));
        assert_eq!(table.token_for_capture("function.macro"), Some(TOKEN_TYPE));
        assert_eq!(table.token_for_capture("@keyword"), Some(TOKEN_KEYWORD));
        assert_eq!(table.keywords(), &["fn", "let", "match"]);
        assert_eq!(table.token_for_capture("unknown_custom"), None);
    }

    /// Confirms missing or empty query documents degrade gracefully with zero panic.
    #[test]
    fn empty_or_comment_only_query_degrades_gracefully() {
        let table = HighlightQueryTable::parse_scm("; only comments\n   \n");
        assert!(table.captures().is_empty());
        assert!(table.keywords().is_empty());
        assert_eq!(table.token_for_capture("@string"), Some(TOKEN_STRING));
        let missing = load_query_table_or_default(std::path::Path::new("nonexistent-highlights.scm"));
        assert!(missing.captures().is_empty());
        assert!(PlainFallbackEngine.highlight_line("rust", "fn main() {}", Some(&missing)).is_empty());
    }
}
