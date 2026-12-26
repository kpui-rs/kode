// @author kongweiguang
#![deny(unsafe_code)]

//! Externalized `.scm` highlight query capture parser and theme-token slot mapping.
//!
//! Uses hierarchical dot-prefix fallback (`keyword.control.flow -> keyword.control -> keyword`)
//! and explicit specificity scoring so real semantic tokens win over catch-all `@variable` or
//! `@text` captures. Missing or malformed query files degrade gracefully to defaults.

use std::collections::BTreeMap;

use super::{
    TOKEN_ATTRIBUTE, TOKEN_COMMENT, TOKEN_FUNCTION, TOKEN_KEYWORD, TOKEN_MARKDOWN_CODE,
    TOKEN_NUMBER, TOKEN_STRING, TOKEN_TAG, TOKEN_TYPE,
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
        for raw_line in kode_core::decode_text_input(source).lines() {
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

/// Maps Tree-sitter / Zed `.scm` capture names to `TOKEN_*` slots using hierarchical fallback.
///
/// Walks dot-separated prefixes from most-specific to root (for example:
/// `keyword.control.flow -> keyword.control -> keyword`,
/// `comment.documentation -> comment.doc -> comment`,
/// `string.special.symbol -> string.special -> string`,
/// `function.method.call -> function.method -> function`).
#[must_use]
pub fn capture_to_token_kind(capture: &str) -> Option<u16> {
    let mut candidate = capture.trim().trim_start_matches('@');
    while !candidate.is_empty() {
        if let Some(slot) = exact_capture_slot(candidate) {
            return Some(slot);
        }
        match candidate.rfind('.') {
            Some(dot) => candidate = &candidate[..dot],
            None => break,
        }
    }
    None
}

/// Returns precedence weight for a capture name so specific semantic roles beat catch-alls.
#[must_use]
pub fn capture_specificity(capture: &str) -> u8 {
    let base = capture.trim().trim_start_matches('@');
    let root = base.split('.').next().unwrap_or(base);
    match base {
        "none" | "text" | "variable" | "punctuation" | "operator" => 0,
        "variable.parameter" | "variable.member" | "variable.other" => 1,
        "constant.builtin" | "variable.builtin" | "function.builtin" | "type.builtin" => 4,
        "comment.doc" | "comment.documentation" => 5,
        _ => match root {
            "comment" => 5,
            "string" | "character" | "escape" | "regexp" => 4,
            "keyword" | "boolean" | "conditional" | "repeat" | "storageclass" | "include"
            | "exception" | "preproc" => 4,
            "attribute" | "decorator" | "annotation" => 4,
            "function" | "method" | "constructor" => 3,
            "type" | "class" | "interface" | "enum" | "namespace" | "module" | "label" => 3,
            "constant" => 4,
            "number" | "float" | "tag" | "property" | "field" => 3,
            "code" | "markup" | "title" | "embedded" | "link_uri" | "link_text" => 2,
            _ => 1,
        },
    }
}

fn exact_capture_slot(name: &str) -> Option<u16> {
    match name {
        // Comments and doc comments.
        "comment" | "comment.doc" | "comment.documentation" | "comment.line" | "comment.block"
        | "spell" => Some(TOKEN_COMMENT),
        // Keywords, modifiers, booleans, and preprocessor directives.
        "keyword" | "keyword.control" | "keyword.function" | "keyword.modifier"
        | "keyword.operator" | "keyword.return" | "keyword.storage" | "keyword.directive"
        | "keyword.import" | "keyword.type" | "keyword.coroutine" | "keyword.exception"
        | "boolean" | "conditional" | "repeat" | "storageclass" | "include" | "exception"
        | "preproc" | "constant.builtin" | "variable.builtin" | "lifetime" => Some(TOKEN_KEYWORD),
        // Strings, escapes, characters, and regexes.
        "string" | "string.special" | "string.escape" | "string.regex" | "string.quoted"
        | "string.documentation" | "character" | "escape" | "regexp" | "link_uri" => {
            Some(TOKEN_STRING)
        }
        // Numbers and named constants.
        "number" | "number.float" | "number.integer" | "float" | "constant"
        | "constant.numeric" | "constant.character" | "enum" | "variant" => Some(TOKEN_NUMBER),
        // Types, constructors, namespaces, and labels.
        "type" | "type.builtin" | "type.parameter" | "type.qualifier" | "constructor"
        | "class" | "interface" | "namespace" | "module" | "label" | "constant.macro" => {
            Some(TOKEN_TYPE)
        }
        // Functions, methods, and macros.
        "function" | "function.method" | "function.call" | "function.builtin"
        | "function.macro" | "method" | "function.special" => Some(TOKEN_FUNCTION),
        // Attributes, decorators, and annotations.
        "attribute" | "attribute.builtin" | "decorator" | "annotation" => Some(TOKEN_ATTRIBUTE),
        // Tags, properties, and markup keys.
        "tag" | "tag.doctype" | "property" | "property.builtin" | "field" | "link_text" => {
            Some(TOKEN_TAG)
        }
        // Markdown headings, inline code, and embedded regions.
        "code" | "markup" | "markup.raw" | "markup.inline" | "markup.heading" | "title"
        | "title.markup" | "text.literal" | "text.title" | "text.uri" | "embedded"
        | "emphasis" | "emphasis.strong" => Some(TOKEN_MARKDOWN_CODE),
        // Neutral catch-alls stay Body color so they never mask specific roles.
        "text" | "variable" | "variable.parameter" | "punctuation" | "operator" | "none" => None,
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
        assert_eq!(table.token_for_capture("comment.documentation"), Some(TOKEN_COMMENT));
        assert_eq!(table.token_for_capture("keyword.control.flow"), Some(TOKEN_KEYWORD));
        assert_eq!(table.token_for_capture("string.special.symbol"), Some(TOKEN_STRING));
        assert_eq!(table.token_for_capture("function.macro"), Some(TOKEN_FUNCTION));
        assert_eq!(table.token_for_capture("function.method.call"), Some(TOKEN_FUNCTION));
        assert_eq!(table.token_for_capture("attribute.builtin"), Some(TOKEN_ATTRIBUTE));
        assert_eq!(table.token_for_capture("@keyword"), Some(TOKEN_KEYWORD));
        assert_eq!(table.keywords(), &["fn", "let", "match"]);
        assert_eq!(table.token_for_capture("variable"), None);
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

    #[test]
    fn parse_scm_matches_with_and_without_utf8_bom() {
        let raw = "[\"fn\" \"let\"] @keyword\n(string_literal) @string\n";
        let plain = HighlightQueryTable::parse_scm(raw);
        let with_bom = HighlightQueryTable::parse_scm(&format!("\u{feff}{raw}"));
        assert_eq!(plain.keywords(), with_bom.keywords());
        assert_eq!(plain.captures(), with_bom.captures());
        assert!(with_bom.keywords().contains(&"fn".to_owned()));
    }
}
