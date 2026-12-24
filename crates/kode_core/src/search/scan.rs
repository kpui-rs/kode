// @author kongweiguang

//! File validation and dirty-snapshot selection for global search.

mod exact;
mod window;

use std::io::{Cursor, Read, Seek, SeekFrom};

use super::engine::SearchSource;
use super::types::{SearchHit, SearchMode, SearchModeNotice, SearchQuery, SearchTruncationReason};
use super::walk::SearchFile;
use exact::scan_exact;
use window::scan_windows;

/// Maximum logical UTF-8 bytes for exact full-document regex in workspace search.
pub(super) const MAX_EXACT_REGEX_BYTES: u64 = 8 * 1024 * 1024;

const VALIDATION_CHUNK_BYTES: usize = 64 * 1024;

/// Per-file result and failure details accumulated before any hit is published.
pub(super) struct FileScan {
    pub(super) hits: Vec<SearchHit>,
    pub(super) truncation_reason: Option<SearchTruncationReason>,
    pub(super) skip: Option<FileSkip>,
    pub(super) dirty_revision: Option<u64>,
    pub(super) mode_notices: Vec<SearchModeNotice>,
}

/// File-level condition counted in generation completion metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FileSkip {
    Binary,
    InvalidUtf8,
    Unreadable,
    Cancelled,
}

/// Reads and searches a file or its immutable dirty overlay without retaining whole disk files.
pub(super) fn scan_candidate(
    source: &dyn SearchSource,
    file: &SearchFile,
    query: &SearchQuery,
    remaining_hits: usize,
    remaining_bytes: usize,
    cancel: &super::types::CancelToken,
) -> FileScan {
    if let Some(snapshot) = source.dirty_snapshot(&file.path) {
        let logical_len = u64::try_from(snapshot.content().len()).unwrap_or(u64::MAX);
        if logical_len > query.max_file_bytes {
            return truncated_file(SearchTruncationReason::FileSizeLimit);
        }
        // Regex above the exact budget must never silently return truncated results.
        if query.mode() == SearchMode::Regex && logical_len > MAX_EXACT_REGEX_BYTES {
            return mode_notice_file(SearchModeNotice::RegexSizeLimitExceeded {
                path: file.path.clone(),
                file_bytes: logical_len,
                limit: MAX_EXACT_REGEX_BYTES,
            });
        }
        let mut reader = Cursor::new(snapshot.content().as_bytes());
        let mut result = scan_reader(
            &mut reader,
            &file.path,
            query,
            remaining_hits,
            remaining_bytes,
            cancel,
        );
        result.dirty_revision = Some(snapshot.revision());
        return result;
    }
    if file.len > query.max_file_bytes {
        return truncated_file(SearchTruncationReason::FileSizeLimit);
    }
    // Regex above the exact budget surfaces an explicit notice instead of silent truncation.
    if query.mode() == SearchMode::Regex && file.len > MAX_EXACT_REGEX_BYTES {
        return mode_notice_file(SearchModeNotice::RegexSizeLimitExceeded {
            path: file.path.clone(),
            file_bytes: file.len,
            limit: MAX_EXACT_REGEX_BYTES,
        });
    }
    let mut reader = match source.open_file_for_search(&file.path) {
        Ok(reader) => reader,
        Err(_) => return skipped(FileSkip::Unreadable),
    };
    scan_reader(
        reader.as_mut(),
        &file.path,
        query,
        remaining_hits,
        remaining_bytes,
        cancel,
    )
}

/// Validates one file in a first pass, then searches it in bounded overlapping windows.
fn scan_reader<R: Read + Seek + ?Sized>(
    reader: &mut R,
    path: &str,
    query: &SearchQuery,
    remaining_hits: usize,
    remaining_bytes: usize,
    cancel: &super::types::CancelToken,
) -> FileScan {
    match validate_reader(reader, query.max_file_bytes, cancel) {
        Ok(()) => {}
        Err(ValidationFailure::Binary) => return skipped(FileSkip::Binary),
        Err(ValidationFailure::InvalidUtf8) => return skipped(FileSkip::InvalidUtf8),
        Err(ValidationFailure::TooLarge) => {
            return truncated_file(SearchTruncationReason::FileSizeLimit);
        }
        Err(ValidationFailure::Unreadable) => return skipped(FileSkip::Unreadable),
        Err(ValidationFailure::Cancelled) => return skipped(FileSkip::Cancelled),
    }
    if reader.seek(SeekFrom::Start(0)).is_err() {
        return skipped(FileSkip::Unreadable);
    }
    if query.mode() == SearchMode::Regex {
        scan_exact(reader, path, query, remaining_hits, remaining_bytes, cancel)
    } else {
        scan_windows(reader, path, query, remaining_hits, remaining_bytes, cancel)
    }
}

/// Incrementally rejects binary, invalid UTF-8, and explicitly oversized inputs.
fn validate_reader<R: Read + ?Sized>(
    reader: &mut R,
    max_file_bytes: u64,
    cancel: &super::types::CancelToken,
) -> Result<(), ValidationFailure> {
    let mut bytes = vec![0_u8; VALIDATION_CHUNK_BYTES];
    let mut utf8_tail = Vec::with_capacity(4);
    let mut total = 0_u64;
    loop {
        if cancel.is_cancelled() {
            return Err(ValidationFailure::Cancelled);
        }
        let count = reader
            .read(&mut bytes)
            .map_err(|_| ValidationFailure::Unreadable)?;
        if count == 0 {
            return if utf8_tail.is_empty() {
                Ok(())
            } else {
                Err(ValidationFailure::InvalidUtf8)
            };
        }
        total = total.saturating_add(count as u64);
        if total > max_file_bytes {
            return Err(ValidationFailure::TooLarge);
        }
        let chunk = &bytes[..count];
        if chunk.contains(&0) {
            return Err(ValidationFailure::Binary);
        }
        if utf8_tail.is_empty() {
            if let Err(error) = std::str::from_utf8(chunk) {
                if error.error_len().is_some() {
                    return Err(ValidationFailure::InvalidUtf8);
                }
                utf8_tail.extend_from_slice(&chunk[error.valid_up_to()..]);
            }
        } else {
            utf8_tail.extend_from_slice(chunk);
            match std::str::from_utf8(&utf8_tail) {
                Ok(_) => utf8_tail.clear(),
                Err(error) if error.error_len().is_some() => {
                    return Err(ValidationFailure::InvalidUtf8);
                }
                Err(error) => {
                    let tail = utf8_tail[error.valid_up_to()..].to_vec();
                    if tail.len() > 3 {
                        return Err(ValidationFailure::InvalidUtf8);
                    }
                    utf8_tail = tail;
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ValidationFailure {
    Binary,
    InvalidUtf8,
    TooLarge,
    Unreadable,
    Cancelled,
}

/// Builds a completed per-file result with an optional retention stop reason.
fn completed(hits: Vec<SearchHit>, truncation_reason: Option<SearchTruncationReason>) -> FileScan {
    FileScan {
        hits,
        truncation_reason,
        skip: None,
        dirty_revision: None,
        mode_notices: Vec::new(),
    }
}

/// Builds a file-level retention stop without allocating a result vector.
fn truncated_file(reason: SearchTruncationReason) -> FileScan {
    completed(Vec::new(), Some(reason))
}

/// Builds a skipped-file result without retaining any hits.
fn skipped(skip: FileSkip) -> FileScan {
    FileScan {
        hits: Vec::new(),
        truncation_reason: None,
        skip: Some(skip),
        dirty_revision: None,
        mode_notices: Vec::new(),
    }
}

/// Builds a file result carrying only an explicit mode notice and no hits.
fn mode_notice_file(notice: SearchModeNotice) -> FileScan {
    FileScan {
        hits: Vec::new(),
        truncation_reason: None,
        skip: None,
        dirty_revision: None,
        mode_notices: vec![notice],
    }
}
