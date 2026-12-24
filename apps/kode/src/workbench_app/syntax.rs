// @author kongweiguang

//! Viewport-bounded source reads and grapheme-safe `FastLexer` paint-span projection.

use kode_buffer::{ByteOffset, TextBuffer};
use kode_editor::{
    FastLexer, Language, LexerState, TOKEN_COMMENT, TOKEN_KEYWORD, TOKEN_MARKDOWN_CODE,
    TOKEN_NUMBER, TOKEN_STRING, TOKEN_TAG, TOKEN_TYPE,
};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::model::{EditorLineView, SyntaxKind, SyntaxSpanView};

/// Reads only the requested visible line slice, without whole-document reads or character caps.
pub(crate) fn visible_editor_lines(
    buffer: &TextBuffer,
    path: &str,
    max_lines: u64,
) -> Result<Vec<EditorLineView>, String> {
    let mut state = LexerState::INITIAL;
    let mut lines = Vec::new();
    for index in 0..buffer.line_count().min(max_lines) {
        let text = read_line(buffer, index)?;
        let spans = syntax_line(path, &text, &mut state)?;
        lines.push(EditorLineView {
            number: index.saturating_add(1),
            text,
            spans,
        });
    }
    Ok(lines)
}

/// Reads one physical line through checked offsets and removes only its line terminator.
fn read_line(buffer: &TextBuffer, index: u64) -> Result<String, String> {
    let start = buffer
        .line_to_offset(index)
        .map_err(|error| format!("line {} offset failed: {error}", index + 1))?;
    let end = buffer
        .line_to_offset(index.saturating_add(1))
        .unwrap_or(ByteOffset(buffer.len()));
    let bytes = buffer
        .read_range(start, end)
        .map_err(|error| format!("line {} read failed: {error}", index + 1))?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.trim_end_matches(['\r', '\n']).to_string())
}

/// Projects one line into non-overlapping semantic ranges on exact grapheme boundaries.
pub(crate) fn syntax_line(
    path: &str,
    text: &str,
    state: &mut LexerState,
) -> Result<Vec<SyntaxSpanView>, String> {
    let language = Language::from_path(path);
    let mut highlights = Vec::new();
    if let Some(lexer) = language.map(FastLexer::new) {
        *state = lexer.tokenize_fragment(text, *state, &mut highlights, true);
    }
    grapheme_safe_spans(text, &highlights, path)
}

/// Returns the statusbar language name with an explicit Plain Text fallback.
pub(crate) fn language_label(path: &str) -> &'static str {
    match Language::from_path(path) {
        Some(Language::Rust) => "Rust",
        Some(Language::C) => "C",
        Some(Language::Cpp) => "C++",
        Some(Language::JavaScript) => "JavaScript",
        Some(Language::TypeScript) => "TypeScript",
        Some(Language::Jsx) => "JSX",
        Some(Language::Tsx) => "TSX",
        Some(Language::Python) => "Python",
        Some(Language::Go) => "Go",
        Some(Language::Json) => "JSON",
        Some(Language::Toml) => "TOML",
        Some(Language::Markdown) => "Markdown",
        Some(Language::Shell) => "Shell",
        Some(Language::Sql) => "SQL",
        Some(Language::Css) => "CSS",
        Some(Language::Html) => "HTML",
        Some(Language::Dockerfile) => "Dockerfile",
        Some(Language::Makefile) => "Makefile",
        Some(Language::CMake) => "CMake",
        _ => "Plain Text",
    }
}

/// Returns true only for the two Markdown extensions that expose the v7 preview eye.
pub(crate) fn is_markdown_path(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

/// Semantic range before grapheme normalization; later ranges take precedence.
#[derive(Clone, Copy)]
struct SemanticSpan {
    start: usize,
    end: usize,
    kind: SyntaxKind,
}

/// Converts lexer tokens and supplemental function/attribute roles to cluster-safe ranges.
fn grapheme_safe_spans(
    text: &str,
    highlights: &[kode_editor::HighlightSpan],
    path: &str,
) -> Result<Vec<SyntaxSpanView>, String> {
    let mut semantic = base_spans(text, highlights);
    let language = Language::from_path(path);
    if language.is_some() {
        semantic.extend(function_spans(text));
    }
    if language == Some(Language::Rust) && text.trim_start().starts_with('#') && !text.is_empty() {
        semantic.insert(
            0,
            SemanticSpan {
                start: 0,
                end: text.len(),
                kind: SyntaxKind::Attribute,
            },
        );
    }
    normalize_clusters(text, &semantic)
}

/// Maps `FastLexer` token categories onto the v7 semantic syntax roles.
fn base_spans(text: &str, highlights: &[kode_editor::HighlightSpan]) -> Vec<SemanticSpan> {
    highlights
        .iter()
        .filter_map(|span| {
            let start = usize::try_from(span.start_byte).ok()?;
            let end = usize::try_from(span.end_byte).ok()?;
            if start >= end || end > text.len() {
                return None;
            }
            let kind = match span.token_kind {
                TOKEN_COMMENT => SyntaxKind::Comment,
                TOKEN_KEYWORD => SyntaxKind::Keyword,
                TOKEN_TYPE => SyntaxKind::Type,
                TOKEN_STRING => SyntaxKind::String,
                TOKEN_NUMBER => SyntaxKind::Number,
                TOKEN_TAG => SyntaxKind::Tag,
                TOKEN_MARKDOWN_CODE => SyntaxKind::MarkdownCode,
                _ => SyntaxKind::Body,
            };
            Some(SemanticSpan { start, end, kind })
        })
        .collect()
}

/// Adds function-name and declaration roles that the low-cost lexer intentionally does not own.
fn function_spans(text: &str) -> Vec<SemanticSpan> {
    let words = identifier_words(text);
    words
        .windows(2)
        .filter(|pair| matches!(pair[0].2, "fn" | "func" | "function" | "def"))
        .map(|pair| SemanticSpan {
            start: pair[1].0,
            end: pair[1].1,
            kind: SyntaxKind::Function,
        })
        .collect()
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

/// Assigns whole grapheme clusters to semantic roles and coalesces adjacent equal roles.
fn normalize_clusters(
    text: &str,
    semantic: &[SemanticSpan],
) -> Result<Vec<SyntaxSpanView>, String> {
    let boundaries = compute_grapheme_boundaries(text);
    let mut spans: Vec<SyntaxSpanView> = Vec::new();
    for pair in boundaries.windows(2) {
        let start = pair[0];
        let end = pair[1];
        let kind = semantic
            .iter()
            .find(|span| span.start <= start && span.end >= end)
            .map_or(SyntaxKind::Body, |span| span.kind);
        if let Some(last) = spans.last_mut()
            && last.kind == kind
            && usize::try_from(last.end_byte).ok() == Some(start)
        {
            last.end_byte = u32::try_from(end)
                .map_err(|_| "visible line exceeds the TextPaintSpan offset domain".to_string())?;
            continue;
        }
        spans.push(SyntaxSpanView {
            start_byte: u32::try_from(start)
                .map_err(|_| "visible line exceeds the TextPaintSpan offset domain".to_string())?,
            end_byte: u32::try_from(end)
                .map_err(|_| "visible line exceeds the TextPaintSpan offset domain".to_string())?,
            kind,
        });
    }
    Ok(spans)
}

#[cfg(test)]
mod tests {
    use kpui::prelude::{StyleId, TextPaintSpan, validate_text_paint_spans};

    use super::*;

    #[test]
    fn rust_emits_real_spans_and_unknown_extensions_are_plain_text() {
        let mut state = LexerState::INITIAL;
        let rust = syntax_line("src/main.rs", "fn main() { let n = 42; }", &mut state)
            .unwrap_or_else(|error| panic!("Rust spans failed: {error}"));
        assert!(rust.iter().any(|span| span.kind == SyntaxKind::Keyword));
        assert!(rust.iter().any(|span| span.kind == SyntaxKind::Function));
        assert!(rust.iter().any(|span| span.kind == SyntaxKind::Number));
        let plain = syntax_line("file.xyz", "fn main() { let n = 42; }", &mut state)
            .unwrap_or_else(|error| panic!("plain spans failed: {error}"));
        assert!(plain.iter().all(|span| span.kind == SyntaxKind::Body));
        assert_eq!(language_label("file.xyz"), "Plain Text");
        assert_eq!(language_label("main.rs"), "Rust");
    }

    #[test]
    fn supplemental_roles_never_override_comments_or_strings() {
        let mut state = LexerState::INITIAL;
        let comment = syntax_line("main.rs", "// fn fake", &mut state)
            .unwrap_or_else(|error| panic!("comment spans failed: {error}"));
        assert!(comment.iter().all(|span| span.kind == SyntaxKind::Comment));
        let string = syntax_line("main.rs", "let s = \"fn fake\";", &mut state)
            .unwrap_or_else(|error| panic!("string spans failed: {error}"));
        assert!(!string.iter().any(|span| span.kind == SyntaxKind::Function));
        assert!(string.iter().any(|span| span.kind == SyntaxKind::String));
        let attribute = syntax_line("main.rs", "#[derive(Debug)]", &mut state)
            .unwrap_or_else(|error| panic!("attribute spans failed: {error}"));
        assert!(
            attribute
                .iter()
                .all(|span| span.kind == SyntaxKind::Attribute)
        );
    }

    #[test]
    fn span_edges_never_split_a_grapheme_cluster() {
        let text = "fn main() { let s = \"e\u{301}\"; }";
        let mut state = LexerState::INITIAL;
        let spans = syntax_line("main.rs", text, &mut state)
            .unwrap_or_else(|error| panic!("cluster spans failed: {error}"));
        let boundaries = compute_grapheme_boundaries(text);
        let paint: Vec<_> = spans
            .iter()
            .map(|span| {
                assert!(boundaries.contains(&(span.start_byte as usize)));
                assert!(boundaries.contains(&(span.end_byte as usize)));
                TextPaintSpan::new(span.start_byte, span.end_byte, StyleId::DEFAULT)
            })
            .collect();
        validate_text_paint_spans(text, &paint, &boundaries)
            .unwrap_or_else(|error| panic!("paint spans were rejected: {error}"));
    }

    #[test]
    fn visible_reader_has_no_twenty_line_or_240_character_cap() {
        let source = format!(
            "{}\n{}",
            "x".repeat(300),
            (0..30)
                .map(|n| format!("let n{n} = {n};\n"))
                .collect::<String>()
        );
        let buffer =
            TextBuffer::new(&source).unwrap_or_else(|error| panic!("test buffer failed: {error}"));
        let lines = visible_editor_lines(&buffer, "main.rs", 40)
            .unwrap_or_else(|error| panic!("visible read failed: {error}"));
        assert_eq!(lines.len(), 32);
        assert_eq!(lines[0].text.len(), 300);
    }
}
