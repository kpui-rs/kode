// @author kongweiguang

//! Minimal dependency-free syntax spans for fenced Markdown code blocks.

use core::ops::Range;

/// Highlight category emitted by the built-in fenced-code tokenizer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeSpanKind {
    /// Language keyword or boolean literal.
    Keyword,
    /// Identifier or type-like name.
    Identifier,
    /// Decimal or hexadecimal numeric literal.
    Number,
    /// Single- or double-quoted string literal.
    String,
    /// Line comment text.
    Comment,
    /// Non-alphanumeric source punctuation.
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

/// Extension point for language-aware tokenizers supplied by editor integrations.
pub trait PreviewCodeTokenizer: core::fmt::Debug + Send + Sync {
    /// Returns line-relative token spans for one fenced code line.
    fn tokenize_line(&self, language: &str, line: &str) -> Vec<CodeSpan>;
}

/// Small built-in tokenizer for common keywords, strings, numbers, and line comments.
#[derive(Clone, Copy, Debug, Default)]
pub struct SimpleCodeTokenizer;

impl PreviewCodeTokenizer for SimpleCodeTokenizer {
    /// Tokenizes one line without external crates or cross-line state.
    fn tokenize_line(&self, language: &str, line: &str) -> Vec<CodeSpan> {
        let bytes = line.as_bytes();
        let mut spans = Vec::new();
        let mut cursor = 0_usize;
        while cursor < bytes.len() {
            let byte = bytes[cursor];
            if byte.is_ascii_whitespace() {
                cursor += 1;
                continue;
            }
            if starts_comment(language, bytes, cursor) {
                spans.push(CodeSpan {
                    range: cursor..bytes.len(),
                    kind: CodeSpanKind::Comment,
                });
                break;
            }
            if byte == b'\'' || byte == b'"' {
                let start = cursor;
                cursor = string_end(bytes, cursor, byte);
                spans.push(CodeSpan {
                    range: start..cursor,
                    kind: CodeSpanKind::String,
                });
                continue;
            }
            let start = cursor;
            if byte.is_ascii_digit() {
                cursor += 1;
                while bytes.get(cursor).is_some_and(|next| {
                    next.is_ascii_alphanumeric() || *next == b'.' || *next == b'_'
                }) {
                    cursor += 1;
                }
                spans.push(CodeSpan {
                    range: start..cursor,
                    kind: CodeSpanKind::Number,
                });
            } else if byte.is_ascii_alphabetic() || byte == b'_' {
                cursor += 1;
                while bytes
                    .get(cursor)
                    .is_some_and(|next| next.is_ascii_alphanumeric() || *next == b'_')
                {
                    cursor += 1;
                }
                let word = line.get(start..cursor).unwrap_or_default();
                spans.push(CodeSpan {
                    range: start..cursor,
                    kind: if is_keyword(word) {
                        CodeSpanKind::Keyword
                    } else {
                        CodeSpanKind::Identifier
                    },
                });
            } else {
                cursor += line[cursor..].chars().next().map_or(1, char::len_utf8);
                spans.push(CodeSpan {
                    range: start..cursor,
                    kind: CodeSpanKind::Punctuation,
                });
            }
        }
        spans
    }
}

/// Returns whether a comment marker begins at the current byte offset.
fn starts_comment(language: &str, bytes: &[u8], cursor: usize) -> bool {
    let shell_style = matches!(
        language,
        "py" | "python" | "sh" | "bash" | "toml" | "yaml" | "yml"
    );
    (shell_style && bytes.get(cursor) == Some(&b'#'))
        || bytes.get(cursor..cursor.saturating_add(2)) == Some(b"//")
        || bytes.get(cursor..cursor.saturating_add(2)) == Some(b"--")
}

/// Finds the end offset of a quoted token while honoring escaped delimiters.
fn string_end(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut cursor = start + 1;
    while let Some(byte) = bytes.get(cursor).copied() {
        if byte == b'\\' {
            cursor = cursor.saturating_add(2);
        } else if byte == quote {
            return cursor + 1;
        } else {
            cursor += 1;
        }
    }
    bytes.len()
}

/// Recognizes a compact set of common language keywords without allocating.
fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "as" | "async"
            | "await"
            | "bool"
            | "break"
            | "const"
            | "continue"
            | "def"
            | "else"
            | "enum"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mut"
            | "None"
            | "pub"
            | "return"
            | "self"
            | "struct"
            | "true"
            | "type"
            | "use"
            | "var"
            | "while"
    )
}
