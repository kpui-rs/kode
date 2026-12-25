// @author kongweiguang
#![deny(unsafe_code)]

//! Highlighting model and stateful incremental lexer strategy contract (`SyntaxBackend`) for the 240Hz virtualized code editor.
//!
//! Large documents retain only bounded syntax pages and sparse state checkpoints. Highlight offsets remain
//! line-relative `u32` values paired with 64-bit document bases so sources larger than 4 GiB stay addressable.

use kode_buffer::{ByteOffset, DocumentRevision};

mod cache;
pub mod color_literal;
pub(crate) mod lexer_fast;
pub mod oklch;
pub mod query_map;
pub mod ts_engine;
pub mod ts_loader_win32;
pub mod ts_predicates;
mod ts_regex;
pub mod ts_types;
mod source;
mod stream;
pub mod tokens;

pub use cache::{
    HighlightCache, HighlightCacheStats, SyntaxCancellation, SyntaxEdit, SyntaxMetrics,
    SyntaxProgress, SyntaxSplice, SyntaxWorkBudget,
};
pub use color_literal::{
    ColorFormat, ColorLiteral, ColorPickerState, RgbaF32, detect_color_literals, format_color,
};
pub use lexer_fast::{FastLexer, Language, LanguageResolution};
pub use query_map::{
    HighlightQueryTable, PlainFallbackEngine, PluggableSyntaxEngine, capture_to_token_kind,
    load_query_table_or_default,
};
pub use ts_engine::{FIRST_BATCH_LANGUAGES, GrammarRegistry, GrammarStatus, TreeSitterEngine};
pub use ts_loader_win32::{
    GrammarLoadError, LoadedGrammar, MAX_QUERY_RANGE_BYTES, TREE_SITTER_LANGUAGE_VERSION,
    TREE_SITTER_MIN_COMPATIBLE_LANGUAGE_VERSION, TsDocument, TsInputEdit, TsPoint,
    confine_grammar_dll_path,
};
pub use source::{SyntaxError, SyntaxSource};
pub use tokens::{
    MAX_MINIFIED_LINE_CHARS, MIN_CODE_CONTRAST, MIN_COMMENT_CONTRAST, OklchColor, RgbColor,
    SemanticTokenKind, SemanticTokenOverlay, SemanticTokenPalette, SemanticTokenSpan,
    SyntaxBaseColors, contrast_ratio, ensure_contrast, oklch_to_srgb, srgb_to_oklch,
};

/// Maximum number of physical lines processed by one incremental worker slice.
pub const MAX_LEX_LINES_PER_STEP: usize = 2_048;
/// Maximum number of bytes read for one source fragment.
pub const MAX_LINE_SLICE_BYTES: u64 = 64 * 1024;
const MAX_FRAGMENT_READ_BYTES: usize = MAX_LINE_SLICE_BYTES as usize;
/// Maximum source bytes consumed by one default worker slice.
pub const MAX_LEX_BYTES_PER_STEP: usize = 256 * 1024;
/// Maximum stored token output produced by one default worker slice.
pub const MAX_TOKEN_OUTPUT_BYTES_PER_STEP: usize = 256 * 1024;
/// Hard total byte ceiling across visible pages, recent pages, and sparse checkpoints.
pub const MAX_HIGHLIGHT_CACHE_BYTES: usize = 8 * 1024 * 1024;

/// Syntax token palette categories shared by all built-in lexers.
pub const TOKEN_KEYWORD: u16 = 1;
/// String literal token category.
pub const TOKEN_STRING: u16 = 2;
/// Comment token category.
pub const TOKEN_COMMENT: u16 = 3;
/// Numeric literal token category.
pub const TOKEN_NUMBER: u16 = 4;
/// Built-in or declared type token category.
pub const TOKEN_TYPE: u16 = 5;
/// HTML tag token category.
pub const TOKEN_TAG: u16 = 6;
/// Markdown fenced-code token category.
pub const TOKEN_MARKDOWN_CODE: u16 = 7;
/// Function or method name token category.
pub const TOKEN_FUNCTION: u16 = 8;
/// Attribute, decorator, or annotation token category.
pub const TOKEN_ATTRIBUTE: u16 = 9;

/// Line-relative syntax highlight span record (exact 12 bytes; offsets are relative to the owning `LineHighlight::line_base`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HighlightSpan {
    /// Inclusive start `UTF-8` byte offset relative to the current line start.
    pub start_byte: u32,
    /// Exclusive end `UTF-8` byte offset relative to the current line start.
    pub end_byte: u32,
    /// Token category slot mapped into the active theme's syntax palette.
    pub token_kind: u16,
    /// Additional style bitmask (e.g., italic comments, bold keywords, diagnostic underlines).
    pub flags: u16,
}

const _: () = assert!(size_of::<HighlightSpan>() == 12);

impl HighlightSpan {
    /// Constructs a line-relative syntax highlight span.
    #[must_use]
    pub const fn new(start_byte: u32, end_byte: u32, token_kind: u16, flags: u16) -> Self {
        Self {
            start_byte,
            end_byte,
            token_kind,
            flags,
        }
    }

    /// Returns `true` if the span satisfies the monotonic invariant `start_byte <= end_byte`.
    #[must_use]
    pub const fn is_valid_range(self) -> bool {
        self.start_byte <= self.end_byte
    }

    /// Returns the byte length of this span.
    #[must_use]
    pub const fn byte_len(self) -> u32 {
        self.end_byte.saturating_sub(self.start_byte)
    }

    /// Resolves the 32-bit line-relative span against the 64-bit `line_base` into a `16 GiB`-safe global document range.
    #[must_use]
    pub const fn to_document_range(
        self,
        line_base: ByteOffset,
    ) -> Option<(ByteOffset, ByteOffset)> {
        if !self.is_valid_range() {
            return None;
        }
        let Some(doc_start) = line_base.checked_add(self.start_byte as u64) else {
            return None;
        };
        let Some(doc_end) = line_base.checked_add(self.end_byte as u64) else {
            return None;
        };
        Some((doc_start, doc_end))
    }
}

/// Compact cross-line lexer automaton state token (e.g., nested block-comment depth or multiline string delimiter).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LexerState(pub u32);

impl LexerState {
    /// Standard initial lexer state at the start of line 0 (no unclosed multiline construct).
    pub const INITIAL: Self = Self(0);
}

/// Single-line syntax highlight snapshot pairing a 64-bit line base offset, entry/exit lexer states, and line-relative `HighlightSpan` records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineHighlight {
    /// 64-bit starting byte offset of this logical line in the document.
    pub line_base: ByteOffset,
    /// Document revision against which this line's highlights were produced.
    pub revision: DocumentRevision,
    /// Lexer state upon entering this line.
    pub state_in: LexerState,
    /// Lexer exit state after scanning this line (used to decide whether incremental re-highlighting converges).
    pub state_out: LexerState,
    /// Line-relative highlight spans ordered by ascending `start_byte`.
    pub spans: Vec<HighlightSpan>,
}

impl LineHighlight {
    /// Tokenizes a single line with the given `SyntaxBackend` and wraps the result in a `LineHighlight` anchored at `line_base`.
    #[must_use]
    pub fn tokenize_with<B: SyntaxBackend + ?Sized>(
        backend: &B,
        revision: DocumentRevision,
        line_base: ByteOffset,
        line: &str,
        state_in: LexerState,
    ) -> Self {
        let mut spans = Vec::new();
        let state_out = backend.tokenize_line(line, state_in, &mut spans);
        Self {
            line_base,
            revision,
            state_in,
            state_out,
            spans,
        }
    }

    /// Returns `true` if this line's exit state matches the next line's cached entry state (cross-line propagation has converged).
    #[must_use]
    pub const fn converges_into(&self, next_line_cached_state_in: LexerState) -> bool {
        self.state_out.0 == next_line_cached_state_in.0
    }
}

/// Open incremental syntax highlighting strategy contract (supports built-in zero-dependency state-machine lexers and optional external `TreeSitter` bridges).
pub trait SyntaxBackend: core::fmt::Debug + Send + Sync {
    /// Returns a stable language identifier (e.g., `"rust"`, `"toml"`, `"c"`).
    fn language_id(&self) -> &'static str;

    /// Scans a single `line` (without trailing line break) from `state_in`,
    /// writes line-relative `HighlightSpan` records into `out`, and returns the exit `LexerState`.
    fn tokenize_line(
        &self,
        line: &str,
        state_in: LexerState,
        out: &mut Vec<HighlightSpan>,
    ) -> LexerState;

    /// Scans one bounded fragment and receives whether more bytes belong to the same physical line.
    ///
    /// Existing backends inherit the whole-line behavior; built-in lexers override this hook so a
    /// large logical line can use independent 64-KiB span bases without truncating its document offset.
    fn tokenize_fragment(
        &self,
        fragment: &str,
        state_in: LexerState,
        out: &mut Vec<HighlightSpan>,
        final_fragment: bool,
    ) -> LexerState {
        let _ = final_fragment;
        self.tokenize_line(fragment, state_in, out)
    }
}

#[cfg(test)]
#[path = "syntax/tests_treesitter.rs"]
mod tests_treesitter;
#[cfg(test)]
#[path = "syntax/tests_treesitter_golden.rs"]
mod tests_treesitter_golden;

#[cfg(test)]
mod tests {
    use super::*;

    /// Resolves line-relative spans without narrowing a document offset above four GiB.
    #[test]
    fn line_relative_highlight_span_resolves_above_four_gib() {
        let base = ByteOffset(12 * 1024 * 1024 * 1024);
        let span = HighlightSpan::new(8, 24, TOKEN_KEYWORD, 0);
        assert_eq!(
            span.to_document_range(base),
            Some((ByteOffset(base.0 + 8), ByteOffset(base.0 + 24)))
        );
    }
}
