// @author kongweiguang

//! Bounded, generation-aware global workspace search.

mod engine;
mod scan;
mod types;
mod walk;
mod worker;

#[cfg(test)]
mod tests;

pub use engine::{GlobalSearchEngine, SearchError, SearchSource, SearchSubscription};
pub use types::{
    CancelToken, MAX_RETAINED_SEARCH_BYTES, MAX_RETAINED_SEARCH_HITS, SearchBatch,
    SearchGeneration, SearchHit, SearchMode, SearchQuery, SearchTruncationReason,
};
