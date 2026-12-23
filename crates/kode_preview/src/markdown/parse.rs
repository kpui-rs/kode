// @author kongweiguang

//! Markdown block-building helpers shared by the stream parser.

use super::{MarkdownBlock, MarkdownBlockKind, MarkdownLine};

#[derive(Clone, Debug)]
pub(super) struct FenceState {
    pub(super) marker: u8,
    pub(super) length: usize,
}

#[derive(Debug)]
pub(super) struct BlockBuilder {
    pub(super) kind: MarkdownBlockKind,
    pub(super) end_line: u64,
    start_line: u64,
    lines: Vec<MarkdownLine>,
}

impl BlockBuilder {
    /// Starts one block at its first source line.
    pub(super) fn new(kind: MarkdownBlockKind, source_line: u64) -> Self {
        Self {
            kind,
            start_line: source_line,
            end_line: source_line,
            lines: Vec::new(),
        }
    }

    /// Adds one source line and extends the exclusive source range.
    pub(super) fn append(&mut self, line: MarkdownLine) {
        self.end_line = line.source_line;
        self.lines.push(line);
    }

    /// Converts the builder into one immutable block record.
    pub(super) fn finish(self) -> MarkdownBlock {
        MarkdownBlock {
            kind: self.kind,
            source_lines: self.start_line..self.end_line.saturating_add(1),
            lines: self.lines,
        }
    }
}

/// Parses a fenced-code opener and returns delimiter, minimum length, and language hint.
pub(super) fn parse_fence(text: &str) -> Option<(u8, usize, String)> {
    let bytes = text.as_bytes();
    let marker = *bytes.first()?;
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let length = bytes.iter().take_while(|byte| **byte == marker).count();
    if length < 3 {
        return None;
    }
    let language = text.get(length..).unwrap_or_default().trim().to_owned();
    Some((marker, length, language))
}

/// Checks whether one source line closes the active fence.
pub(super) fn is_fence_close(text: &str, marker: u8, minimum_length: usize) -> bool {
    let trimmed = text.trim();
    let bytes = trimmed.as_bytes();
    bytes.iter().take_while(|byte| **byte == marker).count() >= minimum_length
        && bytes
            .iter()
            .all(|byte| *byte == marker || byte.is_ascii_whitespace())
}

/// Finds an ATX heading level with the required following whitespace boundary.
pub(super) fn heading_level(text: &str) -> Option<u8> {
    let count = text
        .as_bytes()
        .iter()
        .take_while(|byte| **byte == b'#')
        .count();
    (1..=6)
        .contains(&count)
        .then(|| {
            text.as_bytes()
                .get(count)
                .is_some_and(u8::is_ascii_whitespace)
        })
        .filter(|valid| *valid)
        .map(|_| count as u8)
}

/// Parses a bullet or decimal ordered list marker and returns its item content.
pub(super) fn list_item(text: &str) -> Option<(bool, &str)> {
    if let Some(rest) = text
        .strip_prefix("- ")
        .or_else(|| text.strip_prefix("* "))
        .or_else(|| text.strip_prefix("+ "))
    {
        return Some((false, rest));
    }
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 {
        let marker = text.as_bytes().get(digits).copied()?;
        if (marker == b'.' || marker == b')') && text.as_bytes().get(digits + 1) == Some(&b' ') {
            return Some((true, text.get(digits + 2..)?));
        }
    }
    None
}

/// Extracts an optional task marker from list content.
pub(super) fn task_item(content: &str) -> (&str, Option<bool>) {
    if let Some(rest) = content.strip_prefix("[ ] ") {
        (rest, Some(false))
    } else if content.starts_with("[x] ") || content.starts_with("[X] ") {
        (content.get(4..).unwrap_or_default(), Some(true))
    } else {
        (content, None)
    }
}

/// Identifies a possible pipe-table header that needs one-line lookahead.
pub(super) fn could_be_table_header(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.contains('|')
        && !trimmed.starts_with('#')
        && !trimmed.starts_with('>')
        && list_item(trimmed).is_none()
        && parse_fence(trimmed).is_none()
}

/// Recognizes a Markdown table separator row made from pipes, colons, dashes, and spaces.
pub(super) fn is_table_separator(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.contains('|')
        && trimmed
            .bytes()
            .all(|byte| matches!(byte, b'|' | b':' | b'-' | b' ' | b'\t'))
        && trimmed.bytes().any(|byte| byte == b'-')
}
