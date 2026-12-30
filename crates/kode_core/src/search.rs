// @author kongweiguang

//! Bounded, generation-aware global workspace search.

mod engine;
mod globs;
mod registry_source;
mod replace;
mod scan;
mod session;
mod sha256;
mod snippet;
mod types;
mod walk;
mod worker;

#[cfg(test)]
mod parallel_tests;
#[cfg(test)]
mod tests;

pub use engine::{GlobalSearchEngine, SearchError, SearchSource, SearchSubscription};
pub use globs::{GlobFilter, split_glob_patterns};
pub use registry_source::RegistrySearchSource;
pub use replace::{
    DiskFingerprint, EncodingMeta, RegistryReplaceGuard, ReplaceAllExecutor, ReplaceAllReport,
    ReplaceItemOutcome, ReplaceOwnerGuard, ReplacePlanItem, SourceKind, StaleReason,
};
pub use session::SearchSessionState;
pub use sha256::content_digest_256;
pub(crate) use walk::configured_worker_threads;
pub use snippet::{
    BROWSE_DELAY_MS, CasFileSnapshot, GlobalReplacePlanner, MAX_GLOBAL_SEARCH_DISPLAY_HITS,
    MAX_GLOBAL_SEARCH_FILE_BYTES, MAX_SNIPPET_CHARS, ReplacePlanDecision, ReplaceReloadAction,
    ReplaceTargetState, SEARCH_DELAY_MS, SEARCH_STREAM_BATCH_HITS, SEARCH_STREAM_FLUSH_MS,
    SearchScopeConfig, SearchScopeKind, SearchViewMode, extract_clamped_snippet,
    extract_snippet_from_buffer, worker_thread_count,
};
pub use types::{
    CancelToken, MAX_RETAINED_SEARCH_BYTES, MAX_RETAINED_SEARCH_HITS, SearchBatch,
    SearchGeneration, SearchHit, SearchMode, SearchModeNotice, SearchQuery, SearchTruncationReason,
};
