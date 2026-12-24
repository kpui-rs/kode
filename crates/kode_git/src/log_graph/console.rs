// @author kongweiguang

//! Bounded, secret-redacted Git console ring buffer for the `Console` tab.

use std::collections::VecDeque;

/// Default maximum number of retained Git console audit entries.
pub const DEFAULT_CONSOLE_CAPACITY: usize = 256;
/// Maximum byte length retained for one redacted stderr payload.
const MAX_STDERR_BYTES: usize = 1024;

/// One structured, sanitized Git command audit entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitConsoleEntry {
    /// Timestamp in Unix milliseconds.
    pub timestamp_ms: u64,
    /// Repository display name.
    pub repo_name: String,
    /// Monotonic operation identifier.
    pub op_id: u64,
    /// Short operation label (never contains raw tokens or credentials).
    pub command_label: String,
    /// Execution duration in milliseconds.
    pub duration_ms: u64,
    /// Subprocess exit code when available.
    pub exit_code: Option<i32>,
    /// Bounded stderr output with secrets redacted.
    pub stderr_redacted: String,
}

/// Bounded FIFO ring buffer storing sanitized Git command execution records.
#[derive(Clone, Debug)]
pub struct GitConsoleLog {
    capacity: usize,
    next_op_id: u64,
    entries: VecDeque<GitConsoleEntry>,
}

impl Default for GitConsoleLog {
    fn default() -> Self {
        Self::new(DEFAULT_CONSOLE_CAPACITY)
    }
}

impl GitConsoleLog {
    /// Creates a ring buffer bounded to at least one entry.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            next_op_id: 1,
            entries: VecDeque::new(),
        }
    }

    /// Appends one sanitized entry, evicting the oldest record when full.
    pub fn record(
        &mut self,
        timestamp_ms: u64,
        repo_name: impl Into<String>,
        command_label: impl Into<String>,
        duration_ms: u64,
        exit_code: Option<i32>,
        raw_stderr: &str,
    ) -> u64 {
        let op_id = self.next_op_id;
        self.next_op_id = self.next_op_id.saturating_add(1);
        if self.entries.len() >= self.capacity {
            let _ = self.entries.pop_front();
        }
        let command_label = redact_sensitive_text(&command_label.into());
        let stderr_redacted = truncate_utf8(&redact_sensitive_text(raw_stderr), MAX_STDERR_BYTES);
        self.entries.push_back(GitConsoleEntry {
            timestamp_ms,
            repo_name: repo_name.into(),
            op_id,
            command_label,
            duration_ms,
            exit_code,
            stderr_redacted,
        });
        op_id
    }

    /// Returns entries in chronological order.
    #[must_use]
    pub fn entries(&self) -> &VecDeque<GitConsoleEntry> {
        &self.entries
    }

    /// Removes all retained console audit entries.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Returns the configured maximum ring capacity.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Returns the current number of stored entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no console entries are stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Redacts credentials, bearer headers, URL userinfo secrets, and common token prefixes.
#[must_use]
pub fn redact_sensitive_text(input: &str) -> String {
    let mut output = redact_url_userinfo(input);
    for key in [
        "token=",
        "password=",
        "passwd=",
        "secret=",
        "api_key=",
        "apikey=",
        "access_token=",
        "bearer ",
        "authorization:",
    ] {
        output = redact_key_value(&output, key);
    }
    for prefix in [
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat_",
        "glpat-",
        "sk-",
        "AKIA",
    ] {
        output = redact_prefixed_token(&output, prefix);
    }
    output
}

fn redact_url_userinfo(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(scheme_pos) = rest.find("://") {
        let after_scheme = &rest[scheme_pos + 3..];
        let boundary = after_scheme
            .find(['/', ' ', '\t', '\r', '\n', '"', '\''])
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..boundary];
        result.push_str(&rest[..scheme_pos + 3]);
        if let Some(at_pos) = authority.rfind('@') {
            result.push_str("***@");
            result.push_str(&authority[at_pos + 1..]);
        } else {
            result.push_str(authority);
        }
        rest = &after_scheme[boundary..];
    }
    result.push_str(rest);
    result
}

fn redact_key_value(input: &str, needle_lower: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0_usize;
    let lower = input.to_lowercase();
    while let Some(rel) = lower[cursor..].find(needle_lower) {
        let start = cursor + rel;
        let val_start = start + needle_lower.len();
        result.push_str(&input[cursor..val_start]);
        let tail = &input[val_start..];
        let trimmed_ws = tail.len() - tail.trim_start_matches([' ', '\t']).len();
        result.push_str(&tail[..trimmed_ws]);
        let secret_start = val_start + trimmed_ws;
        let secret_len = input[secret_start..]
            .find([' ', '\t', '\r', '\n', '&', ';', '"', '\'', ','])
            .unwrap_or(input.len() - secret_start);
        if secret_len > 0 {
            result.push_str("[REDACTED]");
        }
        cursor = secret_start + secret_len;
    }
    result.push_str(&input[cursor..]);
    result
}

fn redact_prefixed_token(input: &str, prefix: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(prefix) {
        result.push_str(&rest[..pos]);
        let after = &rest[pos + prefix.len()..];
        let len = after
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
            .unwrap_or(after.len());
        if len >= 6 {
            result.push_str("[REDACTED]");
        } else {
            result.push_str(&rest[pos..pos + prefix.len() + len]);
        }
        rest = &after[len..];
    }
    result.push_str(rest);
    result
}

fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}
