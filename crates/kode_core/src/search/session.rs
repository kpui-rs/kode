// @author kongweiguang

//! Stateful search-session wrapper preserving valid results across invalid regex input.

use super::engine::SearchError;
use super::types::{SearchBatch, SearchQuery};

/// Stateful search-session wrapper that retains the last valid batch when a regex is invalid.
///
/// Compiling an invalid regex must never destroy previously displayed highlights. This wrapper
/// keeps the last valid [`SearchBatch`], marks it stale, records the typed error, and disables
/// replace until a valid query succeeds again.
#[derive(Debug, Default)]
pub struct SearchSessionState {
    last_valid_batch: Option<SearchBatch>,
    last_valid_query: Option<SearchQuery>,
    results_stale: bool,
    regex_error: Option<String>,
    replace_enabled: bool,
}

impl SearchSessionState {
    /// Creates an empty session with replacement disabled until a valid query succeeds.
    #[must_use]
    pub fn new() -> Self {
        Self {
            last_valid_batch: None,
            last_valid_query: None,
            results_stale: false,
            regex_error: None,
            replace_enabled: false,
        }
    }

    /// Applies a query outcome, preserving the last valid batch when regex compilation fails.
    ///
    /// A successful outcome replaces the retained batch and re-enables replace. An invalid
    /// pattern keeps the previous batch, marks it stale, records the error, and disables replace.
    pub fn apply_outcome(
        &mut self,
        query: &SearchQuery,
        outcome: Result<SearchBatch, SearchError>,
    ) {
        match outcome {
            Ok(batch) => {
                self.last_valid_batch = Some(batch);
                self.last_valid_query = Some(query.clone());
                self.results_stale = false;
                self.regex_error = None;
                self.replace_enabled = true;
            }
            Err(SearchError::InvalidPattern { pattern }) => {
                self.results_stale = self.last_valid_batch.is_some();
                self.regex_error = Some(format!("invalid regular-expression pattern: {pattern}"));
                self.replace_enabled = false;
            }
            Err(_) => {
                self.replace_enabled = false;
            }
        }
    }

    /// Returns the last valid batch, if any.
    #[must_use]
    pub fn last_valid_batch(&self) -> Option<&SearchBatch> {
        self.last_valid_batch.as_ref()
    }

    /// Returns the last valid query, if any.
    #[must_use]
    pub fn last_valid_query(&self) -> Option<&SearchQuery> {
        self.last_valid_query.as_ref()
    }

    /// Returns whether displayed results are stale due to a subsequent invalid query.
    #[must_use]
    pub const fn results_stale(&self) -> bool {
        self.results_stale
    }

    /// Returns whether replace operations are currently enabled.
    #[must_use]
    pub const fn replace_enabled(&self) -> bool {
        self.replace_enabled
    }

    /// Returns the typed regex error message, if the last query was invalid.
    #[must_use]
    pub fn regex_error(&self) -> Option<&str> {
        self.regex_error.as_deref()
    }

    /// Clears all session state, disabling replace until the next valid query.
    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::SearchGeneration;

    fn make_batch(generation: u64, hit_count: usize) -> SearchBatch {
        SearchBatch {
            generation: SearchGeneration(generation),
            hits: Vec::new(),
            files_scanned: 1,
            complete: true,
            truncated: false,
            truncation_reason: None,
            retained_bytes: 0,
            hit_count,
            files_skipped_binary: 0,
            files_skipped_invalid_utf8: 0,
            files_unreadable: 0,
            dirty_revisions_dropped: 0,
            mode_notices: Vec::new(),
        }
    }

    #[test]
    fn invalid_regex_preserves_previous_batch_and_disables_replace() {
        let mut session = SearchSessionState::new();
        assert!(!session.replace_enabled());

        let valid_query = SearchQuery::new("foo").with_regex(true);
        session.apply_outcome(&valid_query, Ok(make_batch(1, 5)));
        assert!(session.replace_enabled());
        assert!(!session.results_stale());
        assert_eq!(session.last_valid_batch().map(|b| b.hit_count), Some(5));

        let invalid_query = SearchQuery::new("[invalid").with_regex(true);
        session.apply_outcome(
            &invalid_query,
            Err(SearchError::InvalidPattern {
                pattern: "[invalid".to_string(),
            }),
        );
        assert!(!session.replace_enabled());
        assert!(session.results_stale());
        assert!(session.regex_error().is_some());
        // Previous valid batch is retained.
        assert_eq!(session.last_valid_batch().map(|b| b.hit_count), Some(5));

        // A new valid query re-enables replace and clears stale state.
        let new_valid = SearchQuery::new("bar").with_regex(true);
        session.apply_outcome(&new_valid, Ok(make_batch(2, 3)));
        assert!(session.replace_enabled());
        assert!(!session.results_stale());
        assert!(session.regex_error().is_none());
        assert_eq!(session.last_valid_batch().map(|b| b.hit_count), Some(3));
    }

    #[test]
    fn invalid_regex_without_prior_batch_reports_not_stale() {
        let mut session = SearchSessionState::new();
        let invalid_query = SearchQuery::new("[invalid").with_regex(true);
        session.apply_outcome(
            &invalid_query,
            Err(SearchError::InvalidPattern {
                pattern: "[invalid".to_string(),
            }),
        );
        assert!(!session.results_stale());
        assert!(!session.replace_enabled());
        assert!(session.last_valid_batch().is_none());
    }
}
