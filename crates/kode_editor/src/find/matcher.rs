// @author kongweiguang
#![deny(unsafe_code)]

//! Unified search matcher: SIMD literal `memchr`, linear-time `regex-automata`, and bounded
//! lookaround/backreference backtracking with zero-width advance guard and `preserve_case`.

mod expand;

pub use self::expand::{expand_replacement, preserve_case};
use self::expand::unescape_literal_replacement;

use std::fmt;
use std::ops::Range;

use memchr::memmem;
use regex_automata::meta::Regex as AutoRegex;
use regex_automata::util::syntax::Config as SyntaxConfig;
use regex_automata::{Input, MatchKind};

use super::backtrack::BacktrackRegex;

/// Maximum backtracking steps allowed before aborting a pattern match.
pub const BACKTRACK_LIMIT: u64 = 1_000_000;
/// Maximum wall-clock duration allowed per bounded backtrack search call.
pub const BACKTRACK_TIMEOUT_MS: u64 = 250;

/// Search option flags mirroring the WP-D3 Find/Replace card chips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub use_regex: bool,
    pub preserve_case: bool,
    pub in_selection: bool,
    pub filter_lines: bool,
}

/// Exact UTF-8 byte span of one match relative to the document start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MatchSpan {
    pub start_byte: u64,
    pub end_byte: u64,
}

impl MatchSpan {
    /// Creates a normalized match span.
    #[must_use]
    pub const fn new(start_byte: u64, end_byte: u64) -> Self {
        Self {
            start_byte,
            end_byte,
        }
    }

    /// Returns the length of this match in bytes.
    #[must_use]
    pub const fn len(self) -> u64 {
        self.end_byte.saturating_sub(self.start_byte)
    }

    /// Returns whether this match is zero-width.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.end_byte <= self.start_byte
    }
}

/// Errors produced when compiling or running a find/replace operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindError {
    InvalidRegex(String),
    BacktrackLimitExceeded,
    RegexTimeout,
    ScanInProgress,
}

impl fmt::Display for FindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRegex(msg) => write!(f, "{msg}"),
            Self::BacktrackLimitExceeded => write!(f, "regex backtrack limit exceeded (1,000,000)"),
            Self::RegexTimeout => write!(f, "regex timed out after {BACKTRACK_TIMEOUT_MS}ms"),
            Self::ScanInProgress => write!(f, "wait for background scan to finish before Replace All"),
        }
    }
}

impl std::error::Error for FindError {}

/// Compiled search strategy selected automatically for optimal performance and safety.
#[derive(Clone, Debug)]
pub enum CompiledMatcher {
    /// Fast SIMD literal search via `memchr::memmem`.
    Literal {
        needle: String,
        case_sensitive: bool,
        whole_word: bool,
    },
    /// Linear-time O(n) automaton regex via `regex-automata`.
    StandardRegex {
        regex: Box<AutoRegex>,
        whole_word: bool,
    },
    /// Pure-Rust bounded backtracking engine used only for lookaround/backreferences.
    BoundedBacktrack {
        regex: Box<BacktrackRegex>,
        whole_word: bool,
    },
}

impl CompiledMatcher {
    /// Compiles `query` according to `options`, choosing the safest fast engine.
    pub fn compile(query: &str, options: FindOptions) -> Result<Self, FindError> {
        if !options.use_regex {
            return Ok(Self::Literal {
                needle: query.to_string(),
                case_sensitive: options.case_sensitive,
                whole_word: options.whole_word,
            });
        }
        if needs_backtracking(query) {
            let regex = BacktrackRegex::compile(query, options.case_sensitive)?;
            return Ok(Self::BoundedBacktrack {
                regex: Box::new(regex),
                whole_word: options.whole_word,
            });
        }
        let pattern = normalize_word_boundaries(query);
        let built = AutoRegex::builder()
            .syntax(SyntaxConfig::new().case_insensitive(!options.case_sensitive))
            .configure(AutoRegex::config().match_kind(MatchKind::LeftmostFirst))
            .build(&pattern)
            .map_err(|err| FindError::InvalidRegex(err.to_string()))?;
        Ok(Self::StandardRegex {
            regex: Box::new(built),
            whole_word: options.whole_word,
        })
    }

    /// Finds every match inside `haystack[scope]`, shifting spans by `base_offset`.
    ///
    /// Enforces a strict `>= 1` character advance on zero-width matches (`^`, `.*`, `$`)
    /// so navigation and batch scans can never loop infinitely.
    pub fn find_all_in_scope(
        &self,
        haystack: &str,
        scope: Option<Range<usize>>,
        base_offset: u64,
        limit: usize,
    ) -> Result<(Vec<MatchSpan>, usize), FindError> {
        let range = match scope {
            Some(r) => clamp_utf8_range(haystack, r),
            None => 0..haystack.len(),
        };
        let slice = &haystack[range.clone()];
        let shift = base_offset.saturating_add(range.start as u64);
        match self {
            Self::Literal {
                needle,
                case_sensitive,
                whole_word,
            } => Ok(find_literal(
                slice,
                needle,
                LiteralFlags {
                    case_sensitive: *case_sensitive,
                    whole_word: *whole_word,
                },
                shift,
                limit,
            )),
            Self::StandardRegex { regex, whole_word } => {
                Ok(find_auto_regex(regex, slice, *whole_word, shift, limit))
            }
            Self::BoundedBacktrack { regex, whole_word } => {
                regex.find_all(slice, *whole_word, shift, limit)
            }
        }
    }

    /// Expands `replacement` for the match starting at `match_start` inside `haystack`.
    pub fn expand_for_match(
        &self,
        haystack: &str,
        span: MatchSpan,
        base_offset: u64,
        replacement: &str,
        do_preserve_case: bool,
    ) -> Result<String, FindError> {
        let start = (span.start_byte.saturating_sub(base_offset) as usize).min(haystack.len());
        let end = (span.end_byte.saturating_sub(base_offset) as usize).min(haystack.len());
        if !haystack.is_char_boundary(start) || !haystack.is_char_boundary(end) || start > end {
            return Ok(replacement.to_string());
        }
        let matched = &haystack[start..end];
        let expanded = match self {
            Self::Literal { .. } => unescape_literal_replacement(replacement),
            Self::StandardRegex { regex, .. } => {
                let mut caps = regex.create_captures();
                let input = Input::new(haystack).span(start..end);
                regex.search_captures(&input, &mut caps);
                let mut numbered = vec![matched.to_string()];
                if caps.is_match() {
                    for i in 1..caps.group_len() {
                        let s = caps
                            .get_group(i)
                            .map(|sp| &haystack[sp.start..sp.end])
                            .unwrap_or("");
                        numbered.push(s.to_string());
                    }
                }
                let mut named = Vec::new();
                for name in regex.group_info().pattern_names(regex_automata::PatternID::ZERO) {
                    if let Some(n) = name
                        && let Some(idx) = regex
                            .group_info()
                            .to_index(regex_automata::PatternID::ZERO, n)
                        && let Some(val) = numbered.get(idx)
                    {
                        named.push((n.to_string(), val.clone()));
                    }
                }
                expand_replacement(replacement, &numbered, &named)
            }
            Self::BoundedBacktrack { regex, .. } => {
                let (numbered, named) = regex.capture_for_span(haystack, start, end)?;
                expand_replacement(replacement, &numbered, &named)
            }
        };
        Ok(if do_preserve_case {
            preserve_case(&expanded, matched)
        } else {
            expanded
        })
    }
}

/// Rewrites unescaped `\b`/`\B` outside character classes to ASCII word boundaries because
/// `regex-automata` is built without the `unicode-word-boundary` feature flag.
fn normalize_word_boundaries(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    let mut chars = query.chars().peekable();
    let mut in_class = false;
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(&next) = chars.peek() {
                if !in_class && matches!(next, 'b' | 'B') {
                    out.push_str(if next == 'b' { "(?-u:\\b)" } else { "(?-u:\\B)" });
                    let _ = chars.next();
                    continue;
                }
                out.push('\\');
                out.push(next);
                let _ = chars.next();
            } else {
                out.push('\\');
            }
        } else {
            if ch == '[' {
                in_class = true;
            } else if ch == ']' {
                in_class = false;
            }
            out.push(ch);
        }
    }
    out
}

/// Detects syntax features requiring bounded backtracking instead of linear-time NFA/DFA.
fn needs_backtracking(query: &str) -> bool {
    let bytes = query.as_bytes();
    let mut i = 0;
    let mut in_class = false;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            if !in_class && i + 1 < bytes.len() {
                let next = bytes[i + 1];
                if next.is_ascii_digit() && next != b'0' {
                    return true;
                }
                if next == b'k' && i + 2 < bytes.len() && bytes[i + 2] == b'<' {
                    return true;
                }
            }
            i += 2;
            continue;
        }
        if bytes[i] == b'[' {
            in_class = true;
        } else if bytes[i] == b']' {
            in_class = false;
        } else if !in_class && bytes[i] == b'(' && i + 2 < bytes.len() && bytes[i + 1] == b'?' {
            match bytes[i + 2] {
                b'=' | b'!' => return true,
                b'<' if i + 3 < bytes.len() && matches!(bytes[i + 3], b'=' | b'!') => {
                    return true;
                }
                _ => {}
            }
        }
        i += 1;
    }
    false
}

#[derive(Clone, Copy)]
struct LiteralFlags {
    case_sensitive: bool,
    whole_word: bool,
}

fn find_literal(
    haystack: &str,
    needle: &str,
    flags: LiteralFlags,
    shift: u64,
    limit: usize,
) -> (Vec<MatchSpan>, usize) {
    let LiteralFlags {
        case_sensitive,
        whole_word,
    } = flags;
    if needle.is_empty() {
        return (Vec::new(), 0);
    }
    let mut matches = Vec::new();
    let mut total = 0_usize;
    if case_sensitive {
        let finder = memmem::Finder::new(needle.as_bytes());
        let mut pos = 0_usize;
        while pos <= haystack.len() {
            let Some(rel) = finder.find(&haystack.as_bytes()[pos..]) else {
                break;
            };
            let start = pos + rel;
            let end = start + needle.len();
            if !whole_word || is_whole_word(haystack, start, end) {
                total += 1;
                if matches.len() < limit {
                    matches.push(MatchSpan::new(shift + start as u64, shift + end as u64));
                }
            }
            pos = start + needle.len().max(1);
        }
    } else {
        let lower_needle = needle.to_lowercase();
        let lower_hay = haystack.to_lowercase();
        // Fast path when byte lengths match (covers ASCII + same-width Unicode).
        if lower_hay.len() == haystack.len() && lower_needle.len() == needle.len() {
            let finder = memmem::Finder::new(lower_needle.as_bytes());
            let mut pos = 0_usize;
            while pos <= lower_hay.len() {
                let Some(rel) = finder.find(&lower_hay.as_bytes()[pos..]) else {
                    break;
                };
                let start = pos + rel;
                let end = start + lower_needle.len();
                if !whole_word || is_whole_word(haystack, start, end) {
                    total += 1;
                    if matches.len() < limit {
                        matches.push(MatchSpan::new(shift + start as u64, shift + end as u64));
                    }
                }
                pos = start + lower_needle.len().max(1);
            }
        } else {
            let mut pos = 0_usize;
            while pos <= haystack.len() {
                let sub = &haystack[pos..];
                let Some(ch) = sub.chars().next() else {
                    break;
                };
                if sub.len() >= needle.len()
                    && sub.is_char_boundary(needle.len())
                    && sub[..needle.len()].to_lowercase() == lower_needle
                {
                    let start = pos;
                    let end = pos + needle.len();
                    if !whole_word || is_whole_word(haystack, start, end) {
                        total += 1;
                        if matches.len() < limit {
                            matches.push(MatchSpan::new(shift + start as u64, shift + end as u64));
                        }
                    }
                    pos = end.max(pos + ch.len_utf8());
                } else {
                    pos += ch.len_utf8();
                }
            }
        }
    }
    (matches, total)
}

fn find_auto_regex(
    regex: &AutoRegex,
    haystack: &str,
    whole_word: bool,
    shift: u64,
    limit: usize,
) -> (Vec<MatchSpan>, usize) {
    let mut matches = Vec::new();
    let mut total = 0_usize;
    let mut pos = 0_usize;
    while pos <= haystack.len() {
        let input = Input::new(haystack).span(pos..haystack.len());
        let Some(m) = regex.find(input) else {
            break;
        };
        let start = m.start();
        let end = m.end();
        if !whole_word || is_whole_word(haystack, start, end) {
            total += 1;
            if matches.len() < limit {
                matches.push(MatchSpan::new(shift + start as u64, shift + end as u64));
            }
        }
        // Strictly advance by at least 1 character on zero-width matches (`^`, `.*`, `$`).
        if end == start {
            if let Some(ch) = haystack[pos..].chars().next() {
                pos = start + ch.len_utf8();
            } else {
                break;
            }
        } else {
            pos = end;
        }
    }
    (matches, total)
}

/// Checks whether `[start, end)` lies on ASCII/Unicode word boundaries.
pub(super) fn is_whole_word(haystack: &str, start: usize, end: usize) -> bool {
    let before = haystack[..start].chars().next_back();
    let after = haystack[end..].chars().next();
    let left_ok = before.is_none_or(|c| !is_word_char(c));
    let right_ok = after.is_none_or(|c| !is_word_char(c));
    left_ok && right_ok
}

pub(super) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn clamp_utf8_range(s: &str, mut range: Range<usize>) -> Range<usize> {
    range.start = range.start.min(s.len());
    range.end = range.end.min(s.len()).max(range.start);
    while !s.is_char_boundary(range.start) {
        range.start = range.start.saturating_sub(1);
    }
    while !s.is_char_boundary(range.end) {
        range.end = range.end.saturating_add(1).min(s.len());
    }
    range
}
