// @author kongweiguang

//! Sequential 256-KiB source streaming for full-cache builds.

use super::{CachedLine, MAX_LINE_SLICE_BYTES, SyntaxError, SyntaxSource};
use crate::{HighlightSpan, LexerState, LineHighlight, SyntaxBackend};
use kode_buffer::{ByteOffset, DocumentRevision};

const STREAM_READ_BYTES: u64 = 256 * 1024;
const DELIMITER_GUARD_BYTES: usize = 260;

/// Reads a document once in contiguous chunks and tokenizes lines without per-line index lookups.
pub(super) fn lex_all(
    source: &(impl SyntaxSource + ?Sized),
    backend: &dyn SyntaxBackend,
) -> Result<Vec<CachedLine>, SyntaxError> {
    let byte_len = source.byte_len();
    let capacity = usize::try_from(source.line_count()).map_err(|_| SyntaxError::OffsetOverflow)?;
    let mut lines = Vec::with_capacity(capacity);
    let revision = source.revision();
    let mut state = LexerState::INITIAL;
    let mut line_base = ByteOffset::ZERO;
    let mut builder = LineBuilder::new(line_base, state);
    let mut cursor = ByteOffset::ZERO;
    let mut skip_lf = false;

    while cursor.0 < byte_len {
        let end = ByteOffset(cursor.0.saturating_add(STREAM_READ_BYTES).min(byte_len));
        let bytes = source.read_range(cursor, end)?;
        let text = valid_utf8_prefix(&bytes, cursor)?;
        let raw = text.as_bytes();
        let mut index = 0_usize;
        if skip_lf {
            skip_lf = false;
            if raw.first() == Some(&b'\n') {
                index = 1;
                line_base = offset_after(cursor, index)?;
                builder.rebase_if_empty(line_base);
            }
        }
        let mut content_start = index;
        while index < raw.len() {
            let delimiter_len = if raw[index] == b'\n' {
                Some(1)
            } else if raw[index] == b'\r' {
                if raw.get(index + 1) == Some(&b'\n') {
                    Some(2)
                } else if index + 1 == raw.len() && cursor.0 + (raw.len() as u64) < byte_len {
                    skip_lf = true;
                    Some(1)
                } else {
                    Some(1)
                }
            } else {
                None
            };
            if let Some(delimiter_len) = delimiter_len {
                let fragment_base = offset_after(cursor, content_start)?;
                builder.push(
                    &text[content_start..index],
                    fragment_base,
                    true,
                    revision,
                    backend,
                )?;
                let complete = builder.finish();
                state = complete.state_out;
                lines.push(complete);
                index = index.saturating_add(delimiter_len);
                line_base = offset_after(cursor, index)?;
                builder = LineBuilder::new(line_base, state);
                content_start = index;
            } else {
                index += 1;
            }
        }
        if content_start < raw.len() {
            builder.push(
                &text[content_start..],
                offset_after(cursor, content_start)?,
                false,
                revision,
                backend,
            )?;
        }
        cursor = offset_after(cursor, text.len())?;
    }

    builder.push("", line_base, true, revision, backend)?;
    lines.push(builder.finish());
    Ok(lines)
}

#[derive(Debug)]
struct LineBuilder {
    line_base: ByteOffset,
    state_in: LexerState,
    state: LexerState,
    pending_base: ByteOffset,
    pending: String,
    segments: Vec<LineHighlight>,
}

impl LineBuilder {
    /// Creates an empty line assembler seeded with the preceding physical line's lexer state.
    fn new(line_base: ByteOffset, state_in: LexerState) -> Self {
        Self {
            line_base,
            state_in,
            state: state_in,
            pending_base: line_base,
            pending: String::new(),
            segments: Vec::new(),
        }
    }

    /// Appends one contiguous source piece and flushes safe bounded fragments to the backend.
    fn push(
        &mut self,
        text: &str,
        base: ByteOffset,
        line_end: bool,
        revision: DocumentRevision,
        backend: &dyn SyntaxBackend,
    ) -> Result<(), SyntaxError> {
        if self.pending.is_empty() {
            self.pending_base = base;
            if self.segments.is_empty() {
                self.line_base = base;
            }
        }
        self.pending.push_str(text);
        if line_end {
            while self.pending.len() > MAX_LINE_SLICE_BYTES as usize {
                self.flush_prefix(
                    MAX_LINE_SLICE_BYTES as usize - DELIMITER_GUARD_BYTES,
                    false,
                    revision,
                    backend,
                )?;
            }
            self.flush_prefix(self.pending.len(), true, revision, backend)?;
        } else {
            while self.pending.len() > MAX_LINE_SLICE_BYTES as usize + DELIMITER_GUARD_BYTES {
                self.flush_prefix(
                    MAX_LINE_SLICE_BYTES as usize - DELIMITER_GUARD_BYTES,
                    false,
                    revision,
                    backend,
                )?;
            }
        }
        Ok(())
    }

    /// Repositions an untouched line after a `CRLF` whose `LF` landed in the next source chunk.
    fn rebase_if_empty(&mut self, base: ByteOffset) {
        if self.pending.is_empty() && self.segments.is_empty() {
            self.line_base = base;
            self.pending_base = base;
        }
    }

    /// Tokenizes a UTF-8-boundary prefix and advances the absolute slice base.
    fn flush_prefix(
        &mut self,
        requested: usize,
        final_fragment: bool,
        revision: DocumentRevision,
        backend: &dyn SyntaxBackend,
    ) -> Result<(), SyntaxError> {
        let mut length = requested.min(self.pending.len());
        while length > 0 && !self.pending.is_char_boundary(length) {
            length -= 1;
        }
        if length == 0 && !self.pending.is_empty() {
            return Err(SyntaxError::InvalidUtf8(self.pending_base));
        }
        let fragment = self
            .pending
            .get(..length)
            .ok_or(SyntaxError::InvalidUtf8(self.pending_base))?;
        let mut spans = Vec::<HighlightSpan>::new();
        let next_state =
            backend.tokenize_fragment(fragment, self.state, &mut spans, final_fragment);
        self.segments.push(LineHighlight {
            line_base: self.pending_base,
            revision,
            state_in: self.state,
            state_out: next_state,
            spans,
        });
        self.state = next_state;
        self.pending.drain(..length);
        self.pending_base = self
            .pending_base
            .checked_add(length as u64)
            .ok_or(SyntaxError::OffsetOverflow)?;
        Ok(())
    }

    /// Completes the physical line after `push` emitted its final fragment.
    fn finish(self) -> CachedLine {
        CachedLine {
            segments: self.segments,
            state_in: self.state_in,
            state_out: self.state,
        }
    }
}

/// Returns the valid UTF-8 prefix of one read, retaining an incomplete trailing scalar for the next chunk.
fn valid_utf8_prefix(bytes: &[u8], base: ByteOffset) -> Result<&str, SyntaxError> {
    let length = match std::str::from_utf8(bytes) {
        Ok(text) => text.len(),
        Err(error) if error.error_len().is_none() => error.valid_up_to(),
        Err(_) => return Err(SyntaxError::InvalidUtf8(base)),
    };
    if length == 0 {
        return Err(SyntaxError::EmptySourceRead(base));
    }
    std::str::from_utf8(&bytes[..length]).map_err(|_| SyntaxError::InvalidUtf8(base))
}

/// Adds a relative byte count to an absolute offset without narrowing.
fn offset_after(base: ByteOffset, count: usize) -> Result<ByteOffset, SyntaxError> {
    base.checked_add(count as u64)
        .ok_or(SyntaxError::OffsetOverflow)
}
