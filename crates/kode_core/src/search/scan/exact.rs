// @author kongweiguang

//! Exact whole-document regex scanning for inputs within the shared size budget.

use std::io::{Read, Seek, SeekFrom};
use std::mem::size_of;

use kode_buffer::{
    BufferError, CancelToken as BufferCancelToken, TextBuffer,
    search::{SearchError as BufferSearchError, SearchMatch, SearchQuery as BufferSearchQuery},
};

use super::super::types::{
    CancelToken, SearchHit, SearchModeNotice, SearchQuery, SearchTruncationReason,
};
use super::window::{advance_position, is_whole_word};
use super::{FileScan, FileSkip, MAX_EXACT_REGEX_BYTES, completed, mode_notice_file, skipped};

/// Searches one complete logical document so regex anchors and long matches see real edges only.
pub(super) fn scan_exact<R: Read + Seek + ?Sized>(
    reader: &mut R,
    path: &str,
    query: &SearchQuery,
    remaining_hits: usize,
    remaining_bytes: usize,
    cancel: &CancelToken,
) -> FileScan {
    let logical_len = match source_len(reader) {
        Ok(length) => length,
        Err(skip) => return skipped(skip),
    };
    if logical_len > MAX_EXACT_REGEX_BYTES {
        return mode_notice_file(SearchModeNotice::RegexSizeLimitExceeded {
            path: String::from(path),
            file_bytes: logical_len,
            limit: MAX_EXACT_REGEX_BYTES,
        });
    }
    let bytes = match read_exact_bytes(reader, logical_len, cancel) {
        Ok(bytes) => bytes,
        Err(skip) => return skipped(skip),
    };
    if bytes.contains(&0) {
        return skipped(FileSkip::Binary);
    }
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(_) => return skipped(FileSkip::InvalidUtf8),
    };
    let buffer = match TextBuffer::new(text) {
        Ok(buffer) => buffer,
        Err(_) => return skipped(FileSkip::InvalidUtf8),
    };
    let kernel_query = BufferSearchQuery::Regex {
        pattern: query.pattern.clone(),
        case_sensitive: query.case_sensitive,
    };
    let matches = match kernel_query.find_all_checked(
        &buffer,
        buffer.revision(),
        &BufferCancelToken::new(),
    ) {
        Ok(matches) => matches,
        Err(BufferSearchError::RegexSizeLimitExceeded {
            document_bytes,
            limit,
        }) => {
            return mode_notice_file(SearchModeNotice::RegexSizeLimitExceeded {
                path: String::from(path),
                file_bytes: document_bytes,
                limit,
            });
        }
        Err(BufferSearchError::Buffer(BufferError::Cancelled)) => {
            return skipped(FileSkip::Cancelled);
        }
        Err(_) => return skipped(FileSkip::InvalidUtf8),
    };
    collect_hits(
        text,
        matches,
        path,
        query,
        remaining_hits,
        remaining_bytes,
        cancel,
    )
}

/// Returns the logical length and rewinds the already validated reader.
fn source_len<R: Seek + ?Sized>(reader: &mut R) -> Result<u64, FileSkip> {
    let length = reader
        .seek(SeekFrom::End(0))
        .map_err(|_| FileSkip::Unreadable)?;
    reader
        .seek(SeekFrom::Start(0))
        .map_err(|_| FileSkip::Unreadable)?;
    Ok(length)
}

/// Reads exactly the validated length with bounded memory and cooperative cancellation.
fn read_exact_bytes<R: Read + ?Sized>(
    reader: &mut R,
    logical_len: u64,
    cancel: &CancelToken,
) -> Result<Vec<u8>, FileSkip> {
    let capacity = usize::try_from(logical_len).map_err(|_| FileSkip::Unreadable)?;
    let mut bytes = Vec::with_capacity(capacity);
    let mut chunk = vec![0_u8; 64 * 1024];
    while bytes.len() < capacity {
        if cancel.is_cancelled() {
            return Err(FileSkip::Cancelled);
        }
        let wanted = (capacity - bytes.len()).min(chunk.len());
        match reader.read(&mut chunk[..wanted]) {
            Ok(0) => return Err(FileSkip::Unreadable),
            Ok(count) => bytes.extend_from_slice(&chunk[..count]),
            Err(_) => return Err(FileSkip::Unreadable),
        }
    }
    Ok(bytes)
}

/// Converts exact kernel matches into bounded hits with document-wide locations.
fn collect_hits(
    text: &str,
    matches: Vec<SearchMatch>,
    path: &str,
    query: &SearchQuery,
    remaining_hits: usize,
    remaining_bytes: usize,
    cancel: &CancelToken,
) -> FileScan {
    let mut hits = Vec::new();
    let mut retained_bytes = 0_usize;
    let mut line = 1_u64;
    let mut column = 1_u64;
    let mut cursor = 0_usize;
    for found in matches {
        if cancel.is_cancelled() {
            return skipped(FileSkip::Cancelled);
        }
        let Ok(start) = usize::try_from(found.start().0) else {
            continue;
        };
        let Ok(end) = usize::try_from(found.end().0) else {
            continue;
        };
        if start < cursor || end < start || end > text.len() {
            continue;
        }
        if query.whole_word && !is_whole_word(text.as_bytes(), start, end, None, true) {
            continue;
        }
        advance_position(&text.as_bytes()[cursor..start], &mut line, &mut column);
        cursor = start;
        if hits.len() >= query.max_results_per_file {
            return completed(hits, Some(SearchTruncationReason::PerFileHitLimit));
        }
        if hits.len() >= remaining_hits {
            return completed(hits, Some(SearchTruncationReason::HitLimit));
        }
        let Some(matched_text) = text.get(start..end) else {
            continue;
        };
        let payload_bytes = size_of::<SearchHit>()
            .saturating_add(path.len())
            .saturating_add(matched_text.len());
        if payload_bytes > remaining_bytes.saturating_sub(retained_bytes) {
            return completed(hits, Some(SearchTruncationReason::ByteLimit));
        }
        let (snippet, snippet_match_bytes) =
            super::super::snippet::extract_snippet_from_buffer(text, start, end);
        hits.push(SearchHit {
            path: String::from(path),
            line,
            column,
            matched_text: String::from(matched_text),
            snippet,
            snippet_match_bytes,
        });
        retained_bytes = retained_bytes.saturating_add(payload_bytes);
    }
    completed(hits, None)
}
