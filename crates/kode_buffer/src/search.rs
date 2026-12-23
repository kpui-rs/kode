// @author kongweiguang

//! Cancellable literal and small regular-expression search over document snapshots.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{
    BufferError, ByteOffset, DocumentRevision, Edit, EditTransaction, TextBuffer, UndoTree,
};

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

/// Search request with literal or minimal regular-expression matching.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchQuery {
    /// Substring search.
    Literal {
        /// Needle text.
        needle: String,
        /// Match letter case exactly.
        case_sensitive: bool,
    },
    /// Regex with `.`, `?`, `^`, `$`, and backslash escapes.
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
        let mut matches = match self {
            Self::Literal {
                needle,
                case_sensitive,
            } => literal_matches(buffer, needle, *case_sensitive, revision, cancel)?,
            Self::Regex {
                pattern,
                case_sensitive,
            } => regex_matches(buffer, pattern, *case_sensitive, revision, cancel)?,
        };
        ensure_current(buffer, revision)?;
        matches.sort_by_key(|found| found.start);
        Ok(matches)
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

fn literal_matches(
    buffer: &TextBuffer,
    needle: &str,
    case_sensitive: bool,
    revision: DocumentRevision,
    cancel: &CancelToken,
) -> Result<Vec<SearchMatch>, BufferError> {
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let document_len = buffer.len();
    let character_count = needle.chars().count();
    let overlap = character_count.saturating_mul(4) as u64;
    let mut found = Vec::new();
    let mut core_start = 0_u64;
    let mut next_allowed = 0_u64;
    while core_start < document_len {
        let mut core_end = core_start.saturating_add(64 * 1024).min(document_len);
        while core_end > core_start && !buffer.is_boundary(ByteOffset(core_end))? {
            core_end -= 1;
        }
        if core_end == core_start {
            return Err(BufferError::InvalidUtf8Boundary {
                offset: ByteOffset(core_start),
            });
        }
        let mut window_end = core_end.saturating_add(overlap).min(document_len);
        while window_end > core_end && !buffer.is_boundary(ByteOffset(window_end))? {
            window_end -= 1;
        }
        let bytes = buffer.read_range(ByteOffset(core_start), ByteOffset(window_end))?;
        let text = std::str::from_utf8(&bytes).map_err(|_| BufferError::InvalidText)?;
        for (local_start, _) in text.char_indices() {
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
            let Some(local_end) =
                literal_end(text, local_start, needle, character_count, case_sensitive)
            else {
                continue;
            };
            let end = core_start + local_end as u64;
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

fn literal_end(
    text: &str,
    start: usize,
    needle: &str,
    character_count: usize,
    case_sensitive: bool,
) -> Option<usize> {
    if case_sensitive {
        let end = start.checked_add(needle.len())?;
        return (text.get(start..end)? == needle).then_some(end);
    }
    let candidate = text.get(start..)?;
    let end = candidate
        .char_indices()
        .nth(character_count.checked_sub(1)?)
        .map(|(offset, character)| start + offset + character.len_utf8())?;
    let candidate = text.get(start..end)?;
    let matches = candidate
        .chars()
        .flat_map(char::to_lowercase)
        .eq(needle.chars().flat_map(char::to_lowercase));
    matches.then_some(end)
}

#[derive(Clone, Copy, Debug)]
enum Atom {
    Literal(char),
    Any,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quantifier {
    One,
    Optional,
}
#[derive(Clone, Copy, Debug)]
struct Token {
    atom: Atom,
    quantifier: Quantifier,
}

#[derive(Clone, Copy, Debug)]
struct MatchOptions {
    case_sensitive: bool,
    anchored_end: bool,
    document_start: u64,
    document_len: u64,
}

fn regex_matches(
    buffer: &TextBuffer,
    pattern: &str,
    case_sensitive: bool,
    revision: DocumentRevision,
    cancel: &CancelToken,
) -> Result<Vec<SearchMatch>, BufferError> {
    let (anchored_start, anchored_end, tokens) = compile_pattern(pattern)?;
    if tokens.is_empty() {
        return Ok(Vec::new());
    }
    let document_len = buffer.len();
    let overlap = tokens.len().saturating_mul(4) as u64;
    let mut found = Vec::new();
    let mut core_start = 0_u64;
    while core_start < document_len {
        let mut core_end = core_start.saturating_add(64 * 1024).min(document_len);
        while core_end > core_start && !buffer.is_boundary(ByteOffset(core_end))? {
            core_end -= 1;
        }
        if core_end == core_start {
            return Err(BufferError::InvalidUtf8Boundary {
                offset: ByteOffset(core_start),
            });
        }
        let mut window_end = core_end.saturating_add(overlap).min(document_len);
        while window_end > core_end && !buffer.is_boundary(ByteOffset(window_end))? {
            window_end -= 1;
        }
        let bytes = buffer.read_range(ByteOffset(core_start), ByteOffset(window_end))?;
        let text = std::str::from_utf8(&bytes).map_err(|_| BufferError::InvalidText)?;
        let options = MatchOptions {
            case_sensitive,
            anchored_end,
            document_start: core_start,
            document_len,
        };
        for (start, _) in text.char_indices() {
            let absolute_start = core_start + start as u64;
            if absolute_start >= core_end {
                break;
            }
            if anchored_start && absolute_start != 0 {
                break;
            }
            if cancel.is_cancelled() {
                return Err(BufferError::Cancelled);
            }
            if let Some(end) = match_tokens(&tokens, 0, text, start, options)
                && end > start
            {
                found.push(SearchMatch {
                    revision,
                    start: ByteOffset(absolute_start),
                    end: ByteOffset(core_start + end as u64),
                });
            }
        }
        core_start = core_end;
    }
    Ok(found)
}

fn compile_pattern(pattern: &str) -> Result<(bool, bool, Vec<Token>), BufferError> {
    let mut chars = pattern.chars().peekable();
    let anchored_start = chars.peek() == Some(&'^');
    if anchored_start {
        chars.next();
    }
    let collected: Vec<char> = chars.collect();
    let anchored_end = collected.last() == Some(&'$') && !collected.ends_with(&['\\', '$']);
    let end = collected.len().saturating_sub(usize::from(anchored_end));
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < end {
        let current = collected[at];
        let atom = if current == '\\' {
            at += 1;
            if at >= end {
                return Err(BufferError::InvalidPattern);
            }
            Atom::Literal(collected[at])
        } else if current == '.' {
            Atom::Any
        } else if matches!(current, '*' | '+' | '?') {
            return Err(BufferError::InvalidPattern);
        } else {
            Atom::Literal(current)
        };
        at += 1;
        let quantifier = match collected.get(at) {
            Some('?') => {
                at += 1;
                Quantifier::Optional
            }
            Some('*' | '+') => return Err(BufferError::InvalidPattern),
            _ => Quantifier::One,
        };
        tokens.push(Token { atom, quantifier });
    }
    Ok((anchored_start, anchored_end, tokens))
}

fn match_tokens(
    tokens: &[Token],
    token_at: usize,
    text: &str,
    byte_at: usize,
    options: MatchOptions,
) -> Option<usize> {
    if token_at == tokens.len() {
        return (!options.anchored_end
            || options.document_start + byte_at as u64 == options.document_len)
            .then_some(byte_at);
    }
    let token = tokens[token_at];
    let character = text.get(byte_at..)?.chars().next();
    match token.quantifier {
        Quantifier::One => {
            let matched = character
                .is_some_and(|value| matches_atom(token.atom, value, options.case_sensitive));
            matched.then(|| {
                match_tokens(
                    tokens,
                    token_at + 1,
                    text,
                    byte_at + character?.len_utf8(),
                    options,
                )
            })?
        }
        Quantifier::Optional => {
            if let Some(value) = character
                && matches_atom(token.atom, value, options.case_sensitive)
                && let Some(end) = match_tokens(
                    tokens,
                    token_at + 1,
                    text,
                    byte_at + value.len_utf8(),
                    options,
                )
            {
                return Some(end);
            }
            match_tokens(tokens, token_at + 1, text, byte_at, options)
        }
    }
}

fn matches_atom(atom: Atom, character: char, case_sensitive: bool) -> bool {
    match atom {
        Atom::Any => true,
        Atom::Literal(expected) if case_sensitive => expected == character,
        Atom::Literal(expected) => expected.to_lowercase().eq(character.to_lowercase()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regex_matcher_advances_over_multibyte_wildcards() {
        let (_, anchored_end, tokens) = compile_pattern("b.c").unwrap_or_default();
        let options = MatchOptions {
            case_sensitive: true,
            anchored_end,
            document_start: 0,
            document_len: 6,
        };
        assert_eq!(tokens.len(), 3);
        assert!(matches_atom(tokens[0].atom, 'b', true));
        assert!(matches_atom(tokens[1].atom, '🦀', true));
        assert!(matches_atom(tokens[2].atom, 'c', true));
        assert_eq!(match_tokens(&tokens, 3, "b🦀c", 6, options), Some(6));
        assert_eq!(match_tokens(&tokens, 2, "b🦀c", 5, options), Some(6));
        assert_eq!(match_tokens(&tokens, 1, "b🦀c", 1, options), Some(6));
        assert_eq!(match_tokens(&tokens, 0, "b🦀c", 0, options), Some(6));
    }
}
