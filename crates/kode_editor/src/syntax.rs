// @author kongweiguang

//! Revision-bound highlight caching, typing-frame span shifts, and bounded convergence work.

use crate::{HighlightSpan, LexerState, LineHighlight, SyntaxBackend};
use kode_buffer::{ByteOffset, DocumentRevision};
use std::ops::Range;

/// Maximum number of physical lines processed by one incremental worker step.
pub const MAX_LEX_LINES_PER_STEP: usize = 2_048;
/// Maximum byte window used for one fragment of a long logical line.
pub const MAX_LINE_SLICE_BYTES: u64 = 64 * 1024;
const DELIMITER_GUARD_BYTES: usize = 260;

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

mod lexer_fast;
mod source;
mod stream;
pub use lexer_fast::{FastLexer, Language};
pub use source::{SyntaxError, SyntaxSource};

#[derive(Clone, Debug, Default)]
pub(super) struct CachedLine {
    pub(super) segments: Vec<LineHighlight>,
    pub(super) state_in: LexerState,
    pub(super) state_out: LexerState,
}

#[derive(Clone, Copy, Debug)]
struct LexJob {
    revision: DocumentRevision,
    next_line: u64,
    edited_end: u64,
}

/// Typing edit expressed in line-relative coordinates for the no-lex foreground path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxEdit {
    line: u64,
    start_byte: u32,
    end_byte: u32,
    inserted_bytes: u32,
    edited_end_line: u64,
}

impl SyntaxEdit {
    /// Creates a checked edit descriptor; the end byte is exclusive.
    #[must_use]
    pub const fn new(
        line: u64,
        start_byte: u32,
        end_byte: u32,
        inserted_bytes: u32,
        edited_end_line: u64,
    ) -> Self {
        Self {
            line,
            start_byte,
            end_byte,
            inserted_bytes,
            edited_end_line,
        }
    }
}

/// Result of one bounded incremental worker step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyntaxProgress {
    /// Number of physical lines tokenized in this call.
    pub processed_lines: usize,
    /// Whether the worker reached convergence or end of file.
    pub completed: bool,
    /// Whether the worker discarded a stale revision before lexing.
    pub aborted_stale: bool,
    /// Whether cached downstream state matched and stopped propagation early.
    pub converged: bool,
}

/// Counters useful for deterministic convergence and performance assertions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyntaxMetrics {
    /// Total lines tokenized by all incremental jobs since the cache was created.
    pub total_relexed_lines: u64,
    /// Number of bounded fragments in the most recently tokenized line.
    pub last_line_fragments: usize,
    /// Physical line where the latest job converged, if it did.
    pub convergence_line: Option<u64>,
}

/// Line-indexed cache whose large-line spans use independent 64-bit fragment bases.
#[derive(Debug, Default)]
pub struct HighlightCache {
    revision: Option<DocumentRevision>,
    lines: Vec<CachedLine>,
    job: Option<LexJob>,
    metrics: SyntaxMetrics,
}

impl HighlightCache {
    /// Creates an empty cache without reading or lexing a document.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            revision: None,
            lines: Vec::new(),
            job: None,
            metrics: SyntaxMetrics {
                total_relexed_lines: 0,
                last_line_fragments: 0,
                convergence_line: None,
            },
        }
    }

    /// Selects a deterministic built-in lexer using a path or special file name.
    #[must_use]
    pub fn lexer_for_path(path: &str) -> Option<FastLexer> {
        FastLexer::from_path(path)
    }

    /// Returns the cache revision currently represented by its line records.
    #[must_use]
    pub const fn revision(&self) -> Option<DocumentRevision> {
        self.revision
    }

    /// Returns immutable syntax segments for a physical line.
    #[must_use]
    pub fn segments(&self, line: u64) -> Option<&[LineHighlight]> {
        usize::try_from(line)
            .ok()
            .and_then(|index| self.lines.get(index))
            .map(|cached| cached.segments.as_slice())
    }

    /// Returns the first fragment of a physical line for ordinary-sized line consumers.
    #[must_use]
    pub fn line(&self, line: u64) -> Option<&LineHighlight> {
        self.segments(line)?.first()
    }

    /// Returns worker counters without exposing mutable cache internals.
    #[must_use]
    pub const fn metrics(&self) -> SyntaxMetrics {
        self.metrics
    }

    /// Performs a full reference lex from line zero for tests, initial loads, and backend changes.
    pub fn full_relex(
        &mut self,
        source: &(impl SyntaxSource + ?Sized),
        backend: &dyn SyntaxBackend,
    ) -> Result<(), SyntaxError> {
        self.lines = stream::lex_all(source, backend)?;
        self.revision = Some(source.revision());
        self.job = None;
        self.metrics.last_line_fragments = 0;
        Ok(())
    }

    /// Applies the typing-frame fast path and schedules later bounded re-lexing without calling a lexer.
    pub fn on_typing_frame(
        &mut self,
        revision: DocumentRevision,
        edit: SyntaxEdit,
        visible_lines: Range<u64>,
    ) {
        let delta = i64::from(edit.inserted_bytes)
            - i64::from(edit.end_byte.saturating_sub(edit.start_byte));
        let first = usize::try_from(visible_lines.start).unwrap_or(usize::MAX);
        let last = usize::try_from(visible_lines.end)
            .unwrap_or(usize::MAX)
            .min(self.lines.len());
        for line_index in first.min(last)..last {
            let logical_line = line_index as u64;
            if let Some(line) = self.lines.get_mut(line_index) {
                if logical_line > edit.line {
                    shift_line_bases(line, delta);
                } else if logical_line == edit.line {
                    shift_spans_for_edit(line, edit.start_byte, edit.end_byte, edit.inserted_bytes);
                }
                for segment in &mut line.segments {
                    segment.revision = revision;
                }
            }
        }
        self.revision = Some(revision);
        self.schedule_edit(revision, edit.line, edit.edited_end_line);
    }

    /// Starts background convergence at the first edited line without touching cached spans.
    pub fn schedule_edit(&mut self, revision: DocumentRevision, first_line: u64, end_line: u64) {
        self.job = Some(LexJob {
            revision,
            next_line: first_line,
            edited_end: end_line.max(first_line.saturating_add(1)),
        });
        self.metrics.convergence_line = None;
    }

    /// Tokenizes at most 2,048 physical lines and aborts before work if the source revision advanced.
    pub fn step(
        &mut self,
        source: &(impl SyntaxSource + ?Sized),
        backend: &dyn SyntaxBackend,
        current_revision: DocumentRevision,
        line_budget: usize,
    ) -> Result<SyntaxProgress, SyntaxError> {
        let Some(mut job) = self.job else {
            return Ok(SyntaxProgress {
                completed: true,
                ..SyntaxProgress::default()
            });
        };
        if job.revision != current_revision || source.revision() != current_revision {
            self.job = None;
            return Ok(SyntaxProgress {
                completed: true,
                aborted_stale: true,
                ..SyntaxProgress::default()
            });
        }
        let budget = line_budget.min(MAX_LEX_LINES_PER_STEP);
        if budget == 0 {
            return Ok(SyntaxProgress::default());
        }
        let mut progress = SyntaxProgress::default();
        while progress.processed_lines < budget && job.next_line < source.line_count() {
            let line_number = job.next_line;
            let index = usize::try_from(line_number).map_err(|_| SyntaxError::OffsetOverflow)?;
            let state_in = if line_number == 0 {
                LexerState::INITIAL
            } else {
                self.lines
                    .get(index.saturating_sub(1))
                    .map_or(LexerState::INITIAL, |line| line.state_out)
            };
            let old_next_state = self
                .lines
                .get(index.saturating_add(1))
                .map(|line| line.state_in);
            let replacement = tokenize_source_line(source, backend, line_number, state_in)?;
            self.metrics.last_line_fragments = replacement.segments.len();
            if index >= self.lines.len() {
                self.lines
                    .resize_with(index.saturating_add(1), CachedLine::default);
            }
            if let Some(slot) = self.lines.get_mut(index) {
                *slot = replacement;
            }
            self.metrics.total_relexed_lines = self.metrics.total_relexed_lines.saturating_add(1);
            progress.processed_lines += 1;
            job.next_line = job.next_line.saturating_add(1);
            if line_number >= job.edited_end
                && old_next_state.is_some_and(|next| {
                    self.lines
                        .get(index)
                        .is_some_and(|line| line.state_out == next)
                })
            {
                self.metrics.convergence_line = Some(line_number);
                progress.completed = true;
                progress.converged = true;
                self.job = None;
                return Ok(progress);
            }
        }
        if job.next_line >= source.line_count() {
            progress.completed = true;
            self.job = None;
        } else {
            self.job = Some(job);
        }
        self.revision = Some(current_revision);
        Ok(progress)
    }

    /// Tokenizes one 64-KiB-bounded window in a logical line using its absolute document base.
    pub fn lex_window(
        source: &(impl SyntaxSource + ?Sized),
        backend: &dyn SyntaxBackend,
        line: u64,
        slice_offset: u64,
        requested_bytes: u64,
        state_in: LexerState,
    ) -> Result<LineHighlight, SyntaxError> {
        let (line_start, line_end) = source.line_range(line)?;
        let start = line_start
            .checked_add(slice_offset)
            .ok_or(SyntaxError::OffsetOverflow)?;
        if start > line_end {
            return Err(SyntaxError::LineOutOfBounds(line));
        }
        let end = ByteOffset(
            start
                .0
                .saturating_add(requested_bytes.min(MAX_LINE_SLICE_BYTES))
                .min(line_end.0),
        );
        let bytes = source.read_range(start, end)?;
        let text = String::from_utf8(bytes).map_err(|_| SyntaxError::InvalidUtf8(start))?;
        let final_fragment = end == line_end;
        let mut spans = Vec::new();
        let state_out = backend.tokenize_fragment(&text, state_in, &mut spans, final_fragment);
        Ok(LineHighlight {
            line_base: start,
            revision: source.revision(),
            state_in,
            state_out,
            spans,
        })
    }
}

/// Tokenizes every bounded fragment of one physical line and preserves inter-fragment state.
fn tokenize_source_line(
    source: &(impl SyntaxSource + ?Sized),
    backend: &dyn SyntaxBackend,
    line: u64,
    state_in: LexerState,
) -> Result<CachedLine, SyntaxError> {
    let (line_start, line_end) = source.line_range(line)?;
    let mut cursor = line_start;
    let mut state = state_in;
    let mut segments = Vec::new();
    if cursor == line_end {
        let mut spans = Vec::new();
        let state_out = backend.tokenize_fragment("", state_in, &mut spans, true);
        segments.push(LineHighlight {
            line_base: line_start,
            revision: source.revision(),
            state_in,
            state_out,
            spans,
        });
        return Ok(CachedLine {
            segments,
            state_in,
            state_out,
        });
    }
    while cursor < line_end {
        let remaining = line_end.0 - cursor.0;
        let requested = remaining.min(MAX_LINE_SLICE_BYTES);
        let request_end = ByteOffset(cursor.0.saturating_add(requested));
        let bytes = source.read_range(cursor, request_end)?;
        if bytes.is_empty() {
            return Err(SyntaxError::EmptySourceRead(cursor));
        }
        let valid_len = match std::str::from_utf8(&bytes) {
            Ok(_) => bytes.len(),
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            Err(_) => return Err(SyntaxError::InvalidUtf8(cursor)),
        };
        if valid_len == 0 {
            return Err(SyntaxError::InvalidUtf8(cursor));
        }
        let mut fragment_len = valid_len;
        let reaches_end = cursor.0.saturating_add(fragment_len as u64) >= line_end.0;
        if !reaches_end && valid_len == bytes.len() {
            fragment_len = fragment_len.saturating_sub(DELIMITER_GUARD_BYTES);
            let valid_text = std::str::from_utf8(&bytes[..valid_len])
                .map_err(|_| SyntaxError::InvalidUtf8(cursor))?;
            while fragment_len > 0 && !valid_text.is_char_boundary(fragment_len) {
                fragment_len -= 1;
            }
        }
        if fragment_len == 0 {
            return Err(SyntaxError::EmptySourceRead(cursor));
        }
        let fragment = std::str::from_utf8(&bytes[..fragment_len])
            .map_err(|_| SyntaxError::InvalidUtf8(cursor))?;
        let fragment_end = ByteOffset(cursor.0.saturating_add(fragment_len as u64));
        let final_fragment = fragment_end == line_end;
        let mut spans = Vec::new();
        let state_out = backend.tokenize_fragment(fragment, state, &mut spans, final_fragment);
        segments.push(LineHighlight {
            line_base: cursor,
            revision: source.revision(),
            state_in: state,
            state_out,
            spans,
        });
        state = state_out;
        cursor = fragment_end;
    }
    Ok(CachedLine {
        segments,
        state_in,
        state_out: state,
    })
}

/// Shifts cached fragment bases after a byte insertion or deletion using checked 64-bit arithmetic.
fn shift_line_bases(line: &mut CachedLine, delta: i64) {
    for segment in &mut line.segments {
        let shifted = if delta >= 0 {
            segment.line_base.checked_add(delta as u64)
        } else {
            segment.line_base.checked_sub(delta.unsigned_abs())
        };
        if let Some(base) = shifted {
            segment.line_base = base;
        }
    }
}

/// Moves unaffected spans and removes stale overlap on the edited visible line without lexing.
fn shift_spans_for_edit(line: &mut CachedLine, start: u32, end: u32, inserted: u32) {
    let delta = i64::from(inserted) - i64::from(end.saturating_sub(start));
    for segment in &mut line.segments {
        let mut shifted = Vec::with_capacity(segment.spans.len());
        for span in segment.spans.iter().copied() {
            if span.end_byte <= start {
                shifted.push(span);
            } else if span.start_byte >= end {
                if let (Some(new_start), Some(new_end)) = (
                    shift_u32(span.start_byte, delta),
                    shift_u32(span.end_byte, delta),
                ) {
                    shifted.push(HighlightSpan::new(
                        new_start,
                        new_end,
                        span.token_kind,
                        span.flags,
                    ));
                }
            } else if span.start_byte < start {
                shifted.push(HighlightSpan::new(
                    span.start_byte,
                    start,
                    span.token_kind,
                    span.flags,
                ));
            }
        }
        segment.spans = shifted;
    }
}

/// Shifts one line-relative span endpoint without allowing negative or truncated coordinates.
fn shift_u32(value: u32, delta: i64) -> Option<u32> {
    let shifted = i64::from(value).checked_add(delta)?;
    u32::try_from(shifted).ok()
}
