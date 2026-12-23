// @author kongweiguang

//! Typed query, generation, cancellation, and streamed result records.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Monotonic identity assigned to one global search request.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SearchGeneration(pub u64);

/// Cooperative cancellation flag shared by one search generation and its workers.
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    /// Creates a clear cancellation flag.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation for all holders of this token.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// Returns whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// User-controlled literal search options and per-file resource bounds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchQuery {
    /// UTF-8 literal to find; regular-expression syntax is not interpreted.
    pub pattern: String,
    /// Whether ASCII case differences are significant.
    pub case_sensitive: bool,
    /// Whether matches must be surrounded by non-word boundaries.
    pub whole_word: bool,
    /// Whether nested `.gitignore` rules filter files.
    pub respect_gitignore: bool,
    /// Maximum matching results retained from each file.
    pub max_results_per_file: usize,
    /// Maximum number of bytes read from one file.
    pub max_file_bytes: u64,
}

impl SearchQuery {
    /// Creates a bounded case-insensitive query with standard file limits.
    #[must_use]
    pub fn new(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            case_sensitive: false,
            whole_word: false,
            respect_gitignore: true,
            max_results_per_file: 100,
            max_file_bytes: 2 * 1024 * 1024,
        }
    }

    /// Sets ASCII case matching policy.
    #[must_use]
    pub const fn with_case_sensitive(mut self, enabled: bool) -> Self {
        self.case_sensitive = enabled;
        self
    }

    /// Sets whole-word boundary filtering.
    #[must_use]
    pub const fn with_whole_word(mut self, enabled: bool) -> Self {
        self.whole_word = enabled;
        self
    }

    /// Sets whether `.gitignore` rules are applied during traversal.
    #[must_use]
    pub const fn with_respect_gitignore(mut self, enabled: bool) -> Self {
        self.respect_gitignore = enabled;
        self
    }

    /// Sets per-file hit and byte limits.
    #[must_use]
    pub const fn with_limits(mut self, results_per_file: usize, file_bytes: u64) -> Self {
        self.max_results_per_file = results_per_file;
        self.max_file_bytes = file_bytes;
        self
    }
}

/// One 1-based line and byte-column literal match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    /// Normalized workspace-relative file path.
    pub path: String,
    /// One-based source line.
    pub line: u64,
    /// One-based byte column.
    pub column: u64,
    /// Matched UTF-8 text, lossily decoded only for malformed surrounding data.
    pub matched_text: String,
}

/// One bounded UI delivery containing hits or final scan completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchBatch {
    /// Search generation that produced this batch.
    pub generation: SearchGeneration,
    /// New hits in this delivery.
    pub hits: Vec<SearchHit>,
    /// Number of files processed since the preceding delivery, or total on completion.
    pub files_scanned: usize,
    /// Whether traversal and all worker scans have finished.
    pub complete: bool,
}
