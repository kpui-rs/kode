// @author kongweiguang

//! Bounded, generation-aware global workspace search.

mod engine;
mod types;
mod walk;
mod worker;

#[cfg(test)]
mod tests;

pub use engine::{GlobalSearchEngine, SearchError, SearchSource, SearchSubscription};
pub use types::{CancelToken, SearchBatch, SearchGeneration, SearchHit, SearchQuery};
