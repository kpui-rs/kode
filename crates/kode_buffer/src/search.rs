// @author kongweiguang

//! Cancellable literal and full regular-expression search over document snapshots.

mod error;

#[cfg(test)]
mod tests;

pub use error::SearchError;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use regex_automata::meta::Regex;

use crate::{
    BufferError, ByteOffset, DocumentRevision, Edit, EditTransaction, TextBuffer, UndoTree,
};

/// Maximum logical text size for exact full-document regular-expression search.
pub const MAX_EXACT_REGEX_BYTES: u64 = 8 * 1024 * 1024;

/// Maximum number of matches accepted by one replace-all operation.
pub const MAX_REPLACE_MATCHES: usize = 100_000;

/// Maximum retained output bytes for one replace-all operation.
pub const MAX_REPLACE_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

const SEARCH_WINDOW_BYTES: u64 = 64 * 1024;
const REGEX_OVERLAP_BYTES: u64 = 64 * 1024;

/// Shared cancellation flag for background search tasks.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// Creates a fresh uncancelled token.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation of all clones of this token.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Returns whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Direction used to select one match from a search query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchDirection {
    Forward,
    Backward,
}

/// Search request with literal or regular-expression matching.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchQuery {
    /// Substring search.
    Literal {
        /// Needle text.
        needle: String,
        /// Match letter case exactly.
        case_sensitive: bool,
    },
    /// Full Unicode regular-expression search.
    Regex {
        /// Pattern text.
        pattern: String,
        /// Match letter case exactly.
        case_sensitive: bool,
    },
}

/// One match tied to the revision that produced it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    revision: DocumentRevision,
    start: ByteOffset,
    end: ByteOffset,
}

impl SearchMatch {
    /// Returns the matching document revision.
    #[must_use]
    pub const fn revision(self) -> DocumentRevision {
        self.revision
    }

    /// Returns the match start byte offset.
    #[must_use]
    pub const fn start(self) -> ByteOffset {
        self.start
    }

    /// Returns the match end byte offset.
    #[must_use]
    pub const fn end(self) -> ByteOffset {
        self.end
    }
}

impl SearchQuery {
    /// Finds all matches in ascending document order, checking cancellation and revision freshness.
    ///
    /// Regular-expression queries on documents at or below [`MAX_EXACT_REGEX_BYTES`] run one
    /// exact full-document pass so multiline patterns and zero-length advances are correct.
    /// Larger explicit regex queries are rejected; literal queries retain streaming search.
    ///
    /// This compatibility entry point maps the typed size-limit failure to
    /// `BufferError::QueueFull`. Use [`SearchQuery::find_all_checked`] to retain its details.
    pub fn find_all(
        &self,
        buffer: &TextBuffer,
        revision: DocumentRevision,
        cancel: &CancelToken,
    ) -> Result<Vec<SearchMatch>, BufferError> {
        self.find_all_checked(buffer, revision, cancel)
            .map_err(SearchError::into_buffer_error)
    }

    /// Finds all matches while preserving an explicit oversized-regex error.
    pub fn find_all_checked(
        &self,
        buffer: &TextBuffer,
        revision: DocumentRevision,
        cancel: &CancelToken,
    ) -> Result<Vec<SearchMatch>, SearchError> {
        ensure_current(buffer, revision)?;
        if cancel.is_cancelled() {
            return Err(BufferError::Cancelled.into());
        }
        let found = match self {
            Self::Literal {
                needle,
                case_sensitive: true,
            } => literal_matches(buffer, needle, revision, cancel)?,
            Self::Literal {
                needle,
                case_sensitive: false,
            } => literal_regex_matches(
                buffer,
                &format!("(?i:{})", escape_regex(needle)),
                revision,
                cancel,
            )?,
            Self::Regex {
                pattern,
                case_sensitive: true,
            } => regex_matches(buffer, pattern, revision, cancel)?,
            Self::Regex {
                pattern,
                case_sensitive: false,
            } => regex_matches(buffer, &format!("(?i:{pattern})"), revision, cancel)?,
        };
        ensure_current(buffer, revision)?;
        Ok(found)
    }

    /// Finds the nearest match at or beyond `from` in the requested direction.
    pub fn find(
        &self,
        buffer: &TextBuffer,
        revision: DocumentRevision,
        from: ByteOffset,
        direction: SearchDirection,
        cancel: &CancelToken,
    ) -> Result<Option<SearchMatch>, BufferError> {
        let matches = self.find_all(buffer, revision, cancel)?;
        Ok(match direction {
            SearchDirection::Forward => matches.into_iter().find(|found| found.start >= from),
            SearchDirection::Backward => matches.into_iter().rev().find(|found| found.end <= from),
        })
    }

    /// Builds and applies a single undoable transaction replacing the supplied matches.
    pub fn replace_all(
        &self,
        buffer: &mut TextBuffer,
        matches: &[SearchMatch],
        replacement: &str,
    ) -> Result<EditTransaction, BufferError> {
        let transaction = replacement_transaction(buffer, matches, replacement)?;
        buffer.apply_transaction(&transaction)?;
        Ok(transaction)
    }

    /// Applies all replacements through one undo history entry.
    pub fn replace_all_with_history(
        &self,
        buffer: &mut TextBuffer,
        history: &mut UndoTree,
        matches: &[SearchMatch],
        replacement: &str,
    ) -> Result<EditTransaction, BufferError> {
        let transaction = replacement_transaction(buffer, matches, replacement)?;
        history.apply(buffer, transaction.clone())?;
        Ok(transaction)
    }
}

/// Escapes regex syntax so a literal needle can use Unicode-aware case folding.
fn escape_regex(literal: &str) -> String {
    let mut output = String::with_capacity(literal.len());
    for character in literal.chars() {
        if matches!(
            character,
            '\\' | '.'
                | '+'
                | '*'
                | '?'
                | '('
                | ')'
                | '|'
                | '['
                | ']'
                | '{'
                | '}'
                | '^'
                | '$'
                | '#'
        ) {
            output.push('\\');
        }
        output.push(character);
    }
    output
}

/// Creates one transaction after verifying every match belongs to the current revision.
fn replacement_transaction(
    buffer: &TextBuffer,
    matches: &[SearchMatch],
    replacement: &str,
) -> Result<EditTransaction, BufferError> {
    if matches.len() > MAX_REPLACE_MATCHES {
        return Err(BufferError::QueueFull);
    }
    let revision = buffer.revision();
    let mut edits = Vec::with_capacity(matches.len());
    let mut output_bytes = 0_usize;
    for found in matches {
        if found.revision != revision {
            return Err(BufferError::StaleRevision {
                expected: found.revision,
                actual: revision,
            });
        }
        output_bytes = output_bytes.saturating_add(replacement.len());
        if output_bytes > MAX_REPLACE_OUTPUT_BYTES {
            return Err(BufferError::QueueFull);
        }
        edits.push(Edit::new(found.start, found.end, replacement));
    }
    Ok(EditTransaction::new(revision, edits, None, None))
}

/// Rejects a search request after its document revision becomes stale.
fn ensure_current(buffer: &TextBuffer, expected: DocumentRevision) -> Result<(), BufferError> {
    if buffer.revision() == expected {
        Ok(())
    } else {
        Err(BufferError::StaleRevision {
            expected,
            actual: buffer.revision(),
        })
    }
}

/// Searches exact UTF-8 bytes with `memmem` and retains a small overlap at each window edge.
fn literal_matches(
    buffer: &TextBuffer,
    needle: &str,
    revision: DocumentRevision,
    cancel: &CancelToken,
) -> Result<Vec<SearchMatch>, BufferError> {
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let document_len = buffer.len();
    let overlap = needle.len().saturating_sub(1) as u64;
    let mut found = Vec::new();
    let mut core_start = 0_u64;
    let mut next_allowed = 0_u64;
    while core_start < document_len {
        if cancel.is_cancelled() {
            return Err(BufferError::Cancelled);
        }
        let core_end = next_boundary(
            buffer,
            core_start,
            core_start + SEARCH_WINDOW_BYTES,
            document_len,
        )?;
        let window_end = next_boundary(
            buffer,
            core_start,
            core_end.saturating_add(overlap),
            document_len,
        )?;
        let bytes = buffer.read_range(ByteOffset(core_start), ByteOffset(window_end))?;
        for local_start in memchr::memmem::find_iter(&bytes, needle.as_bytes()) {
            let start = core_start + local_start as u64;
            if start >= core_end {
                break;
            }
            if start < next_allowed {
                continue;
            }
            if cancel.is_cancelled() {
                return Err(BufferError::Cancelled);
            }
            let end = start + needle.len() as u64;
            found.push(SearchMatch {
                revision,
                start: ByteOffset(start),
                end: ByteOffset(end),
            });
            next_allowed = end;
        }
        core_start = core_end;
    }
    Ok(found)
}

/// Runs regex-backed Unicode case folding while preserving literal streaming above the budget.
fn literal_regex_matches(
    buffer: &TextBuffer,
    pattern: &str,
    revision: DocumentRevision,
    cancel: &CancelToken,
) -> Result<Vec<SearchMatch>, BufferError> {
    let regex = Regex::new(pattern).map_err(|_| BufferError::InvalidPattern)?;
    if buffer.len() <= MAX_EXACT_REGEX_BYTES {
        exact_regex_matches(&regex, buffer, revision, cancel)
    } else {
        streaming_regex_matches(&regex, buffer, revision, cancel)
    }
}

/// Runs explicit regex only as one exact full-document pass within the size budget.
fn regex_matches(
    buffer: &TextBuffer,
    pattern: &str,
    revision: DocumentRevision,
    cancel: &CancelToken,
) -> Result<Vec<SearchMatch>, SearchError> {
    let regex = Regex::new(pattern).map_err(|_| BufferError::InvalidPattern)?;
    if buffer.len() > MAX_EXACT_REGEX_BYTES {
        return Err(SearchError::RegexSizeLimitExceeded {
            document_bytes: buffer.len(),
            limit: MAX_EXACT_REGEX_BYTES,
        });
    }
    exact_regex_matches(&regex, buffer, revision, cancel).map_err(SearchError::from)
}

/// Runs one exact full-document regex pass, advancing zero-length matches by one scalar.
fn exact_regex_matches(
    regex: &Regex,
    buffer: &TextBuffer,
    revision: DocumentRevision,
    cancel: &CancelToken,
) -> Result<Vec<SearchMatch>, BufferError> {
    let bytes = buffer.read_range(ByteOffset(0), ByteOffset(buffer.len()))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| BufferError::InvalidText)?;
    let mut found = Vec::new();
    let mut next_allowed = 0_usize;
    for found_match in regex.find_iter(text) {
        if cancel.is_cancelled() {
            return Err(BufferError::Cancelled);
        }
        if found_match.start() < next_allowed {
            continue;
        }
        found.push(SearchMatch {
            revision,
            start: ByteOffset(found_match.start() as u64),
            end: ByteOffset(found_match.end() as u64),
        });
        next_allowed = if found_match.end() > found_match.start() {
            found_match.end()
        } else {
            next_char_boundary(text, found_match.start())
        };
    }
    Ok(found)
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

/// Searches one-byte-safe UTF-8 windows with the regex automata engine.
fn streaming_regex_matches(
    regex: &Regex,
    buffer: &TextBuffer,
    revision: DocumentRevision,
    cancel: &CancelToken,
) -> Result<Vec<SearchMatch>, BufferError> {
    let document_len = buffer.len();
    let mut found = Vec::new();
    let mut core_start = 0_u64;
    let mut next_allowed = 0_u64;
    while core_start < document_len {
        if cancel.is_cancelled() {
            return Err(BufferError::Cancelled);
        }
        let core_end = next_boundary(
            buffer,
            core_start,
            core_start + SEARCH_WINDOW_BYTES,
            document_len,
        )?;
        let window_end = next_boundary(
            buffer,
            core_start,
            core_end.saturating_add(REGEX_OVERLAP_BYTES),
            document_len,
        )?;
        let bytes = buffer.read_range(ByteOffset(core_start), ByteOffset(window_end))?;
        let text = std::str::from_utf8(&bytes).map_err(|_| BufferError::InvalidText)?;
        for found_match in regex.find_iter(text) {
            if cancel.is_cancelled() {
                return Err(BufferError::Cancelled);
            }
            let start = core_start + found_match.start() as u64;
            let end = core_start + found_match.end() as u64;
            if start >= core_end {
                break;
            }
            if start < next_allowed {
                continue;
            }
            found.push(SearchMatch {
                revision,
                start: ByteOffset(start),
                end: ByteOffset(end),
            });
            next_allowed = if end > start {
                end
            } else {
                core_start + next_char_boundary(text, found_match.start()) as u64
            };
        }
        core_start = core_end;
    }
    Ok(found)
}

/// Advances an absolute byte boundary to a valid UTF-8 boundary inside the requested window.
fn next_boundary(
    buffer: &TextBuffer,
    start: u64,
    requested_end: u64,
    document_len: u64,
) -> Result<u64, BufferError> {
    let mut end = requested_end.min(document_len);
    while end > start && !buffer.is_boundary(ByteOffset(end))? {
        end -= 1;
    }
    if end == start && start < document_len {
        return Err(BufferError::InvalidUtf8Boundary {
            offset: ByteOffset(start),
        });
    }
    Ok(end)
}
