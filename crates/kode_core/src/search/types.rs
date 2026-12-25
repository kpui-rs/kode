// @author kongweiguang

//! Typed query, generation, cancellation, and streamed result records.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Maximum number of hits retained by one global search generation.
pub const MAX_RETAINED_SEARCH_HITS: usize = 100_000;

/// Maximum retained hit payload in bytes for one global search generation.
pub const MAX_RETAINED_SEARCH_BYTES: usize = 16_777_216;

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

/// Selects the shared buffer kernel's literal or regex matching behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchMode {
    /// Search for a literal string.
    #[default]
    Literal,
    /// Interpret the pattern using the buffer kernel's regex syntax.
    Regex,
}

/// User-controlled search options and optional per-file limits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchQuery {
    /// UTF-8 literal or regular-expression pattern.
    pub pattern: String,
    /// Whether Unicode case differences are significant.
    pub case_sensitive: bool,
    /// Whether matches must be surrounded by non-word boundaries.
    pub whole_word: bool,
    /// Whether nested `.gitignore` rules filter files.
    pub respect_gitignore: bool,
    /// Optional maximum matching results retained from one file.
    pub max_results_per_file: usize,
    /// Optional maximum number of bytes scanned from one file.
    pub max_file_bytes: u64,
    /// Matching mode passed to `kode_buffer::search`.
    pub mode: SearchMode,
    /// Optional brace-aware include glob patterns (`**/*.rs`, `crates/{a,b}/**`).
    pub include_globs: Vec<String>,
    /// Optional brace-aware exclude glob patterns (`**/target/**`, `*.lock`).
    pub exclude_globs: Vec<String>,
}

impl SearchQuery {
    /// Creates a case-insensitive query with no per-file cutoff.
    #[must_use]
    pub fn new(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            case_sensitive: false,
            whole_word: false,
            respect_gitignore: true,
            max_results_per_file: usize::MAX,
            max_file_bytes: u64::MAX,
            mode: SearchMode::Literal,
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
        }
    }

    /// Sets Unicode case matching policy.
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

    /// Selects regular-expression matching through the shared buffer kernel.
    #[must_use]
    pub const fn with_regex(mut self, enabled: bool) -> Self {
        self.mode = if enabled {
            SearchMode::Regex
        } else {
            SearchMode::Literal
        };
        self
    }

    /// Sets explicit per-file limits; exceeding either limit is reported in completion metadata.
    #[must_use]
    pub const fn with_limits(mut self, results_per_file: usize, file_bytes: u64) -> Self {
        self.max_results_per_file = results_per_file;
        self.max_file_bytes = file_bytes;
        self
    }

    /// Restricts traversal to paths matching at least one include glob pattern.
    #[must_use]
    pub fn with_include_globs(mut self, globs: impl IntoIterator<Item = String>) -> Self {
        self.include_globs = globs.into_iter().collect();
        self
    }

    /// Excludes traversal paths matching any exclude glob pattern.
    #[must_use]
    pub fn with_exclude_globs(mut self, globs: impl IntoIterator<Item = String>) -> Self {
        self.exclude_globs = globs.into_iter().collect();
        self
    }

    /// Returns the selected matching mode.
    #[must_use]
    pub const fn mode(&self) -> SearchMode {
        self.mode
    }
}

/// Reason a generation stopped retaining further matches.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchTruncationReason {
    /// The generation reached its hard retained hit count.
    HitLimit,
    /// The generation reached its hard retained payload byte budget.
    ByteLimit,
    /// A caller configured a per-file result count and it was reached.
    PerFileHitLimit,
    /// A caller configured a per-file scan byte count and it was reached.
    FileSizeLimit,
}

/// Explicit typed notice when the requested search mode cannot be honored exactly.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchModeNotice {
    /// Regex was requested but the logical text exceeds the exact-regex byte budget.
    RegexSizeLimitExceeded {
        /// Normalized workspace-relative path of the affected file.
        path: String,
        /// Logical UTF-8 byte length that exceeded the budget.
        file_bytes: u64,
        /// Configured exact-regex byte budget.
        limit: u64,
    },
    /// Only streaming exact literal matching is guaranteed above the regex budget.
    ExactLiteralOnly {
        /// Normalized workspace-relative path of the affected file.
        path: String,
    },
}

/// One 1-based line and byte-column literal or regex match with worker-precomputed snippet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    /// Normalized workspace-relative file path.
    pub path: String,
    /// One-based source line.
    pub line: u64,
    /// One-based byte column.
    pub column: u64,
    /// Complete UTF-8 text matched by the query.
    pub matched_text: String,
    /// Worker-precomputed single-line clamped snippet (`<= 240` chars, zero UI disk I/O).
    pub snippet: Arc<str>,
    /// Safe UTF-8 byte range of the matched token inside `snippet`.
    pub snippet_match_bytes: core::ops::Range<usize>,
}

/// One bounded UI delivery containing hits or cumulative generation metadata.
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
    /// Whether a configured or hard result budget stopped the search early.
    pub truncated: bool,
    /// First limit that stopped retaining matches.
    pub truncation_reason: Option<SearchTruncationReason>,
    /// Cumulative retained payload, including hit records and their UTF-8 strings.
    pub retained_bytes: usize,
    /// Cumulative number of retained hits.
    pub hit_count: usize,
    /// Files skipped because their content contained a NUL byte.
    pub files_skipped_binary: usize,
    /// Files skipped because their content was not valid UTF-8.
    pub files_skipped_invalid_utf8: usize,
    /// File or directory reads that failed.
    pub files_unreadable: usize,
    /// Dirty snapshots that changed before their matches could be published.
    pub dirty_revisions_dropped: usize,
    /// Explicit mode notices for files where the requested mode could not be honored.
    pub mode_notices: Vec<SearchModeNotice>,
}
