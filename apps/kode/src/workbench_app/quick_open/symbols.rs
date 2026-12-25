// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-regex outline symbol types, extraction driver, and fuzzy filtering.

use std::cmp::Ordering;

use kpui::render::IconSource;

use crate::icons::KodeIcon;

use super::fuzzy_text::fuzzy_match_text;
use super::symbol_parsers::{parse_code_line, parse_markdown_line, strip_line_comments};

/// Coarse structural kind for an extracted outline symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SymbolKind {
    Function,
    Struct,
    Enum,
    Trait,
    Impl,
    Module,
    Const,
    Type,
    Class,
    Interface,
    Method,
    Heading,
}

impl SymbolKind {
    /// Returns a compact badge label displayed beside each symbol row.
    #[must_use]
    pub(crate) fn badge(self) -> String {
        match self {
            Self::Function => "fn".to_owned(),
            Self::Struct => "struct".to_owned(),
            Self::Enum => "enum".to_owned(),
            Self::Trait => "trait".to_owned(),
            Self::Impl => "impl".to_owned(),
            Self::Module => "mod".to_owned(),
            Self::Const => "const".to_owned(),
            Self::Type => "type".to_owned(),
            Self::Class => "class".to_owned(),
            Self::Interface => "iface".to_owned(),
            Self::Method => "method".to_owned(),
            Self::Heading => crate::workbench_app::i18n::tr("cmd-qo-symbol-heading"),
        }
    }

    /// Maps each symbol kind to an open content-addressed `KodeIcon` source.
    #[must_use]
    pub(crate) const fn icon_source(self) -> IconSource {
        match self {
            Self::Function | Self::Method => KodeIcon::Code.source(),
            Self::Struct | Self::Class | Self::Interface | Self::Trait => KodeIcon::Tag.source(),
            Self::Enum | Self::Type | Self::Const => KodeIcon::Outline.source(),
            Self::Impl => KodeIcon::Sliders.source(),
            Self::Module => KodeIcon::Folder.source(),
            Self::Heading => KodeIcon::File.source(),
        }
    }
}

/// Source language recognized by file extension for zero-regex symbol scanning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SymbolLanguage {
    Rust,
    JavaScript,
    TypeScript,
    Python,
    Java,
    Kotlin,
    Go,
    C,
    Cpp,
    Markdown,
    Unknown,
}

impl SymbolLanguage {
    /// Determines the outline parser from a file path extension.
    #[must_use]
    pub(crate) fn from_path(path: &str) -> Self {
        let ext = path
            .rsplit('.')
            .next()
            .filter(|_| path.contains('.'))
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "rs" => Self::Rust,
            "js" | "mjs" | "cjs" | "jsx" => Self::JavaScript,
            "ts" | "mts" | "cts" | "tsx" => Self::TypeScript,
            "py" | "pyi" => Self::Python,
            "java" => Self::Java,
            "kt" | "kts" => Self::Kotlin,
            "go" => Self::Go,
            "c" | "h" => Self::C,
            "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => Self::Cpp,
            "md" | "markdown" | "mdx" => Self::Markdown,
            _ => Self::Unknown,
        }
    }
}

/// One extracted outline symbol with 1-based line and byte-accurate 1-based column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutlineSymbol {
    pub(crate) name: String,
    pub(crate) kind: SymbolKind,
    /// 1-based source line number.
    pub(crate) line: u64,
    /// 1-based UTF-8 byte column of the symbol identifier inside its line.
    pub(crate) col: u64,
    /// Absolute UTF-8 byte offset of the symbol identifier within the source document.
    pub(crate) byte_offset: usize,
    pub(crate) detail: String,
}

/// One fuzzy-ranked outline symbol with UTF-8 byte match offsets inside `symbol.name`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SymbolMatch<'a> {
    pub(crate) symbol: &'a OutlineSymbol,
    pub(crate) score: i32,
    pub(crate) match_positions: Vec<usize>,
}

/// Extracts outline symbols for `path` and `source` without using any regex engine.
#[must_use]
pub(crate) fn extract_symbols(path: &str, source: &str) -> Vec<OutlineSymbol> {
    let lang = SymbolLanguage::from_path(path);
    if lang == SymbolLanguage::Unknown || source.is_empty() {
        return Vec::new();
    }
    let mut symbols = Vec::new();
    let mut in_block_comment = false;
    let mut fence_char: Option<char> = None;
    let mut line_start_byte = 0_usize;

    for (line_idx, raw_line) in source.split('\n').enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let line_no = (line_idx + 1) as u64;
        if lang == SymbolLanguage::Markdown {
            parse_markdown_line(
                line,
                line_no,
                line_start_byte,
                &mut fence_char,
                &mut symbols,
            );
        } else {
            let trimmed_code = strip_line_comments(line, lang, &mut in_block_comment);
            if !trimmed_code.trim().is_empty() {
                parse_code_line(
                    lang,
                    trimmed_code,
                    line,
                    line_no,
                    line_start_byte,
                    &mut symbols,
                );
            }
        }
        line_start_byte = line_start_byte.saturating_add(raw_line.len() + 1);
    }
    symbols
}

/// Fuzzy filters extracted symbols by name, returning up to `limit` ranked entries.
#[must_use]
pub(crate) fn filter_symbols<'a>(
    symbols: &'a [OutlineSymbol],
    query: &str,
    limit: usize,
) -> Vec<SymbolMatch<'a>> {
    if limit == 0 {
        return Vec::new();
    }
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return symbols
            .iter()
            .take(limit)
            .map(|symbol| SymbolMatch {
                symbol,
                score: 0,
                match_positions: Vec::new(),
            })
            .collect();
    }
    let mut ranked = Vec::new();
    for (index, symbol) in symbols.iter().enumerate() {
        if let Some((score, positions)) = fuzzy_match_text(&symbol.name, trimmed) {
            ranked.push((score + 60, index, positions));
        } else if let Some((score, _)) = fuzzy_match_text(&symbol.detail, trimmed) {
            ranked.push((score, index, Vec::new()));
        }
    }
    ranked.sort_by(|left, right| match right.0.cmp(&left.0) {
        Ordering::Equal => left.1.cmp(&right.1),
        other => other,
    });
    ranked.truncate(limit);
    ranked
        .into_iter()
        .map(|(score, index, match_positions)| SymbolMatch {
            symbol: &symbols[index],
            score,
            match_positions,
        })
        .collect()
}
