// @author kongweiguang
#![deny(unsafe_code)]

//! Diagnostic span projection for squiggle/underline overlays and `(line, col)` lookup.

use crate::diagnostics::Diagnostic;

/// Visual underline style projected from an LSP diagnostic severity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum DiagnosticUnderlineKind {
    /// LSP Error (`severity == 1`): red squiggle decoration.
    Squiggle,
    /// LSP Warning (`severity == 2`): amber underline decoration.
    Underline,
    /// LSP Information (`severity == 3`): subtle informational underline.
    Info,
    /// LSP Hint (`severity == 4`) or unspecified severity.
    Hint,
}

impl DiagnosticUnderlineKind {
    /// Maps an optional LSP severity integer into its visual underline classification.
    #[must_use]
    pub const fn from_severity(severity: Option<u32>) -> Self {
        match severity {
            Some(1) => Self::Squiggle,
            Some(2) => Self::Underline,
            Some(3) => Self::Info,
            _ => Self::Hint,
        }
    }

    /// Returns a lower rank for higher-urgency diagnostics when sorting or capping.
    #[must_use]
    pub const fn priority_rank(self) -> u8 {
        match self {
            Self::Squiggle => 0,
            Self::Underline => 1,
            Self::Info => 2,
            Self::Hint => 3,
        }
    }
}

/// One validated, UTF-8 scalar-aligned diagnostic span ready for editor highlight projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticSpan {
    /// Inclusive start byte offset (line-local or document-absolute depending on API).
    pub start_byte: usize,
    /// Exclusive end byte offset (`end_byte > start_byte`).
    pub end_byte: usize,
    /// Zero-based logical line number.
    pub line: usize,
    /// Zero-based UTF-8 byte start column on `line`.
    pub start_col: usize,
    /// Zero-based UTF-8 byte end column on `line`.
    pub end_col: usize,
    /// Squiggle/underline style derived from severity.
    pub kind: DiagnosticUnderlineKind,
    /// Optional raw LSP severity value.
    pub severity: Option<u32>,
    /// Server diagnostic message for hover/tooltip presentation.
    pub message: String,
    /// Optional stringified diagnostic code (for example `"E0308"`).
    pub code: Option<String>,
    /// Optional provider name (for example `"rustc"`).
    pub source: Option<String>,
}

/// Projects diagnostics intersecting one logical line into sorted, capped, UTF-8-safe spans.
///
/// Errors (`Squiggle`) are retained ahead of warnings (`Underline`) when `max_spans` is tight.
/// Zero-width point diagnostics expand to a single scalar or end-of-line marker when possible
/// so they remain visible in the editor.
#[must_use]
pub fn project_line_diagnostic_spans(
    line_text: &str,
    line_index: usize,
    diagnostics: &[Diagnostic],
    max_spans: usize,
) -> Vec<DiagnosticSpan> {
    if max_spans == 0 || diagnostics.is_empty() {
        return Vec::new();
    }
    let clean_line = line_text.strip_suffix('\r').unwrap_or(line_text);
    if clean_line.is_empty() {
        return Vec::new();
    }
    let mut spans = Vec::new();
    for diag in diagnostics {
        let range = diag.range();
        let start_line = range.start().line();
        let end_line = range.end().line();
        if line_index < start_line || line_index > end_line {
            continue;
        }
        let raw_start = if line_index == start_line {
            range.start().character()
        } else {
            0
        };
        let raw_end = if line_index == end_line {
            range.end().character()
        } else {
            clean_line.len()
        };
        let Some((start_col, end_col)) = snap_visible_span(clean_line, raw_start, raw_end) else {
            continue;
        };
        spans.push(DiagnosticSpan {
            start_byte: start_col,
            end_byte: end_col,
            line: line_index,
            start_col,
            end_col,
            kind: DiagnosticUnderlineKind::from_severity(diag.severity()),
            severity: diag.severity(),
            message: diag.message().to_owned(),
            code: diag.code().map(str::to_owned),
            source: diag.source().map(str::to_owned),
        });
    }
    cap_and_sort_spans(&mut spans, max_spans);
    spans
}

/// Projects diagnostics across an entire document into absolute UTF-8 byte spans.
#[must_use]
pub fn project_document_diagnostic_spans(
    source: &str,
    diagnostics: &[Diagnostic],
    max_spans: usize,
) -> Vec<DiagnosticSpan> {
    if max_spans == 0 || diagnostics.is_empty() || source.is_empty() {
        return Vec::new();
    }
    let mut spans = Vec::new();
    let mut line_start_byte = 0_usize;
    for (line_index, segment) in source.split('\n').enumerate() {
        let mut line_spans =
            project_line_diagnostic_spans(segment, line_index, diagnostics, max_spans);
        for span in &mut line_spans {
            span.start_byte = line_start_byte.saturating_add(span.start_col);
            span.end_byte = line_start_byte.saturating_add(span.end_col);
        }
        spans.extend(line_spans);
        line_start_byte = line_start_byte.saturating_add(segment.len().saturating_add(1));
    }
    cap_and_sort_spans(&mut spans, max_spans);
    spans
}

/// Returns all diagnostics covering zero-based `(line, utf8_col)`, ordered errors first.
///
/// Half-open ranges `[start, end)` match whenever `start <= pos < end`. Point diagnostics
/// where `start == end` match when the cursor equals that exact position.
#[must_use]
pub fn diagnostics_at_position(
    diagnostics: &[Diagnostic],
    line: usize,
    utf8_col: usize,
) -> Vec<&Diagnostic> {
    let mut hits: Vec<&Diagnostic> = diagnostics
        .iter()
        .filter(|diag| range_contains(diag, line, utf8_col))
        .collect();
    hits.sort_by_key(|diag| {
        (
            DiagnosticUnderlineKind::from_severity(diag.severity()).priority_rank(),
            diag.range().start().line(),
            diag.range().start().character(),
        )
    });
    hits
}

/// Checks whether a diagnostic range covers zero-based `(line, utf8_col)`.
fn range_contains(diag: &Diagnostic, line: usize, utf8_col: usize) -> bool {
    let start = diag.range().start();
    let end = diag.range().end();
    let pos = (line, utf8_col);
    let start_pos = (start.line(), start.character());
    let end_pos = (end.line(), end.character());
    if start_pos == end_pos {
        return pos == start_pos;
    }
    pos >= start_pos && pos < end_pos
}

/// Clamps and snaps `(raw_start, raw_end)` onto valid UTF-8 scalar boundaries in `line`.
fn snap_visible_span(line: &str, raw_start: usize, raw_end: usize) -> Option<(usize, usize)> {
    let len = line.len();
    if len == 0 {
        return None;
    }
    let mut start = floor_char_boundary(line, raw_start.min(len));
    let mut end = ceil_char_boundary(line, raw_end.min(len));
    if start >= end {
        // Point diagnostic or collapsed trailing range: underline one full scalar.
        if start >= len {
            let last_char_start = line.char_indices().next_back().map_or(0, |(idx, _)| idx);
            start = last_char_start;
            end = len;
        } else {
            let ch = line.get(start..)?.chars().next()?;
            end = start.saturating_add(ch.len_utf8());
        }
    }
    (start < end).then_some((start, end))
}

/// Keeps highest-priority spans when capped, then sorts in ascending source order.
fn cap_and_sort_spans(spans: &mut Vec<DiagnosticSpan>, max_spans: usize) {
    if spans.len() > max_spans {
        spans.sort_by_key(|span| (span.kind.priority_rank(), span.start_byte, span.end_byte));
        spans.truncate(max_spans);
    }
    spans.sort_by_key(|span| (span.start_byte, span.kind.priority_rank(), span.end_byte));
}

/// Rounds `index` down to the nearest UTF-8 scalar boundary inside `text`.
fn floor_char_boundary(text: &str, index: usize) -> usize {
    let mut i = index.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Rounds `index` up to the nearest UTF-8 scalar boundary inside `text`.
fn ceil_char_boundary(text: &str, index: usize) -> usize {
    let mut i = index.min(text.len());
    while i < text.len() && !text.is_char_boundary(i) {
        i += 1;
    }
    i
}
