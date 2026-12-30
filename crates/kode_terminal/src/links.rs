// @author kongweiguang
#![deny(unsafe_code)]

//! Pure, zero-UI terminal link scanner detecting safe `http(s)://` URLs and
//! compiler/test `file:line[:col]` and MSVC `file(line[,col])` locations.

#[cfg(test)]
mod tests;

/// Maximum UTF-8 prefix bytes scanned per terminal line to bound adversarial output cost.
pub const MAX_LINK_SCAN_BYTES: usize = 4096;
/// Maximum links extracted from a single terminal line.
pub const MAX_LINKS_PER_LINE: usize = 64;

/// Semantic kind of a detected clickable terminal link span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalLinkKind {
    /// Safe HTTP or HTTPS web URL (`http://...` or `https://...`).
    Url,
    /// Local filesystem path with 1-based line and optional 1-based column.
    FileLocation,
}

/// One validated clickable span inside a single terminal UTF-8 line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalLink {
    start_byte: usize,
    end_byte: usize,
    path_start: usize,
    path_end: usize,
    kind: TerminalLinkKind,
    line: Option<u64>,
    col: Option<u64>,
}

impl TerminalLink {
    /// Returns the inclusive UTF-8 start byte offset of the clickable span.
    #[must_use]
    pub const fn start_byte(self) -> usize {
        self.start_byte
    }

    /// Returns the exclusive UTF-8 end byte offset of the clickable span.
    #[must_use]
    pub const fn end_byte(self) -> usize {
        self.end_byte
    }

    /// Returns whether this span is a web URL or a local file location.
    #[must_use]
    pub const fn kind(self) -> TerminalLinkKind {
        self.kind
    }

    /// Returns the 1-based line number for `FileLocation` links.
    #[must_use]
    pub const fn line(self) -> Option<u64> {
        self.line
    }

    /// Returns the optional 1-based column number for `FileLocation` links.
    #[must_use]
    pub const fn col(self) -> Option<u64> {
        self.col
    }

    /// Returns the full matched token slice inside `source_line`.
    #[must_use]
    pub fn slice(self, source_line: &str) -> Option<&str> {
        source_line.get(self.start_byte..self.end_byte)
    }

    /// Returns the extracted raw filesystem path slice for `FileLocation` links.
    #[must_use]
    pub fn path(self, source_line: &str) -> Option<&str> {
        if self.kind != TerminalLinkKind::FileLocation {
            return None;
        }
        source_line.get(self.path_start..self.path_end)
    }
}

/// Scans `line` (bounded to [`MAX_LINK_SCAN_BYTES`]) for non-overlapping URLs and file locations.
///
/// Recognizes:
/// - Safe `http://` and `https://` URLs (never misclassified as file paths)
/// - Relative and absolute `path:line[:col]` (`src/main.rs:42:10`, `apps\kode\src\main.rs:120:5`,
///   `./crates/foo/lib.rs:8`, `C:\proj\Cargo.toml:12:3`, `C:/path/file.rs:99`)
/// - Rust compiler / panic arrow output (`--> src/app.rs:17:9`, `-->src/app.rs:17:9`)
/// - MSVC-style parenthesized locations (`file.rs(42,10)`, `src\main.rs(42)`)
#[must_use]
pub fn detect_terminal_links(line: &str) -> Vec<TerminalLink> {
    if line.is_empty()
        || !line
            .bytes()
            .any(|b| matches!(b, b':' | b'/' | b'\\' | b'('))
    {
        return Vec::new();
    }
    let scan_end = floor_char_boundary(line, MAX_LINK_SCAN_BYTES.min(line.len()));
    let haystack = &line[..scan_end];
    let bytes = haystack.as_bytes();
    let mut out = Vec::new();
    let mut cursor = 0_usize;

    while cursor < bytes.len() && out.len() < MAX_LINKS_PER_LINE {
        if bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
            continue;
        }
        let tok_start = cursor;
        while cursor < bytes.len() && !bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if let Some(link) = parse_token(haystack, tok_start, cursor) {
            out.push(link);
        }
    }
    out
}

/// Returns the detected terminal link covering `byte_offset` inside `line`, if any.
#[must_use]
pub fn terminal_link_at_byte(line: &str, byte_offset: usize) -> Option<TerminalLink> {
    detect_terminal_links(line)
        .into_iter()
        .find(|link| byte_offset >= link.start_byte && byte_offset < link.end_byte)
}

/// Trims surrounding punctuation/arrows from one whitespace-delimited token and parses it.
fn parse_token(haystack: &str, tok_start: usize, tok_end: usize) -> Option<TerminalLink> {
    let mut start = tok_start;
    let mut end = tok_end;

    // Strip leading cargo arrow glue (`-->src/lib.rs:10`) and wrapper punctuation.
    loop {
        let slice = &haystack[start..end];
        if let Some(rest) = slice.strip_prefix("-->") {
            start += slice.len() - rest.len();
            continue;
        }
        let first = slice.chars().next()?;
        if matches!(first, '(' | '[' | '<' | '"' | '\'' | '`') {
            start += first.len_utf8();
            continue;
        }
        break;
    }

    // Strip trailing sentence punctuation while preserving balanced `path(line[,col])`.
    loop {
        let slice = &haystack[start..end];
        let last = slice.chars().next_back()?;
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | ']' | '>' | '"' | '\'' | '`') {
            end -= last.len_utf8();
            continue;
        }
        if last == ')' {
            let opens = slice.bytes().filter(|&b| b == b'(').count();
            let closes = slice.bytes().filter(|&b| b == b')').count();
            if closes > opens || !is_msvc_suffix(slice) {
                end -= 1;
                continue;
            }
        }
        break;
    }

    let trimmed = &haystack[start..end];
    if trimmed.is_empty() {
        return None;
    }
    if is_safe_http_url(trimmed) {
        return Some(TerminalLink {
            start_byte: start,
            end_byte: end,
            path_start: start,
            path_end: end,
            kind: TerminalLinkKind::Url,
            line: None,
            col: None,
        });
    }
    if trimmed.contains("://") || is_unsafe_scheme(trimmed) {
        return None;
    }
    if let Some((path, ln, col)) = parse_msvc_location(trimmed) {
        return Some(TerminalLink {
            start_byte: start,
            end_byte: end,
            path_start: start,
            path_end: start + path.len(),
            kind: TerminalLinkKind::FileLocation,
            line: Some(ln),
            col,
        });
    }
    if let Some((path, ln, col)) = parse_colon_location(trimmed) {
        return Some(TerminalLink {
            start_byte: start,
            end_byte: end,
            path_start: start,
            path_end: start + path.len(),
            kind: TerminalLinkKind::FileLocation,
            line: Some(ln),
            col,
        });
    }
    None
}

/// Checks whether `slice` ends with a valid MSVC `(<line>[,<col>])` suffix.
fn is_msvc_suffix(slice: &str) -> bool {
    parse_msvc_location(slice).is_some()
}

/// Parses `<path>(<line>[,<col>])` locations such as `src\main.rs(42,10)` or `file.rs(42)`.
fn parse_msvc_location(token: &str) -> Option<(&str, u64, Option<u64>)> {
    let inner = token.strip_suffix(')')?;
    let (path, coords) = inner.rsplit_once('(')?;
    if !looks_like_file_path(path) || coords.is_empty() {
        return None;
    }
    if let Some((ln_str, col_str)) = coords.split_once(',') {
        let ln = parse_positive_u64(ln_str)?;
        let col = parse_positive_u64(col_str)?;
        return Some((path, ln, Some(col)));
    }
    let ln = parse_positive_u64(coords)?;
    Some((path, ln, None))
}

/// Parses `<path>:<line>[:<col>]`, preserving Windows drive letters such as `C:\src\a.rs:12:3`.
fn parse_colon_location(token: &str) -> Option<(&str, u64, Option<u64>)> {
    let (head, tail) = token.rsplit_once(':')?;
    let tail_num = parse_positive_u64(tail)?;
    if let Some((path, mid)) = head.rsplit_once(':')
        && let Some(line_num) = parse_positive_u64(mid)
        && looks_like_file_path(path)
    {
        return Some((path, line_num, Some(tail_num)));
    }
    if looks_like_file_path(head) {
        return Some((head, tail_num, None));
    }
    None
}

/// Parses a strictly positive ASCII decimal integer (rejecting signs, whitespace, and zero).
fn parse_positive_u64(raw: &str) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value = raw.parse::<u64>().ok()?;
    (value > 0).then_some(value)
}

/// Accepts strictly `http://` and `https://` URLs with a non-empty host portion.
fn is_safe_http_url(candidate: &str) -> bool {
    if candidate.bytes().any(|b| b.is_ascii_control()) {
        return false;
    }
    let lower = candidate.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    let Some(after) = rest else {
        return false;
    };
    !after.is_empty() && !after.starts_with('/') && !after.starts_with(':')
}

/// Rejects dangerous URI schemes even when they omit `://`.
fn is_unsafe_scheme(candidate: &str) -> bool {
    let lower = candidate.to_ascii_lowercase();
    lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower.starts_with("vbscript:")
}

/// Distinguishes plausible source file paths from timestamps (`12:30`), bare drive letters, or dotfiles.
fn looks_like_file_path(path: &str) -> bool {
    if path.is_empty() || path.contains("://") {
        return false;
    }
    let bytes = path.as_bytes();
    if bytes.len() == 1 && bytes[0].is_ascii_alphabetic() {
        return false;
    }
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    if path.contains('/') || path.contains('\\') {
        let last = path.rsplit(['/', '\\']).next().unwrap_or("");
        return !last.is_empty();
    }
    path.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty() && !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// Returns the largest valid UTF-8 character boundary at or below `max_bytes`.
fn floor_char_boundary(text: &str, max_bytes: usize) -> usize {
    let mut idx = max_bytes.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}
