// @author kongweiguang

//! Bounded sequential source stream shared by initial loads and incremental slices.

use super::MAX_FRAGMENT_READ_BYTES;
use super::cache::hash_bytes;
use super::cache::storage::CachedLine;
use crate::{HighlightSpan, LexerState, LineHighlight, SyntaxBackend, SyntaxError, SyntaxSource};
use kode_buffer::{ByteOffset, DocumentRevision};

const STREAM_READ_BYTES: u64 = 256 * 1024;
const DELIMITER_GUARD_BYTES: usize = 260;
const SAFE_FRAGMENT_BYTES: usize = 8 * 1024;

/// Sequentially reads fixed-size source blocks and yields one completed line at a time.
pub(super) struct SyntaxStream<'a> {
    source: &'a (dyn SyntaxSource + 'a),
    backend: &'a dyn SyntaxBackend,
    next_line: u64,
    state: LexerState,
    revision: DocumentRevision,
    syntax_generation: u64,
    byte_len: u64,
    read_cursor: ByteOffset,
    input_base: ByteOffset,
    input: Vec<u8>,
    input_index: usize,
    builder: LineBuilder,
}

impl<'a> SyntaxStream<'a> {
    /// Captures the source extent once so dense line-index lookups are avoided during full relex.
    pub(super) fn new(
        source: &'a (dyn SyntaxSource + 'a),
        backend: &'a dyn SyntaxBackend,
        revision: DocumentRevision,
        syntax_generation: u64,
    ) -> Self {
        Self {
            source,
            backend,
            next_line: 0,
            state: LexerState::INITIAL,
            revision,
            syntax_generation,
            byte_len: source.byte_len(),
            read_cursor: ByteOffset::ZERO,
            input_base: ByteOffset::ZERO,
            input: Vec::with_capacity(STREAM_READ_BYTES as usize),
            input_index: 0,
            builder: LineBuilder::new(ByteOffset::ZERO, LexerState::INITIAL),
        }
    }

    /// Scans buffered bytes until one physical line is complete, carrying split UTF-8 and CRLF bytes.
    pub(super) fn next_line(&mut self) -> Result<Option<(u64, CachedLine)>, SyntaxError> {
        if self.next_line >= self.source.line_count() {
            return Ok(None);
        }
        if self.source.revision() != self.revision {
            return Err(SyntaxError::StaleRevision);
        }
        loop {
            if self.input_index == self.input.len() {
                if self.read_cursor.0 < self.byte_len {
                    self.read_more()?;
                    continue;
                }
                return self.finish_line(ByteOffset(self.byte_len)).map(Some);
            }

            let input_base = self
                .input_base
                .checked_add(self.input_index as u64)
                .ok_or(SyntaxError::OffsetOverflow)?;
            let unread = &self.input[self.input_index..];
            if let Some(index) = unread
                .iter()
                .position(|byte| matches!(*byte, b'\n' | b'\r'))
            {
                if index > 0 {
                    let text = std::str::from_utf8(&unread[..index])
                        .map_err(|_| SyntaxError::InvalidUtf8(input_base))?;
                    self.builder.push(text, self.revision, self.backend)?;
                    self.input_index += index;
                }
                if unread[index] == b'\r'
                    && index + 1 == unread.len()
                    && self.read_cursor.0 < self.byte_len
                {
                    self.read_more()?;
                    continue;
                }
                let delimiter_len =
                    if unread[index] == b'\r' && unread.get(index + 1) == Some(&b'\n') {
                        2
                    } else {
                        1
                    };
                self.input_index += delimiter_len;
                let next_line_base = self
                    .input_base
                    .checked_add(self.input_index as u64)
                    .ok_or(SyntaxError::OffsetOverflow)?;
                return self.finish_line(next_line_base).map(Some);
            }

            let valid_len = utf8_prefix_len(unread, input_base)?;
            if valid_len > 0 {
                let text = std::str::from_utf8(&unread[..valid_len])
                    .map_err(|_| SyntaxError::InvalidUtf8(input_base))?;
                self.builder.push(text, self.revision, self.backend)?;
                self.input_index += valid_len;
            }
            if self.read_cursor.0 < self.byte_len {
                self.read_more()?;
                continue;
            }
            if self.input_index < self.input.len() {
                return Err(SyntaxError::InvalidUtf8(input_base));
            }
            return self.finish_line(ByteOffset(self.byte_len)).map(Some);
        }
    }

    /// Appends the next contiguous block while preserving any unconsumed boundary bytes.
    fn read_more(&mut self) -> Result<(), SyntaxError> {
        if self.input_index > 0 {
            let consumed =
                u64::try_from(self.input_index).map_err(|_| SyntaxError::OffsetOverflow)?;
            self.input.drain(..self.input_index);
            self.input_base = self
                .input_base
                .checked_add(consumed)
                .ok_or(SyntaxError::OffsetOverflow)?;
            self.input_index = 0;
        }
        if self.read_cursor.0 >= self.byte_len {
            return Ok(());
        }
        let end = ByteOffset(
            self.read_cursor
                .0
                .saturating_add(STREAM_READ_BYTES)
                .min(self.byte_len),
        );
        let bytes = self.source.read_range(self.read_cursor, end)?;
        let requested = usize::try_from(end.0.saturating_sub(self.read_cursor.0))
            .map_err(|_| SyntaxError::OffsetOverflow)?;
        let received = bytes.len().min(requested);
        if received == 0 {
            return Err(SyntaxError::EmptySourceRead(self.read_cursor));
        }
        let received_u64 = u64::try_from(received).map_err(|_| SyntaxError::OffsetOverflow)?;
        self.read_cursor = self
            .read_cursor
            .checked_add(received_u64)
            .ok_or(SyntaxError::OffsetOverflow)?;
        self.input.extend_from_slice(&bytes[..received]);
        Ok(())
    }

    /// Finishes the current line and seeds the next builder with its outgoing lexer state.
    fn finish_line(
        &mut self,
        next_line_base: ByteOffset,
    ) -> Result<(u64, CachedLine), SyntaxError> {
        let line_number = self.next_line;
        let cached = self
            .builder
            .finish(self.revision, self.syntax_generation, self.backend)?;
        self.state = cached.state_out;
        self.next_line = self.next_line.saturating_add(1);
        self.builder.reset(next_line_base, self.state);
        Ok((line_number, cached))
    }
}

/// Holds one line's bounded read window and emitted fragments, never a document-sized line vector.
struct LineBuilder {
    pending_base: ByteOffset,
    state_in: LexerState,
    state: LexerState,
    pending: Vec<u8>,
    segments: Vec<LineHighlight>,
    source_hash: u64,
    source_len: u64,
}

impl LineBuilder {
    /// Creates an empty line builder with the preceding line's outgoing lexer state.
    fn new(line_base: ByteOffset, state_in: LexerState) -> Self {
        Self {
            pending_base: line_base,
            state_in,
            state: state_in,
            pending: Vec::with_capacity(MAX_FRAGMENT_READ_BYTES),
            segments: Vec::new(),
            source_hash: 0xcbf2_9ce4_8422_2325_u64,
            source_len: 0,
        }
    }

    /// Appends contiguous line bytes and only tokenizes full windows when more input is known to follow.
    fn push(
        &mut self,
        text: &str,
        revision: DocumentRevision,
        backend: &dyn SyntaxBackend,
    ) -> Result<(), SyntaxError> {
        let bytes = text.as_bytes();
        let added = u64::try_from(bytes.len()).map_err(|_| SyntaxError::OffsetOverflow)?;
        self.source_len = self.source_len.saturating_add(added);
        let mut cursor = 0_usize;
        while cursor < bytes.len() {
            let room = MAX_FRAGMENT_READ_BYTES.saturating_sub(self.pending.len());
            if room == 0 {
                self.flush_prefix(MAX_FRAGMENT_READ_BYTES, false, revision, backend)?;
                continue;
            }
            let count = room.min(bytes.len().saturating_sub(cursor));
            self.pending
                .extend_from_slice(&bytes[cursor..cursor.saturating_add(count)]);
            cursor = cursor.saturating_add(count);
            if cursor < bytes.len() && self.pending.len() == MAX_FRAGMENT_READ_BYTES {
                self.flush_prefix(MAX_FRAGMENT_READ_BYTES, false, revision, backend)?;
            }
        }
        Ok(())
    }

    /// Resets line metadata while retaining the stream's bounded scratch buffer capacity.
    fn reset(&mut self, line_base: ByteOffset, state_in: LexerState) {
        self.pending_base = line_base;
        self.state_in = state_in;
        self.state = state_in;
        self.pending.clear();
        self.segments.clear();
        self.source_hash = 0xcbf2_9ce4_8422_2325_u64;
        self.source_len = 0;
    }

    /// Flushes the final fragment only after the stream has observed a line delimiter or EOF.
    fn finish(
        &mut self,
        revision: DocumentRevision,
        syntax_generation: u64,
        backend: &dyn SyntaxBackend,
    ) -> Result<CachedLine, SyntaxError> {
        while self.pending.len() > MAX_FRAGMENT_READ_BYTES {
            self.flush_prefix(MAX_FRAGMENT_READ_BYTES, false, revision, backend)?;
        }
        if self.pending.is_empty() {
            self.flush_prefix(0, true, revision, backend)?;
        } else {
            let pending_len = self.pending.len();
            self.flush_prefix(pending_len, true, revision, backend)?;
        }
        Ok(CachedLine {
            segments: std::mem::take(&mut self.segments),
            state_in: self.state_in,
            state_out: self.state,
            source_hash: self.source_hash,
            source_len: self.source_len,
            syntax_generation,
        })
    }

    /// Tokenizes one stable UTF-8 prefix, retaining the same delimiter guard used by incremental slices.
    fn flush_prefix(
        &mut self,
        requested: usize,
        final_fragment: bool,
        revision: DocumentRevision,
        backend: &dyn SyntaxBackend,
    ) -> Result<(), SyntaxError> {
        let window_len = requested.min(self.pending.len());
        let valid_len = utf8_prefix_len(&self.pending[..window_len], self.pending_base)?;
        if final_fragment && valid_len < window_len {
            return Err(SyntaxError::InvalidUtf8(self.pending_base));
        }
        let fragment_len = stable_fragment_len(&self.pending[..valid_len], final_fragment)?;
        if requested > 0 && fragment_len == 0 {
            return Err(SyntaxError::EmptySourceRead(self.pending_base));
        }
        let fragment = std::str::from_utf8(&self.pending[..fragment_len])
            .map_err(|_| SyntaxError::InvalidUtf8(self.pending_base))?;
        self.source_hash = hash_bytes(self.source_hash, fragment.as_bytes());
        let line_base = self.pending_base;
        let mut spans = Vec::new();
        let state_out = backend.tokenize_fragment(fragment, self.state, &mut spans, final_fragment);
        cap_spans(&mut spans, fragment.len());
        self.segments.push(LineHighlight {
            line_base,
            revision,
            state_in: self.state,
            state_out,
            spans,
        });
        self.state = state_out;
        self.pending.drain(..fragment_len);
        let consumed = u64::try_from(fragment_len).map_err(|_| SyntaxError::OffsetOverflow)?;
        self.pending_base = self
            .pending_base
            .checked_add(consumed)
            .ok_or(SyntaxError::OffsetOverflow)?;
        Ok(())
    }
}

/// Tokenizes one logical line as independently based bounded fragments.
#[allow(
    dead_code,
    reason = "Retained as the bounded single-line path for internal syntax callers."
)]
pub(super) fn tokenize_line(
    source: &(impl SyntaxSource + ?Sized),
    backend: &dyn SyntaxBackend,
    line: u64,
    state_in: LexerState,
    revision: DocumentRevision,
    syntax_generation: u64,
) -> Result<CachedLine, SyntaxError> {
    let (line_start, line_end) = source.line_range(line)?;
    let mut cursor = line_start;
    let mut state = state_in;
    let mut source_hash = 0xcbf2_9ce4_8422_2325_u64;
    let source_len = line_end.0.saturating_sub(line_start.0);
    let mut segments = Vec::new();
    if cursor == line_end {
        let mut spans = Vec::new();
        let state_out = backend.tokenize_fragment("", state, &mut spans, true);
        segments.push(LineHighlight {
            line_base: line_start,
            revision,
            state_in,
            state_out,
            spans,
        });
        return Ok(CachedLine {
            segments,
            state_in,
            state_out,
            source_hash,
            source_len,
            syntax_generation,
        });
    }
    while cursor < line_end {
        let remaining = usize::try_from(line_end.0.saturating_sub(cursor.0))
            .unwrap_or(usize::MAX)
            .min(usize::from(u16::MAX) * 4);
        let requested = remaining.min(MAX_FRAGMENT_READ_BYTES);
        let request_end = ByteOffset(cursor.0.saturating_add(requested as u64).min(line_end.0));
        let bytes = source.read_range(cursor, request_end)?;
        if bytes.is_empty() {
            return Err(SyntaxError::EmptySourceRead(cursor));
        }
        let valid_len = utf8_prefix_len(&bytes, cursor)?;
        let is_final = cursor.0.saturating_add(valid_len as u64) >= line_end.0;
        let fragment_len = stable_fragment_len(&bytes[..valid_len], is_final)?;
        if fragment_len == 0 {
            return Err(SyntaxError::EmptySourceRead(cursor));
        }
        let fragment = std::str::from_utf8(&bytes[..fragment_len])
            .map_err(|_| SyntaxError::InvalidUtf8(cursor))?;
        source_hash = hash_bytes(source_hash, fragment.as_bytes());
        let fragment_end = ByteOffset(cursor.0.saturating_add(fragment_len as u64));
        let final_fragment = fragment_end == line_end;
        let mut spans = Vec::new();
        let state_out = backend.tokenize_fragment(fragment, state, &mut spans, final_fragment);
        cap_spans(&mut spans, fragment.len());
        segments.push(LineHighlight {
            line_base: cursor,
            revision,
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
        source_hash,
        source_len,
        syntax_generation,
    })
}

/// Returns a valid UTF-8 prefix length for one bounded source read.
pub(super) fn utf8_prefix_len(bytes: &[u8], base: ByteOffset) -> Result<usize, SyntaxError> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.len()),
        Err(error) if error.error_len().is_none() => Ok(error.valid_up_to()),
        Err(_) => Err(SyntaxError::InvalidUtf8(base)),
    }
}

/// Chooses a stable boundary that leaves delimiter and identifier continuation bytes for the next slice.
pub(super) fn stable_fragment_len(
    bytes: &[u8],
    final_fragment: bool,
) -> Result<usize, SyntaxError> {
    if final_fragment {
        return Ok(bytes.len());
    }
    let target = bytes.len().saturating_sub(DELIMITER_GUARD_BYTES);
    if target == 0 {
        return Ok(0);
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| SyntaxError::InvalidUtf8(ByteOffset::ZERO))?;
    let mut boundary = target.min(SAFE_FRAGMENT_BYTES);
    while boundary > 0 && !text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    while boundary > 0 {
        let previous = text[..boundary].chars().next_back();
        if previous.is_some_and(|character| {
            !character.is_alphanumeric() && character != '_' && character != '\u{200d}'
        }) {
            break;
        }
        boundary = boundary.saturating_sub(previous.map_or(1, char::len_utf8));
        while boundary > 0 && !text.is_char_boundary(boundary) {
            boundary -= 1;
        }
    }
    if boundary == 0 {
        return Ok(target.min(SAFE_FRAGMENT_BYTES));
    }
    Ok(boundary)
}

/// Caps each fragment's stored span output relative to its bounded input size.
pub(super) fn cap_spans(spans: &mut Vec<HighlightSpan>, input_bytes: usize) {
    let maximum = input_bytes.saturating_mul(12).min(64 * 1024) / size_of::<HighlightSpan>();
    spans.truncate(maximum);
}

/// Returns a valid line-relative span endpoint without narrowing an offset.
pub(super) fn shift_span_endpoint(value: u32, delta: i64) -> Option<u32> {
    let shifted = i64::from(value).checked_add(delta)?;
    u32::try_from(shifted).ok()
}

/// Rebuilds a shifted span list and removes overlap with the current typed interval.
pub(super) fn shift_spans_for_edit(
    segments: &mut [LineHighlight],
    start: u32,
    end: u32,
    inserted: u32,
) {
    let delta = i64::from(inserted) - i64::from(end.saturating_sub(start));
    for segment in segments {
        let mut shifted = Vec::with_capacity(segment.spans.len());
        for span in segment.spans.iter().copied() {
            if span.end_byte <= start {
                shifted.push(span);
            } else if span.start_byte >= end {
                if let (Some(new_start), Some(new_end)) = (
                    shift_span_endpoint(span.start_byte, delta),
                    shift_span_endpoint(span.end_byte, delta),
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
