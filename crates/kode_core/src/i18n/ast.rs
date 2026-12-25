// @author kongweiguang
#![deny(unsafe_code)]

//! AST types and error reporting for parsed Project Fluent (`.ftl`) catalogs.

use core::fmt;
use std::collections::{BTreeMap, BTreeSet};

/// A parsed Fluent resource keyed by message identifier and term identifier.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedCatalog {
    messages: BTreeMap<String, MessagePattern>,
    terms: BTreeMap<String, MessagePattern>,
}

impl ParsedCatalog {
    /// Creates an empty catalog.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            messages: BTreeMap::new(),
            terms: BTreeMap::new(),
        }
    }

    /// Inserts or replaces a single message definition.
    pub fn insert(&mut self, key: String, pattern: MessagePattern) {
        self.messages.insert(key, pattern);
    }

    /// Inserts or replaces a Fluent term definition (stored without leading `-`).
    pub fn insert_term(&mut self, name: String, pattern: MessagePattern) {
        self.terms.insert(name, pattern);
    }

    /// Merges all messages and terms from `other`, overriding colliding keys.
    pub fn merge_from(&mut self, other: &Self) {
        for (key, pattern) in &other.messages {
            self.messages.insert(key.clone(), pattern.clone());
        }
        for (name, pattern) in &other.terms {
            self.terms.insert(name.clone(), pattern.clone());
        }
    }

    /// Looks up a parsed message pattern by key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&MessagePattern> {
        self.messages.get(key)
    }

    /// Looks up a parsed term pattern by name (without leading `-`).
    #[must_use]
    pub fn get_term(&self, name: &str) -> Option<&MessagePattern> {
        self.terms.get(name)
    }

    /// Iterates over all term names (without leading `-`) in sorted order.
    pub fn term_keys(&self) -> impl Iterator<Item = &str> {
        self.terms.keys().map(String::as_str)
    }

    /// Iterates over all message keys in deterministic sorted order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.messages.keys().map(String::as_str)
    }

    /// Iterates over all `(key, pattern)` entries in deterministic sorted order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &MessagePattern)> {
        self.messages.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Returns the number of stored messages.
    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Returns `true` when the catalog has no messages.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }
}

/// Sequence of text spans and placeables forming one Fluent message value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MessagePattern {
    parts: Vec<PatternPart>,
}

impl MessagePattern {
    /// Constructs a pattern from parsed parts.
    #[must_use]
    pub const fn new(parts: Vec<PatternPart>) -> Self {
        Self { parts }
    }

    /// Returns the ordered sequence of pattern parts.
    #[must_use]
    pub fn parts(&self) -> &[PatternPart] {
        &self.parts
    }

    /// Collects every referenced `$variable` name, including select discriminants.
    pub fn collect_params(&self, out: &mut BTreeSet<String>) {
        for part in &self.parts {
            match part {
                PatternPart::Var(name) => {
                    out.insert(name.clone());
                }
                PatternPart::Select { var, variants } => {
                    out.insert(var.clone());
                    for variant in variants {
                        variant.pattern.collect_params(out);
                    }
                }
                PatternPart::Text(_)
                | PatternPart::MessageRef(_)
                | PatternPart::TermRef(_) => {}
            }
        }
    }

    /// Collects every referenced message identifier `{ other-key }`.
    pub fn collect_message_refs(&self, out: &mut BTreeSet<String>) {
        for part in &self.parts {
            match part {
                PatternPart::MessageRef(id) => {
                    out.insert(id.clone());
                }
                PatternPart::Select { variants, .. } => {
                    for variant in variants {
                        variant.pattern.collect_message_refs(out);
                    }
                }
                PatternPart::Text(_) | PatternPart::Var(_) | PatternPart::TermRef(_) => {}
            }
        }
    }

    /// Collects every referenced term identifier `{ -term }` (stored without leading `-`).
    pub fn collect_term_refs(&self, out: &mut BTreeSet<String>) {
        for part in &self.parts {
            match part {
                PatternPart::TermRef(id) => {
                    out.insert(id.clone());
                }
                PatternPart::Select { variants, .. } => {
                    for variant in variants {
                        variant.pattern.collect_term_refs(out);
                    }
                }
                PatternPart::Text(_) | PatternPart::Var(_) | PatternPart::MessageRef(_) => {}
            }
        }
    }
}

/// Individual span or expression inside a `MessagePattern`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatternPart {
    /// Literal text with escapes resolved.
    Text(String),
    /// Named variable interpolation `{ $name }`.
    Var(String),
    /// Reference to another message `{ other-key }`.
    MessageRef(String),
    /// Reference to a Fluent term `{ -term }` (name stored without leading `-`).
    TermRef(String),
    /// Selector expression `{ $var -> [k] ... *[default] ... }`.
    Select {
        /// Discriminant variable name (without leading `$`).
        var: String,
        /// Ordered selector arms, guaranteed to have exactly one default arm.
        variants: Vec<SelectVariant>,
    },
}

/// One branch of a Fluent select expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectVariant {
    /// Variant selector key (numeric string, CLDR keyword, or string literal).
    pub key: String,
    /// `true` when marked with `*` as the default fallback arm.
    pub is_default: bool,
    /// Pattern evaluated when this branch matches.
    pub pattern: MessagePattern,
}

/// Structured parse error carrying a 1-based line number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FtlParseError {
    /// 1-based source line where parsing failed.
    pub line: usize,
    /// Concise human-readable diagnostic message.
    pub message: String,
}

impl FtlParseError {
    /// Creates a parse error anchored to a 1-based line number.
    pub(super) fn new(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for FtlParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ftl parse error at line {}: {}", self.line, self.message)
    }
}

impl core::error::Error for FtlParseError {}
