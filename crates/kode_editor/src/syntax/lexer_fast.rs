// @author kongweiguang

//! Stateful syntax backends for the `kode_editor` incremental highlight cache.

mod engine;
pub(crate) mod language;

pub use language::{Language, LanguageResolution};

use crate::{HighlightSpan, LexerState, SyntaxBackend};
use engine::{
    tokenize_fragment, tokenize_markdown_inline_fragment, tokenize_markdown_line_prefix,
};

/// Low-cost lexer that keeps its language fixed for an open document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FastLexer {
    language: Language,
}

impl FastLexer {
    /// Creates a lexer for one supported language.
    #[must_use]
    pub const fn new(language: Language) -> Self {
        Self { language }
    }

    /// Selects a lexer from a file path or common special file name.
    #[must_use]
    pub fn from_path(path: &str) -> Option<Self> {
        Language::from_path(path).map(Self::new)
    }

    /// Returns the selected language.
    #[must_use]
    pub const fn language(self) -> Language {
        self.language
    }

    /// Tokenizes one bounded source fragment while preserving state across adjacent fragments.
    pub fn tokenize_fragment(
        &self,
        fragment: &str,
        state_in: LexerState,
        out: &mut Vec<HighlightSpan>,
        final_fragment: bool,
    ) -> LexerState {
        tokenize_fragment(self.language, fragment, state_in, out, final_fragment)
    }

    /// Tokenizes one line, degrading to plain text when exceeding `MAX_MINIFIED_LINE_CHARS`.
    pub fn tokenize_line_capped(
        &self,
        line: &str,
        state_in: LexerState,
        out: &mut Vec<HighlightSpan>,
    ) -> LexerState {
        if line.len() > super::MAX_MINIFIED_LINE_CHARS.saturating_mul(4)
            || line.chars().count() > super::MAX_MINIFIED_LINE_CHARS
        {
            out.clear();
            return state_in;
        }
        self.tokenize_fragment(line, state_in, out, true)
    }

    /// Tokenizes inline Markdown spans on one bounded line without block-prefix heuristics.
    pub(crate) fn tokenize_markdown_inline(line: &str, out: &mut Vec<HighlightSpan>) {
        if line.len() > super::MAX_MINIFIED_LINE_CHARS.saturating_mul(4)
            || line.chars().count() > super::MAX_MINIFIED_LINE_CHARS
        {
            out.clear();
            return;
        }
        tokenize_markdown_inline_fragment(line, out);
    }

    /// Tokenizes leading blockquote/list markers preceding an inline Markdown region.
    pub(crate) fn tokenize_markdown_prefix(
        line: &str,
        inline_col: usize,
        out: &mut Vec<HighlightSpan>,
    ) {
        if line.len() > super::MAX_MINIFIED_LINE_CHARS.saturating_mul(4)
            || line.chars().count() > super::MAX_MINIFIED_LINE_CHARS
        {
            return;
        }
        tokenize_markdown_line_prefix(line, inline_col, out);
    }
}

impl SyntaxBackend for FastLexer {
    /// Returns the stable lowercase language identifier.
    fn language_id(&self) -> &'static str {
        self.language.id()
    }

    /// Scans one complete line and resets non-multiline strings at its line boundary.
    fn tokenize_line(
        &self,
        line: &str,
        state_in: LexerState,
        out: &mut Vec<HighlightSpan>,
    ) -> LexerState {
        self.tokenize_fragment(line, state_in, out, true)
    }

    /// Scans a fragment and keeps a normal quoted string open until its final fragment.
    fn tokenize_fragment(
        &self,
        fragment: &str,
        state_in: LexerState,
        out: &mut Vec<HighlightSpan>,
        final_fragment: bool,
    ) -> LexerState {
        Self::tokenize_fragment(self, fragment, state_in, out, final_fragment)
    }
}
