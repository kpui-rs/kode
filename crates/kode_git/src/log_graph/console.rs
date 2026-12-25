// @author kongweiguang

//! Bounded, secret-redacted Git console ring buffer for the `Console` tab.

use std::collections::VecDeque;

/// Default maximum number of retained Git console audit entries (`2000`).
pub const DEFAULT_CONSOLE_CAPACITY: usize = 2_000;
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

    /// Returns a newest-first slice `[offset .. offset + limit]` for virtualized console views.
    #[must_use]
    pub fn window_newest_first(&self, offset: usize, limit: usize) -> Vec<&GitConsoleEntry> {
        self.entries.iter().rev().skip(offset).take(limit).collect()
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
    crate::redact::redact_text(input)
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
