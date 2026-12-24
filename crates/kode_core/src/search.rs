// @author kongweiguang

//! Bounded, generation-aware global workspace search.

mod engine;
mod registry_source;
mod replace;
mod scan;
mod session;
mod types;
mod walk;
mod worker;

#[cfg(test)]
mod tests;

pub use engine::{GlobalSearchEngine, SearchError, SearchSource, SearchSubscription};
pub use registry_source::RegistrySearchSource;
pub use replace::{
    DiskFingerprint, EncodingMeta, RegistryReplaceGuard, ReplaceAllExecutor, ReplaceAllReport,
    ReplaceItemOutcome, ReplaceOwnerGuard, ReplacePlanItem, SourceKind, StaleReason,
};
pub use session::SearchSessionState;
pub use types::{
    CancelToken, MAX_RETAINED_SEARCH_BYTES, MAX_RETAINED_SEARCH_HITS, SearchBatch,
    SearchGeneration, SearchHit, SearchMode, SearchModeNotice, SearchQuery, SearchTruncationReason,
};
