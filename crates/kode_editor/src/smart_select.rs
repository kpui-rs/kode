// @author kongweiguang
#![deny(unsafe_code)]

//! Progressive syntax-aware selection expansion (`Extend Selection`) and reversible unwind
//! stack (`Shrink Selection`).
//!
//! Expansion proceeds strictly monotonically:
//! 1. Unicode word / identifier at a collapsed caret (`is_alphanumeric() || '_'`),
//! 2. Innermost enclosing string literal (`"..."`, `'...'`, `` `...` ``) content then quotes,
//! 3. Innermost enclosing bracket pair (`(...)`, `[...]`, `{...}`) content then delimiters,
//!    repeating outward through nested blocks,
//! 4. Trimmed line content (when indented) -> full line content -> full line including EOL ->
//!    full document.
//!
//! All returned byte ranges are valid UTF-8 character boundaries and strictly grow until
//! the entire document `(0, text.len())` is selected.

/// Maximum number of saved prior selection states per document in [`ExtendSelectionHistory`].
pub const MAX_EXTEND_SELECTION_HISTORY: usize = 64;

/// Maximum total text length scanned unconditionally without windowing (`2 MiB`).
const FULL_SCAN_LIMIT_BYTES: usize = 2 * 1024 * 1024;

/// Radius scanned around the selection for documents larger than [`FULL_SCAN_LIMIT_BYTES`].
const LARGE_FILE_SCAN_RADIUS_BYTES: usize = 256 * 1024;

/// Computes the next progressively expanded UTF-8 byte range `(start, end)` for `text`.
///
/// The returned range always satisfies `new_start <= s <= e <= new_end`, lands on UTF-8
/// character boundaries, and strictly enlarges the selection unless `(0, text.len())` is
/// already selected.
#[must_use]
pub fn compute_expanded_selection(text: &str, sel_start: usize, sel_end: usize) -> (usize, usize) {
    let len = text.len();
    let s = floor_char_boundary(text, sel_start.min(sel_end));
    let e = floor_char_boundary(text, sel_start.max(sel_end));
    if s == 0 && e == len {
        return (0, len);
    }

    // Step 1: expand collapsed caret to enclosing Unicode identifier/word.
    if s == e
        && let Some(word) = unicode_word_bounds_at(text, s)
        && strictly_expands(word, (s, e))
    {
        return word;
    }

    // Steps 2 & 3: pick the tightest enclosing string literal or bracket pair.
    if let Some(pair_range) = innermost_enclosing_candidate(text, s, e) {
        return pair_range;
    }

    // Step 4: trimmed line content -> full line content -> line with EOL -> full document.
    expand_to_line_or_document(text, s, e)
}

/// Lightweight per-document history stack backing reversible `Extend Selection` / `Shrink Selection`.
///
/// Tracks the owning `(view_id, doc_revision)` and the exact `(anchor, head)` produced by the
/// previous expansion. Any manual caret movement, document edit (revision bump), or view switch
/// automatically invalidates and clears the stack so `Shrink Selection` never jumps to stale
/// byte offsets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtendSelectionHistory {
    stack: Vec<(usize, usize)>,
    last_applied: Option<(usize, usize)>,
    doc_key: Option<(u64, u64)>,
}

impl ExtendSelectionHistory {
    /// Creates an empty selection history stack.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            stack: Vec::new(),
            last_applied: None,
            doc_key: None,
        }
    }

    /// Clears all saved expansion steps.
    pub fn clear(&mut self) {
        self.stack.clear();
        self.last_applied = None;
        self.doc_key = None;
    }

    /// Returns `true` when no prior selection states are recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    /// Returns the number of undoable expansion steps currently stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.stack.len()
    }

    /// Expands the current `(anchor, head)` selection and records it for later unwinding.
    ///
    /// Invalidates prior history automatically whenever `doc_key` or `(anchor, head)` no longer
    /// matches the last expansion result.
    pub fn extend(
        &mut self,
        doc_key: (u64, u64),
        text: &str,
        anchor: usize,
        head: usize,
    ) -> (usize, usize) {
        let clamped_anchor = floor_char_boundary(text, anchor);
        let clamped_head = floor_char_boundary(text, head);
        if self.doc_key != Some(doc_key)
            || self.last_applied != Some((clamped_anchor, clamped_head))
        {
            self.clear();
        }
        let s = clamped_anchor.min(clamped_head);
        let e = clamped_anchor.max(clamped_head);
        let (ns, ne) = compute_expanded_selection(text, s, e);
        if (ns, ne) != (s, e) {
            if self.stack.len() >= MAX_EXTEND_SELECTION_HISTORY {
                self.stack.remove(0);
            }
            self.stack.push((clamped_anchor, clamped_head));
            self.doc_key = Some(doc_key);
            self.last_applied = Some((ns, ne));
            (ns, ne)
        } else {
            (clamped_anchor, clamped_head)
        }
    }

    /// Unwinds the most recent expansion step if `doc_key` and `(anchor, head)` still match.
    ///
    /// Returns `None` and clears history when the stack is empty or invalidated by a manual
    /// caret move or document edit.
    pub fn shrink(&mut self, doc_key: (u64, u64), anchor: usize, head: usize) -> Option<(usize, usize)> {
        if self.doc_key != Some(doc_key) || self.last_applied != Some((anchor, head)) {
            self.clear();
            return None;
        }
        let prev = self.stack.pop()?;
        if self.stack.is_empty() {
            self.last_applied = None;
            self.doc_key = None;
        } else {
            self.last_applied = Some(prev);
        }
        Some(prev)
    }
}

/// Scans string literals and bracket pairs inside a bounded window around `[s, e]` and returns
/// the tightest enclosing candidate (preferring inner content before including delimiters).
fn innermost_enclosing_candidate(text: &str, s: usize, e: usize) -> Option<(usize, usize)> {
    let (win_start, win_end) = scan_window(text, s, e);
    let bytes = &text.as_bytes()[win_start..win_end];
    let mut bracket_stack: Vec<(u8, usize)> = Vec::new();
    let mut in_quote: Option<(u8, usize, bool)> = None;
    let mut escaped = false;
    let mut best: Option<(usize, usize)> = None;

    let mut idx = 0_usize;
    while idx < bytes.len() {
        let b = bytes[idx];
        let abs = win_start + idx;

        if let Some((q, q_start, allow_multiline)) = in_quote {
            if b == b'\n' && !allow_multiline {
                in_quote = None;
                escaped = false;
                idx += 1;
                continue;
            }
            if escaped {
                escaped = false;
                idx += 1;
                continue;
            }
            if b == b'\\' {
                escaped = true;
                idx += 1;
                continue;
            }
            if b == q {
                let candidate = pair_candidate(q_start, q_start + 1, abs, abs + 1, s, e);
                update_best(&mut best, candidate);
                in_quote = None;
            }
            idx += 1;
            continue;
        }

        match b {
            // Require a matching unescaped quote on the same line so Rust lifetimes (`&'a`)
            // and lone apostrophes do not swallow subsequent brackets or code.
            b'"' | b'\'' if has_closing_quote_on_line(bytes, idx + 1, b) => {
                in_quote = Some((b, abs, false));
                escaped = false;
            }
            b'`' if has_closing_quote_in_slice(bytes, idx + 1, b) => {
                in_quote = Some((b, abs, true));
                escaped = false;
            }
            b'(' | b'[' | b'{' => bracket_stack.push((b, abs)),
            b')' | b']' | b'}' => {
                let expected = matching_open(b);
                if let Some(pos) = bracket_stack.iter().rposition(|&(open, _)| open == expected) {
                    let (_, open_start) = bracket_stack[pos];
                    bracket_stack.truncate(pos);
                    let candidate = pair_candidate(open_start, open_start + 1, abs, abs + 1, s, e);
                    update_best(&mut best, candidate);
                }
            }
            _ => {}
        }
        idx += 1;
    }

    best
}

/// Computes `(inner_start, inner_end)` first when it strictly expands `(s, e)`, otherwise
/// `(outer_start, outer_end)` when the full delimiter pair strictly encloses `(s, e)`.
fn pair_candidate(
    outer_start: usize,
    inner_start: usize,
    inner_end: usize,
    outer_end: usize,
    s: usize,
    e: usize,
) -> Option<(usize, usize)> {
    if outer_start > s || e > outer_end {
        return None;
    }
    let inner = (inner_start, inner_end);
    if inner_start < inner_end && strictly_expands(inner, (s, e)) {
        return Some(inner);
    }
    let outer = (outer_start, outer_end);
    strictly_expands(outer, (s, e)).then_some(outer)
}

/// Keeps the shortest strictly expanding range found so far.
fn update_best(best: &mut Option<(usize, usize)>, candidate: Option<(usize, usize)>) {
    let Some(next) = candidate else {
        return;
    };
    let replace = match *best {
        None => true,
        Some(prev) => (next.1 - next.0) < (prev.1 - prev.0),
    };
    if replace {
        *best = Some(next);
    }
}

/// Expands to trimmed line content, full line content, full line including EOL, or full document.
fn expand_to_line_or_document(text: &str, s: usize, e: usize) -> (usize, usize) {
    let len = text.len();
    let line_start = text.get(..s).and_then(|p| p.rfind('\n')).map_or(0, |i| i + 1);
    // Once a selection already terminates at a newline, widen only to the start of `s`'s line
    // (if needed) or jump straight to the full document instead of swallowing the next line.
    if e > s && text.as_bytes()[e - 1] == b'\n' {
        return if line_start < s {
            (line_start, e)
        } else {
            (0, len)
        };
    }
    let e_nl = text.get(e..).and_then(|p| p.find('\n')).map(|rel| e + rel);
    let line_content_end = match e_nl {
        Some(nl) if nl > line_start && text.as_bytes()[nl - 1] == b'\r' => nl - 1,
        Some(nl) => nl,
        None => len,
    };
    let line_full_end = e_nl.map_or(len, |nl| nl + 1);

    let line_slice = &text[line_start..line_content_end];
    let trim_left = line_slice
        .char_indices()
        .find(|&(_, ch)| ch != ' ' && ch != '\t')
        .map_or(0, |(idx, _)| idx);
    let trim_right = line_slice
        .char_indices()
        .rev()
        .find(|&(_, ch)| ch != ' ' && ch != '\t')
        .map_or(0, |(idx, ch)| idx + ch.len_utf8());
    if trim_left < trim_right {
        let trimmed = (line_start + trim_left, line_start + trim_right);
        if strictly_expands(trimmed, (s, e)) {
            return trimmed;
        }
    }

    let full_content = (line_start, line_content_end);
    if strictly_expands(full_content, (s, e)) {
        return full_content;
    }

    let with_eol = (line_start, line_full_end);
    if strictly_expands(with_eol, (s, e)) {
        return with_eol;
    }

    (0, len)
}

fn scan_window(text: &str, s: usize, e: usize) -> (usize, usize) {
    if text.len() <= FULL_SCAN_LIMIT_BYTES {
        return (0, text.len());
    }
    let start = floor_char_boundary(text, s.saturating_sub(LARGE_FILE_SCAN_RADIUS_BYTES));
    let end = ceil_char_boundary(text, e.saturating_add(LARGE_FILE_SCAN_RADIUS_BYTES));
    (start, end)
}

fn has_closing_quote_on_line(bytes: &[u8], start: usize, quote: u8) -> bool {
    let mut escaped = false;
    for &b in &bytes[start..] {
        if b == b'\n' {
            return false;
        }
        if escaped {
            escaped = false;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            continue;
        }
        if b == quote {
            return true;
        }
    }
    false
}

fn has_closing_quote_in_slice(bytes: &[u8], start: usize, quote: u8) -> bool {
    let mut escaped = false;
    for &b in &bytes[start..] {
        if escaped {
            escaped = false;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            continue;
        }
        if b == quote {
            return true;
        }
    }
    false
}

const fn matching_open(close: u8) -> u8 {
    match close {
        b')' => b'(',
        b']' => b'[',
        b'}' => b'{',
        _ => 0,
    }
}

const fn strictly_expands(candidate: (usize, usize), current: (usize, usize)) -> bool {
    candidate.0 <= current.0
        && candidate.1 >= current.1
        && (candidate.0 < current.0 || candidate.1 > current.1)
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn unicode_word_bounds_at(text: &str, caret: usize) -> Option<(usize, usize)> {
    let right = text[caret..].chars().next().is_some_and(is_word_char);
    let left = text[..caret].chars().next_back().is_some_and(is_word_char);
    if !right && !left {
        return None;
    }
    let mut s = caret;
    let mut e = caret;
    while let Some(ch) = text[..s].chars().next_back() {
        if !is_word_char(ch) {
            break;
        }
        s -= ch.len_utf8();
    }
    while let Some(ch) = text[e..].chars().next() {
        if !is_word_char(ch) {
            break;
        }
        e += ch.len_utf8();
    }
    (s < e).then_some((s, e))
}

fn floor_char_boundary(text: &str, offset: usize) -> usize {
    let mut idx = offset.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(text: &str, offset: usize) -> usize {
    let mut idx = offset.min(text.len());
    while idx < text.len() && !text.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

#[cfg(test)]
#[path = "smart_select_tests.rs"]
mod tests;
