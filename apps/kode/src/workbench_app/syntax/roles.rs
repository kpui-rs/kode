// @author kongweiguang

//! Syntax token to visual color-role mapping shared by the fallback lexer and Tree-sitter.
//!
//! Design constraints:
//! - Plain identifiers, fields, parameters, punctuation, and annotations stay body-colored.
//! - Function calls stay body-colored; only keyword-led declarations receive the function role.
//! - Tree-sitter captures conflate calls/declarations and use uppercase heuristics for types and
//!   constants, so those heuristic spans are dropped instead of coloring arbitrary identifiers.
//! - Markdown headings use bold teal accent, links use accent blue, fenced/inline code use warm
//!   string ink, bold/italic preserve their weight/slant, and quotes/lists/rules stay distinct.

use kode_editor::{
    FastLexer, HighlightSpan, Language, LexerState, TOKEN_ATTRIBUTE, TOKEN_COMMENT, TOKEN_FUNCTION,
    TOKEN_KEYWORD, TOKEN_MARKDOWN_CODE, TOKEN_NUMBER, TOKEN_STRING, TOKEN_TAG, TOKEN_TYPE,
};

use crate::workbench_app::model::SyntaxKind;

/// Semantic range before grapheme normalization; lower priority values win on overlap.
#[derive(Clone, Copy)]
pub(in crate::workbench_app::syntax) struct SemanticSpan {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) priority: u8,
    pub(super) kind: SyntaxKind,
}

/// Line-level classification shared by every token on the same physical source line.
struct LineContext<'a> {
    language: Option<Language>,
    from_treesitter: bool,
    markdown_heading: bool,
    builtin_types: &'a [(usize, usize)],
}

/// Maps raw lexer or Tree-sitter tokens onto restrained visual color roles.
pub(super) fn role_spans(
    text: &str,
    highlights: &[HighlightSpan],
    language: Option<Language>,
    from_treesitter: bool,
) -> Vec<SemanticSpan> {
    let markdown = language == Some(Language::Markdown);
    let trimmed = text.trim_start();
    let builtin_types = if from_treesitter {
        builtin_type_ranges(text, language)
    } else {
        Vec::new()
    };
    let context = LineContext {
        language,
        from_treesitter,
        markdown_heading: markdown && from_treesitter && trimmed.starts_with('#'),
        builtin_types: &builtin_types,
    };

    let mut spans = Vec::new();
    for span in highlights {
        let Ok(start) = usize::try_from(span.start_byte) else {
            continue;
        };
        let Ok(end) = usize::try_from(span.end_byte) else {
            continue;
        };
        if start >= end || end > text.len() {
            continue;
        }
        let token_text = &text[start..end];
        let kind = map_token(span.token_kind, token_text, start, end, &context);
        if let Some(kind) = kind {
            spans.push(SemanticSpan {
                start,
                end,
                priority: 1,
                kind,
            });
        }
    }

    if !markdown && language.is_some() {
        spans.extend(function_declarations(text, language));
    }
    spans
}

/// Resolves one raw token into its restrained role, skipping spans that should stay body ink.
fn map_token(
    token_kind: u16,
    token_text: &str,
    start: usize,
    end: usize,
    context: &LineContext<'_>,
) -> Option<SyntaxKind> {
    if context.language == Some(Language::Markdown) {
        return match token_kind {
            TOKEN_FUNCTION => Some(SyntaxKind::MarkdownCode),
            TOKEN_MARKDOWN_CODE | TOKEN_STRING => Some(SyntaxKind::String),
            TOKEN_ATTRIBUTE => Some(SyntaxKind::Attribute),
            TOKEN_KEYWORD if context.markdown_heading => Some(SyntaxKind::MarkdownCode),
            TOKEN_KEYWORD => Some(SyntaxKind::Keyword),
            TOKEN_COMMENT => Some(SyntaxKind::Comment),
            TOKEN_TYPE => Some(SyntaxKind::Type),
            TOKEN_NUMBER => Some(SyntaxKind::Number),
            TOKEN_TAG => Some(SyntaxKind::Tag),
            _ => None,
        };
    }
    match token_kind {
        TOKEN_COMMENT => Some(SyntaxKind::Comment),
        TOKEN_KEYWORD => Some(SyntaxKind::Keyword),
        TOKEN_STRING => Some(SyntaxKind::String),
        TOKEN_NUMBER => {
            // Tree-sitter tags ALL_CAPS identifiers as `@constant` -> number; keep numbers only.
            if context.from_treesitter && is_identifier_shaped(token_text) {
                None
            } else {
                Some(SyntaxKind::Number)
            }
        }
        TOKEN_TYPE => {
            // Neutralize Tree-sitter uppercase captures such as `@constructor "^[A-Z]"`.
            if context.from_treesitter
                && is_uppercase_identifier(token_text)
                && !context.builtin_types.contains(&(start, end))
            {
                None
            } else {
                Some(SyntaxKind::Type)
            }
        }
        TOKEN_TAG => Some(SyntaxKind::Tag),
        // Annotations stay body-colored; function calls/declarations are resolved below.
        TOKEN_ATTRIBUTE | TOKEN_FUNCTION => None,
        _ => None,
    }
}

/// Collects built-in type ranges from the fallback lexer as a non-casing type whitelist.
fn builtin_type_ranges(text: &str, language: Option<Language>) -> Vec<(usize, usize)> {
    let Some(language) = language else {
        return Vec::new();
    };
    let mut raw = Vec::new();
    let _ = FastLexer::new(language).tokenize_line_capped(text, LexerState::INITIAL, &mut raw);
    raw.iter()
        .filter(|span| span.token_kind == TOKEN_TYPE)
        .filter_map(|span| {
            Some((
                usize::try_from(span.start_byte).ok()?,
                usize::try_from(span.end_byte).ok()?,
            ))
        })
        .collect()
}

/// Adds only keyword-led function declarations (for example `fn name` / `def name`).
fn function_declarations(text: &str, language: Option<Language>) -> Vec<SemanticSpan> {
    let Some(language) = language else {
        return Vec::new();
    };
    let keywords = declaration_keywords(language);
    if keywords.is_empty() {
        return Vec::new();
    }
    let words = identifier_words(text);
    words
        .windows(2)
        .filter(|pair| keywords.contains(&pair[0].2))
        .map(|pair| SemanticSpan {
            start: pair[1].0,
            end: pair[1].1,
            priority: 2,
            kind: SyntaxKind::Function,
        })
        .collect()
}

/// Returns declaration-introducing keywords for languages whose syntax is unambiguous.
fn declaration_keywords(language: Language) -> &'static [&'static str] {
    match language {
        Language::Rust | Language::Wgsl | Language::Zig => &["fn"],
        Language::Go | Language::Swift => &["func"],
        Language::JavaScript | Language::TypeScript | Language::Jsx | Language::Tsx => {
            &["function"]
        }
        Language::Php => &["function", "fn"],
        Language::Lua | Language::Shell | Language::PowerShell => &["function"],
        Language::Python | Language::Ruby => &["def"],
        Language::Kotlin => &["fun"],
        _ => &[],
    }
}

/// Collects UTF-8 identifier ranges without allocating each word.
fn identifier_words(text: &str) -> Vec<(usize, usize, &str)> {
    let mut words = Vec::new();
    let mut start = None;
    for (index, character) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        if character == '_' || character.is_alphanumeric() {
            if start.is_none() {
                start = Some(index);
            }
        } else if let Some(word_start) = start.take()
            && let Some(word) = text.get(word_start..index)
        {
            words.push((word_start, index, word));
        }
    }
    words
}

/// Returns whether `text` is an identifier-like token (letters, digits, underscores).
fn is_identifier_shaped(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first == '_' || first.is_alphabetic()) {
        return false;
    }
    chars.all(|ch| ch == '_' || ch.is_alphanumeric())
}

/// Returns whether `text` is an identifier beginning with an uppercase letter.
fn is_uppercase_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_uppercase() {
        return false;
    }
    chars.all(|ch| ch == '_' || ch.is_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::model::SyntaxSpanView;
    use kode_editor::{HighlightSpan, LexerState};

    /// Returns the syntax kind covering a byte range inside the projected spans.
    fn kind_at(spans: &[SyntaxSpanView], start: usize, end: usize) -> Option<SyntaxKind> {
        spans
            .iter()
            .find(|span| span.start_byte as usize <= start && span.end_byte as usize >= end)
            .map(|span| span.kind)
    }

    #[test]
    fn function_calls_and_plain_identifiers_stay_body_while_declarations_color() {
        let mut state = LexerState::INITIAL;
        let text = "fn greet(name: String) { greet(); }";
        let spans = super::super::syntax_line("main.rs", text, &mut state)
            .unwrap_or_else(|error| panic!("rust spans failed: {error}"));
        let first = text.find("greet").unwrap_or(0);
        let call = text.rfind("greet").unwrap_or(0);
        assert_eq!(
            kind_at(&spans, first, first + 5),
            Some(SyntaxKind::Function),
            "declaration should use function color: {spans:?}"
        );
        assert_eq!(
            kind_at(&spans, call, call + 5),
            Some(SyntaxKind::Body),
            "call must stay body-colored without call/declaration syntax data: {spans:?}"
        );
        let name = text.find("name").unwrap_or(0);
        let string_ty = text.find("String").unwrap_or(0);
        assert_eq!(kind_at(&spans, name, name + 4), Some(SyntaxKind::Body));
        assert_eq!(
            kind_at(&spans, string_ty, string_ty + 6),
            Some(SyntaxKind::Type)
        );

        let upper = "let MyThing = 1;";
        let upper_spans = super::super::syntax_line("main.rs", upper, &mut state)
            .unwrap_or_else(|error| panic!("uppercase spans failed: {error}"));
        let my_start = upper.find("MyThing").unwrap_or(0);
        assert_eq!(
            kind_at(&upper_spans, my_start, my_start + 7),
            Some(SyntaxKind::Body),
            "uppercase casing alone must never produce a type color: {upper_spans:?}"
        );
        let field = "value.count = 1;";
        let field_spans = super::super::syntax_line("main.rs", field, &mut state)
            .unwrap_or_else(|error| panic!("field spans failed: {error}"));
        let count = field.find("count").unwrap_or(0);
        assert_eq!(
            kind_at(&field_spans, count, count + 5),
            Some(SyntaxKind::Body)
        );
    }

    #[test]
    fn markdown_headings_and_links_use_heading_and_link_roles() {
        let mut state = LexerState::INITIAL;
        for heading in ["# Title", "## Subtitle", "### Section"] {
            let spans = super::super::syntax_line("README.md", heading, &mut state)
                .unwrap_or_else(|error| panic!("heading spans failed: {error}"));
            assert!(
                spans
                    .iter()
                    .any(|span| span.kind == SyntaxKind::MarkdownCode),
                "heading should use MarkdownCode role: {spans:?}"
            );
            assert!(
                !spans.iter().any(|span| span.kind == SyntaxKind::Keyword),
                "headings must no longer share keyword pink: {spans:?}"
            );
        }
        let link =
            super::super::syntax_line("README.md", "[Docs](https://example.com)", &mut state)
                .unwrap_or_else(|error| panic!("link spans failed: {error}"));
        assert!(
            link.iter().any(|span| span.kind == SyntaxKind::Attribute),
            "markdown link should map to accent link role: {link:?}"
        );
        let mid_line = super::super::syntax_line(
            "README.md",
            "See [Docs](https://example.com) and `code` with **bold** and *italic*",
            &mut state,
        )
        .unwrap_or_else(|error| panic!("mid-line spans failed: {error}"));
        for expected in [
            SyntaxKind::Attribute,
            SyntaxKind::String,
            SyntaxKind::Keyword,
            SyntaxKind::Comment,
        ] {
            assert!(
                mid_line.iter().any(|span| span.kind == expected),
                "missing markdown role {expected:?} in {mid_line:?}"
            );
        }
        let fence = super::super::syntax_line("README.md", "```rust", &mut state)
            .unwrap_or_else(|error| panic!("fence spans failed: {error}"));
        assert!(
            fence.iter().any(|span| span.kind == SyntaxKind::String),
            "fenced code delimiter must highlight as code, not drop to body: {fence:?}"
        );
        let fenced_comment =
            super::super::syntax_line("README.md", "# bash comment inside fence", &mut state)
                .unwrap_or_else(|error| panic!("fenced body spans failed: {error}"));
        assert!(
            fenced_comment
                .iter()
                .all(|span| span.kind == SyntaxKind::String),
            "comment inside fenced code must stay code, not turn into heading: {fenced_comment:?}"
        );
        let _ = super::super::syntax_line("README.md", "```", &mut state);
        let list_line = super::super::syntax_line("README.md", "- item one", &mut state)
            .unwrap_or_else(|error| panic!("list spans failed: {error}"));
        assert!(list_line.iter().any(|span| span.kind == SyntaxKind::Number));
        let quote_line = super::super::syntax_line("README.md", "> quoted text", &mut state)
            .unwrap_or_else(|error| panic!("quote spans failed: {error}"));
        assert!(quote_line.iter().any(|span| span.kind == SyntaxKind::Type));
        let hr_line = super::super::syntax_line("README.md", "---", &mut state)
            .unwrap_or_else(|error| panic!("hr spans failed: {error}"));
        assert!(hr_line.iter().any(|span| span.kind == SyntaxKind::Tag));
    }

    #[test]
    fn tree_sitter_heuristics_never_color_uppercase_types_or_calls() {
        let text = "let MyThing = 1; greet(); #[demo]";
        let highlights = [
            HighlightSpan::new(4, 11, TOKEN_TYPE, 0),
            HighlightSpan::new(15, 16, TOKEN_NUMBER, 0),
            HighlightSpan::new(22, 27, TOKEN_FUNCTION, 0),
            HighlightSpan::new(30, 36, TOKEN_ATTRIBUTE, 0),
        ];
        let spans = role_spans(text, &highlights, Some(Language::Rust), true);
        assert!(!spans.iter().any(|s| s.kind == SyntaxKind::Type));
        assert!(!spans.iter().any(|s| s.kind == SyntaxKind::Function));
        assert!(!spans.iter().any(|s| s.kind == SyntaxKind::Attribute));
        assert!(spans.iter().any(|s| s.kind == SyntaxKind::Number));

        let builtin = "let s: String = 1;";
        let builtin_spans = role_spans(
            builtin,
            &[HighlightSpan::new(7, 13, TOKEN_TYPE, 0)],
            Some(Language::Rust),
            true,
        );
        assert!(builtin_spans.iter().any(|s| s.kind == SyntaxKind::Type));
    }

    #[test]
    fn markdown_bold_inline_code_emits_sorted_non_overlapping_spans() {
        let samples = [
            "1. **第一战役 (`Wave 0` 准备阶段)**",
            "> 3. **第二战役（`Wave 15 ~ Wave 18`，`M4`，含三轮）**",
            "在大规模并行派发 `Wave 1..Wave 19`（`WP-01..WP-32`）前",
        ];
        for line in samples {
            let mut state = LexerState::INITIAL;
            let spans = super::super::syntax_line("00-IMPLEMENTATION-PLAN.md", line, &mut state)
                .unwrap_or_else(|error| panic!("markdown spans failed: {error}"));
            let mut prev_end = 0_u32;
            for span in &spans {
                assert!(
                    span.start_byte >= prev_end && span.end_byte > span.start_byte,
                    "overlapping or unsorted spans in {line:?}: {spans:?}"
                );
                assert!(span.end_byte as usize <= line.len());
                prev_end = span.end_byte;
            }
            let bounds = kpui::types::text_span::compute_grapheme_boundaries(line);
            let mapped: Vec<kpui::prelude::TextPaintSpan> = spans
                .iter()
                .map(|s| {
                    kpui::prelude::TextPaintSpan::new(
                        s.start_byte,
                        s.end_byte,
                        kpui::prelude::StyleId(1),
                    )
                })
                .collect();
            assert!(
                kpui::prelude::validate_text_paint_spans(line, &mapped, &bounds).is_ok(),
                "invalid TextPaintSpan boundaries for {line:?}: {spans:?}"
            );
        }
    }

    #[test]
    fn syntax_styles_respect_italic_toggle_and_map_annotations_to_body() {
        use crate::workbench_app::chrome::text::SyntaxStyles;
        use kpui::prelude::StyleId;

        let styles = SyntaxStyles {
            body: StyleId(1),
            comment: StyleId(2),
            comment_normal: StyleId(3),
            comment_selected: StyleId(4),
            comment_selected_normal: StyleId(5),
            keyword: StyleId(6),
            type_: StyleId(7),
            function: StyleId(8),
            string: StyleId(9),
            number: StyleId(10),
            attribute: StyleId(11),
            tag: StyleId(12),
            markdown_code: StyleId(13),
            markdown_link: StyleId(14),
        };
        assert_eq!(styles.get(SyntaxKind::Keyword), styles.keyword);
        assert_eq!(styles.get(SyntaxKind::Attribute), styles.body);
        assert_eq!(styles.get(SyntaxKind::MarkdownCode), styles.markdown_code);
        assert_eq!(styles.markdown_link(), StyleId(14));
        let upright = styles.with_italic_comments(false);
        assert_eq!(upright.comment, styles.comment_normal);
        assert_eq!(upright.comment_selected, styles.comment_selected_normal);
        assert_eq!(styles.with_italic_comments(true).comment, styles.comment);
    }
}
