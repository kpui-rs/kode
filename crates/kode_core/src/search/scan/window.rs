// @author kongweiguang

//! Shared-kernel matching over bounded, overlapping UTF-8 windows.

use std::io::Read;
use std::mem::size_of;

use kode_buffer::{
    CancelToken as BufferCancelToken, TextBuffer, search::SearchQuery as BufferSearchQuery,
};

use super::super::types::{SearchHit, SearchMode, SearchQuery, SearchTruncationReason};
use super::{FileScan, FileSkip, completed, skipped, truncated_file};

const VALIDATION_CHUNK_BYTES: usize = 64 * 1024;
const SEARCH_CORE_BYTES: usize = 128 * 1024;
const SEARCH_OVERLAP_BYTES: usize = 64 * 1024;

/// Position and overlap state carried from one window to the next.
struct WindowState {
    line: u64,
    column: u64,
    previous_byte: Option<u8>,
    next_allowed_offset: u64,
    core_start_offset: u64,
    hits: Vec<SearchHit>,
    retained_bytes: usize,
    file_hit_count: usize,
}

impl WindowState {
    /// Creates counters at the first byte of one source file.
    fn new() -> Self {
        Self {
            line: 1,
            column: 1,
            previous_byte: None,
            next_allowed_offset: 0,
            core_start_offset: 0,
            hits: Vec::new(),
            retained_bytes: 0,
            file_hit_count: 0,
        }
    }
}

/// Immutable inputs shared by each bounded window pass.
#[derive(Clone, Copy)]
struct WindowRequest<'a> {
    path: &'a str,
    query: &'a SearchQuery,
    kernel_query: &'a BufferSearchQuery,
    remaining_hits: usize,
    remaining_bytes: usize,
    cancel: &'a super::super::types::CancelToken,
}

/// Reads bounded chunks and asks the shared `kode_buffer::search` kernel for every match.
pub(super) fn scan_windows<R: Read + ?Sized>(
    reader: &mut R,
    path: &str,
    query: &SearchQuery,
    remaining_hits: usize,
    remaining_bytes: usize,
    cancel: &super::super::types::CancelToken,
) -> FileScan {
    let kernel_query = kernel_query(query);
    let request = WindowRequest {
        path,
        query,
        kernel_query: &kernel_query,
        remaining_hits,
        remaining_bytes,
        cancel,
    };
    let target = SEARCH_CORE_BYTES + SEARCH_OVERLAP_BYTES + 4;
    let mut buffer = Vec::with_capacity(target);
    let mut state = WindowState::new();
    let mut eof = false;
    let mut bytes_read = 0_u64;
    loop {
        if cancel.is_cancelled() {
            return skipped(FileSkip::Cancelled);
        }
        if !eof && buffer.len() < target {
            match fill_window(
                reader,
                &mut buffer,
                target,
                query.max_file_bytes,
                &mut bytes_read,
                cancel,
            ) {
                FillResult::Filled => {}
                FillResult::End => eof = true,
                FillResult::Cancelled => return skipped(FileSkip::Cancelled),
                FillResult::Binary => return skipped(FileSkip::Binary),
                FillResult::TooLarge => {
                    return truncated_file(SearchTruncationReason::FileSizeLimit);
                }
                FillResult::Unreadable => return skipped(FileSkip::Unreadable),
            }
        }
        if buffer.is_empty() {
            break;
        }
        let mut core_len = buffer.len().min(SEARCH_CORE_BYTES);
        while core_len > 0 && std::str::from_utf8(&buffer[..core_len]).is_err() {
            core_len -= 1;
        }
        if core_len == 0 {
            return skipped(FileSkip::InvalidUtf8);
        }
        let mut window_len = buffer
            .len()
            .min(core_len.saturating_add(SEARCH_OVERLAP_BYTES + 4));
        while window_len > core_len && std::str::from_utf8(&buffer[..window_len]).is_err() {
            window_len -= 1;
        }
        let window = match std::str::from_utf8(&buffer[..window_len]) {
            Ok(window) => window,
            Err(_) => return skipped(FileSkip::InvalidUtf8),
        };
        match process_window(window, core_len, eof, request, &mut state) {
            Ok(Some(reason)) => return completed(state.hits, Some(reason)),
            Ok(None) => {}
            Err(reason) => return skipped(reason),
        }
        buffer.drain(..core_len);
    }
    completed(state.hits, None)
}

/// Runs the shared kernel for one already validated UTF-8 window.
fn window_matches(
    window: &str,
    kernel_query: &BufferSearchQuery,
) -> Result<Vec<kode_buffer::SearchMatch>, FileSkip> {
    let buffer = TextBuffer::new(window).map_err(|_| FileSkip::InvalidUtf8)?;
    kernel_query
        .find_all(&buffer, buffer.revision(), &BufferCancelToken::new())
        .map_err(|_| FileSkip::InvalidUtf8)
}

/// Appends one bounded search hit with precomputed worker snippet to `state`.
fn push_window_hit(
    state: &mut WindowState,
    path: &str,
    matched_text: &str,
    snippet: std::sync::Arc<str>,
    snippet_match_bytes: core::ops::Range<usize>,
    payload_bytes: usize,
) {
    state.hits.push(SearchHit {
        path: path.to_owned(),
        line: state.line,
        column: state.column,
        matched_text: matched_text.to_owned(),
        snippet,
        snippet_match_bytes,
    });
    state.retained_bytes = state.retained_bytes.saturating_add(payload_bytes);
    state.file_hit_count = state.file_hit_count.saturating_add(1);
}

/// Searches one UTF-8 window and updates locations, overlap state, and bounded hit storage.
fn process_window(
    window: &str,
    core_len: usize,
    eof: bool,
    request: WindowRequest<'_>,
    state: &mut WindowState,
) -> Result<Option<SearchTruncationReason>, FileSkip> {
    let WindowRequest {
        path,
        query,
        kernel_query,
        remaining_hits,
        remaining_bytes,
        cancel,
    } = request;
    let matches = window_matches(window, kernel_query)?;
    let mut cursor = 0_usize;
    for found in matches {
        if cancel.is_cancelled() {
            return Err(FileSkip::Cancelled);
        }
        let Ok(start) = usize::try_from(found.start().0) else {
            continue;
        };
        let Ok(end) = usize::try_from(found.end().0) else {
            continue;
        };
        if start > core_len || end < start || end > window.len() {
            continue;
        }
        // Defer matches starting at the core boundary to the next window, except at EOF
        // where a zero-length match at the exact end must still be emitted.
        if start == core_len && !(eof && end == start) {
            continue;
        }
        let absolute_start = state.core_start_offset.saturating_add(start as u64);
        if absolute_start < state.next_allowed_offset {
            continue;
        }
        if query.whole_word
            && !is_whole_word(window.as_bytes(), start, end, state.previous_byte, eof)
        {
            continue;
        }
        advance_position(
            &window.as_bytes()[cursor..start],
            &mut state.line,
            &mut state.column,
        );
        cursor = start;
        if state.file_hit_count >= query.max_results_per_file {
            return Ok(Some(SearchTruncationReason::PerFileHitLimit));
        }
        if state.hits.len() >= remaining_hits {
            return Ok(Some(SearchTruncationReason::HitLimit));
        }
        let Some(matched_text) = window.get(start..end) else {
            continue;
        };
        let payload_bytes = size_of::<SearchHit>()
            .saturating_add(path.len())
            .saturating_add(matched_text.len());
        if payload_bytes > remaining_bytes.saturating_sub(state.retained_bytes) {
            return Ok(Some(SearchTruncationReason::ByteLimit));
        }
        let (snippet, snippet_match_bytes) =
            super::super::snippet::extract_snippet_from_buffer(window, start, end);
        push_window_hit(state, path, matched_text, snippet, snippet_match_bytes, payload_bytes);
        // Advance past zero-length matches by one UTF-8 scalar to guarantee progress.
        state.next_allowed_offset = if end > start {
            state.core_start_offset.saturating_add(end as u64)
        } else {
            state
                .core_start_offset
                .saturating_add(next_char_boundary(window, start) as u64)
        };
    }
    advance_position(
        &window.as_bytes()[cursor..core_len],
        &mut state.line,
        &mut state.column,
    );
    state.previous_byte = window.as_bytes().get(core_len.wrapping_sub(1)).copied();
    state.core_start_offset = state.core_start_offset.saturating_add(core_len as u64);
    Ok(None)
}

/// Creates the matching request passed directly to the shared buffer kernel.
fn kernel_query(query: &SearchQuery) -> BufferSearchQuery {
    match query.mode() {
        SearchMode::Literal => BufferSearchQuery::Literal {
            needle: query.pattern.clone(),
            case_sensitive: query.case_sensitive,
        },
        SearchMode::Regex => BufferSearchQuery::Regex {
            pattern: query.pattern.clone(),
            case_sensitive: query.case_sensitive,
        },
    }
}

/// Reads until a complete bounded window is ready or end-of-file is reached.
fn fill_window<R: Read + ?Sized>(
    reader: &mut R,
    buffer: &mut Vec<u8>,
    target: usize,
    max_file_bytes: u64,
    bytes_read: &mut u64,
    cancel: &super::super::types::CancelToken,
) -> FillResult {
    let mut chunk = vec![0_u8; VALIDATION_CHUNK_BYTES];
    while buffer.len() < target {
        if cancel.is_cancelled() {
            return FillResult::Cancelled;
        }
        let read_limit = target.saturating_sub(buffer.len()).min(chunk.len()).min(
            usize::try_from(max_file_bytes.saturating_sub(*bytes_read).saturating_add(1))
                .unwrap_or(usize::MAX),
        );
        match reader.read(&mut chunk[..read_limit]) {
            Ok(0) => return FillResult::End,
            Ok(count) => {
                *bytes_read = bytes_read.saturating_add(count as u64);
                if *bytes_read > max_file_bytes {
                    return FillResult::TooLarge;
                }
                if chunk[..count].contains(&0) {
                    return FillResult::Binary;
                }
                buffer.extend_from_slice(&chunk[..count]);
            }
            Err(_) => return FillResult::Unreadable,
        }
    }
    FillResult::Filled
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FillResult {
    Filled,
    End,
    Binary,
    TooLarge,
    Cancelled,
    Unreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EdgeByte {
    FileBoundary,
    Byte(u8),
    Unknown,
}

/// Applies the existing identifier-like word-boundary rule at both match edges.
pub(super) fn is_whole_word(
    bytes: &[u8],
    start: usize,
    end: usize,
    previous_byte: Option<u8>,
    at_file_end: bool,
) -> bool {
    let previous = if start == 0 {
        previous_byte.map_or(EdgeByte::FileBoundary, EdgeByte::Byte)
    } else {
        EdgeByte::Byte(bytes[start - 1])
    };
    let next = if end < bytes.len() {
        EdgeByte::Byte(bytes[end])
    } else if at_file_end {
        EdgeByte::FileBoundary
    } else {
        EdgeByte::Unknown
    };
    !edge_is_word(previous) && !edge_is_word(next)
}

/// Returns whether a known or unknown adjacent byte belongs to an identifier-like word.
fn edge_is_word(edge: EdgeByte) -> bool {
    match edge {
        EdgeByte::FileBoundary => false,
        EdgeByte::Byte(byte) => byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii(),
        EdgeByte::Unknown => true,
    }
}

/// Returns the next UTF-8 scalar boundary strictly after `offset`.
fn next_char_boundary(text: &str, offset: usize) -> usize {
    if offset >= text.len() {
        return text.len();
    }
    let mut next = offset + 1;
    while next < text.len() && !text.is_char_boundary(next) {
        next += 1;
    }
    next
}

/// Advances one-based byte line and column counters over consumed UTF-8 bytes.
pub(super) fn advance_position(bytes: &[u8], line: &mut u64, column: &mut u64) {
    for byte in bytes {
        if *byte == b'\n' {
            *line = line.saturating_add(1);
            *column = 1;
        } else {
            *column = column.saturating_add(1);
        }
    }
}
