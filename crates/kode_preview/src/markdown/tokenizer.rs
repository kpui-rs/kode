// @author kongweiguang

//! Shared syntax-provider contract with a no-color fallback implementation.

use core::ops::Range;

/// Highlight category associated with one source span.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeSpanKind {
    /// Keyword or language literal.
    Keyword,
    /// Identifier or type-like name.
    Identifier,
    /// Numeric literal.
    Number,
    /// String literal.
    String,
    /// Comment text.
    Comment,
    /// Punctuation or operator.
    Punctuation,
}

/// UTF-8 byte range and category for one fenced-code token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeSpan {
    /// Highlighted source bytes, always on UTF-8 boundaries.
    pub range: Range<usize>,
    /// Semantic token category.
    pub kind: CodeSpanKind,
}

/// Open syntax injection point shared with editor token providers.
pub trait PreviewSyntaxProvider: core::fmt::Debug + Send + Sync {
    /// Returns line-relative token spans for one code line and language tag.
    fn tokenize_line(&self, language: &str, line: &str) -> Vec<CodeSpan>;
}

/// Compatibility marker for the original preview tokenizer export.
pub trait PreviewCodeTokenizer: PreviewSyntaxProvider {}

impl<T: PreviewSyntaxProvider + ?Sized> PreviewCodeTokenizer for T {}

/// Default syntax provider that leaves code text plain and unmodified.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlainSyntaxProvider;

/// Compatibility name for the plain preview syntax fallback.
pub type SimpleCodeTokenizer = PlainSyntaxProvider;

impl PreviewSyntaxProvider for PlainSyntaxProvider {
    /// Returns no spans so Markdown rendering escapes the source as plain code.
    fn tokenize_line(&self, _language: &str, _line: &str) -> Vec<CodeSpan> {
        Vec::new()
    }
}
