// @author kongweiguang

//! Cancellable literal and full regular-expression search over document snapshots.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use regex_automata::meta::Regex;

use crate::{
    BufferError, ByteOffset, DocumentRevision, Edit, EditTransaction, TextBuffer, UndoTree,
};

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
    pub fn find_all(
        &self,
        buffer: &TextBuffer,
        revision: DocumentRevision,
        cancel: &CancelToken,
    ) -> Result<Vec<SearchMatch>, BufferError> {
        ensure_current(buffer, revision)?;
        if cancel.is_cancelled() {
            return Err(BufferError::Cancelled);
        }
        let found = match self {
            Self::Literal {
                needle,
                case_sensitive: true,
            } => literal_matches(buffer, needle, revision, cancel)?,
            Self::Literal {
                needle,
                case_sensitive: false,
            } => regex_matches(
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
    let revision = buffer.revision();
    let mut edits = Vec::with_capacity(matches.len());
    for found in matches {
        if found.revision != revision {
            return Err(BufferError::StaleRevision {
                expected: found.revision,
                actual: revision,
            });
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

/// Searches one-byte-safe UTF-8 windows with the regex automata engine.
fn regex_matches(
    buffer: &TextBuffer,
    pattern: &str,
    revision: DocumentRevision,
    cancel: &CancelToken,
) -> Result<Vec<SearchMatch>, BufferError> {
    let regex = Regex::new(pattern).map_err(|_| BufferError::InvalidPattern)?;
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
        let search = regex.find_iter(&bytes);
        for found_match in search {
            if cancel.is_cancelled() {
                return Err(BufferError::Cancelled);
            }
            let start = core_start + found_match.start() as u64;
            let end = core_start + found_match.end() as u64;
            if start >= core_end {
                break;
            }
            if start >= next_allowed && end > start {
                found.push(SearchMatch {
                    revision,
                    start: ByteOffset(start),
                    end: ByteOffset(end),
                });
                next_allowed = end;
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_search_uses_exact_byte_matching_and_unicode_case_folding() {
        let buffer =
            TextBuffer::new("Straße STRASSE Ωμέγα ωΜΈΓΑ").unwrap_or_else(|error| panic!("{error}"));
        let revision = buffer.revision();
        let sharp_s = SearchQuery::Literal {
            needle: "straße".to_owned(),
            case_sensitive: false,
        };
        let greek = SearchQuery::Literal {
            needle: "ωμέγα".to_owned(),
            case_sensitive: false,
        };
        assert_eq!(
            sharp_s
                .find_all(&buffer, revision, &CancelToken::new())
                .unwrap_or_default()
                .len(),
            1
        );
        assert_eq!(
            greek
                .find_all(&buffer, revision, &CancelToken::new())
                .unwrap_or_default()
                .len(),
            2
        );
        let exact = SearchQuery::Literal {
            needle: "STRASSE".to_owned(),
            case_sensitive: true,
        };
        assert_eq!(
            exact
                .find_all(&buffer, revision, &CancelToken::new())
                .unwrap_or_default()
                .len(),
            1
        );
    }

    #[test]
    fn regular_expression_supports_quantifiers_classes_alternation_and_unicode_case() {
        let buffer =
            TextBuffer::new("abbb ax ab AXY Ελληνικά").unwrap_or_else(|error| panic!("{error}"));
        let revision = buffer.revision();
        for (pattern, expected) in [("ab*", 4), ("ab+", 2), ("[a-z]+", 4), ("ab|ax", 4)] {
            let query = SearchQuery::Regex {
                pattern: pattern.to_owned(),
                case_sensitive: false,
            };
            assert_eq!(
                query
                    .find_all(&buffer, revision, &CancelToken::new())
                    .unwrap_or_default()
                    .len(),
                expected,
                "{pattern}"
            );
        }
        let unicode = SearchQuery::Regex {
            pattern: "ελληνικά".to_owned(),
            case_sensitive: false,
        };
        assert_eq!(
            unicode
                .find_all(&buffer, revision, &CancelToken::new())
                .unwrap_or_default()
                .len(),
            1
        );
    }
}
