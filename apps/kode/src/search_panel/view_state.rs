// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "B/E search panel view state methods exercised by unit tests; some routes not yet connected."
)]

//! Presentation state for grouped global search trees, glob filters, and replace confirmation.

use std::collections::BTreeSet;

use kode_core::search::{ReplaceReloadAction, SearchScopeConfig, SearchViewMode};
use kode_core::search_groups::GlobFilter;

use super::modal_state::SearchModalState;
use super::replace::GlobalReplaceReport;
use super::replace::preview::ReplacePreviewSummary;
use super::replace_regex::validate_regex_syntax_detail;

/// Opacity applied to stale search results while a newer search generation is running.
pub(crate) use crate::workbench_app::chrome::tokens::SEARCH_DIM_OPACITY;

/// Normalizes path separators to `/` and strips leading `./` prefixes.
pub(crate) fn normalize_search_path(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    let mut slice = replaced.as_str();
    while let Some(rest) = slice.strip_prefix("./") {
        slice = rest;
    }
    slice.to_owned()
}

/// Returns a detailed syntax error when `pattern` is an invalid regular expression, else `None`.
///
/// Validates syntactically with zero buffer allocation per frame; authoritative validation still
/// comes from `SearchPanelController::regex_error()`.
#[must_use]
pub(crate) fn regex_pattern_error(pattern: &str) -> Option<String> {
    if pattern.trim().is_empty() {
        return None;
    }
    validate_regex_syntax_detail(pattern)
}

/// Tracks collapsed file headers inside the grouped global search result tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchTreeState {
    collapsed_files: BTreeSet<String>,
}

impl SearchTreeState {
    /// Creates an empty tree state where all file groups start expanded.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns whether the given normalized or raw workspace-relative path is collapsed.
    #[must_use]
    pub(crate) fn is_collapsed(&self, path: &str) -> bool {
        let normalized = normalize_search_path(path);
        self.collapsed_files.contains(&normalized)
    }

    /// Toggles collapse state for one file header and returns `true` when it is now collapsed.
    pub(crate) fn toggle_file(&mut self, path: &str) -> bool {
        let normalized = normalize_search_path(path);
        if self.collapsed_files.remove(&normalized) {
            false
        } else {
            self.collapsed_files.insert(normalized);
            true
        }
    }

    /// Sets collapse state for one file path explicitly.
    pub(crate) fn set_collapsed(&mut self, path: &str, collapsed: bool) {
        let normalized = normalize_search_path(path);
        if collapsed {
            self.collapsed_files.insert(normalized);
        } else {
            self.collapsed_files.remove(&normalized);
        }
    }

    /// Collapses every file path supplied by the active grouped search result.
    pub(crate) fn collapse_all<I, S>(&mut self, paths: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        for path in paths {
            self.collapsed_files
                .insert(normalize_search_path(path.as_ref()));
        }
    }

    /// Expands all file groups by clearing the collapsed set.
    pub(crate) fn expand_all(&mut self) {
        self.collapsed_files.clear();
    }

    /// Drops collapsed entries that no longer exist in the latest result snapshot.
    pub(crate) fn prune_missing(&mut self, active_paths: &BTreeSet<String>) {
        self.collapsed_files
            .retain(|path| active_paths.contains(path));
    }

    /// Returns the number of currently collapsed file groups.
    #[must_use]
    pub(crate) fn collapsed_count(&self) -> usize {
        self.collapsed_files.len()
    }

    /// Returns an iterator over collapsed normalized file paths.
    pub(crate) fn collapsed_paths(&self) -> impl Iterator<Item = &str> {
        self.collapsed_files.iter().map(String::as_str)
    }
}

/// Include/exclude glob filter input specs backed by `kode_core::search_groups::GlobFilter`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchFilterState {
    /// Whether the include/exclude filter row is expanded below the query toolbar.
    pub(crate) open: bool,
    /// Comma-separated include patterns (for example `*.rs, src/**`).
    pub(crate) include_spec: String,
    /// Comma-separated exclude patterns (for example `target/**, *.log`).
    pub(crate) exclude_spec: String,
}

impl SearchFilterState {
    /// Creates a new filter state with empty include and exclude specs.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns `true` when at least one non-empty include or exclude token is configured.
    #[must_use]
    pub(crate) fn has_active_filter(&self) -> bool {
        !self.compile().is_empty()
    }

    /// Compiles both input specs into one `kode_core::search_groups::GlobFilter`.
    ///
    /// Empty tokens are ignored, and tokens in `exclude_spec` are normalized with a single
    /// leading `!` so callers never need to type negation prefixes manually.
    #[must_use]
    pub(crate) fn compile(&self) -> GlobFilter {
        let mut combined = Vec::new();
        for token in kode_core::search::split_glob_patterns(&self.include_spec) {
            combined.push(token);
        }
        for token in kode_core::search::split_glob_patterns(&self.exclude_spec) {
            let body = token.trim_start_matches('!').trim();
            if !body.is_empty() {
                combined.push(format!("!{body}"));
            }
        }
        if combined.is_empty() {
            GlobFilter::default()
        } else {
            GlobFilter::parse(&combined.join(", "))
        }
    }

    /// Clears both include and exclude glob inputs.
    pub(crate) fn clear(&mut self) {
        self.include_spec.clear();
        self.exclude_spec.clear();
    }
}

/// UI state for the expandable global Replace row and multi-file confirmation prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchReplaceUiState {
    /// Whether the replace input and action row are visible.
    pub(crate) expanded: bool,
    /// Current replacement text draft.
    pub(crate) replacement: String,
    /// Whether replacements mirror the casing style (`lower`, `Title`, `UPPER`) of each match.
    pub(crate) preserve_case: bool,
    /// Pending confirmation metadata `(file_count, match_count)` before multi-file Replace All.
    pub(crate) confirm_pending: Option<(usize, usize)>,
    /// Non-mutating before/after line preview backing the Replace All confirmation UI.
    pub(crate) preview: Option<ReplacePreviewSummary>,
    /// Last honest execution report surfaced for partial-failure recovery feedback.
    pub(crate) last_report: Option<GlobalReplaceReport>,
    /// Optional inline status or error message displayed below the replace actions.
    pub(crate) status_message: Option<String>,
}

impl SearchReplaceUiState {
    /// Toggles the expandable Replace row and cancels any stale confirmation prompt.
    pub(crate) fn toggle_expanded(&mut self) -> bool {
        self.expanded = !self.expanded;
        if !self.expanded {
            self.confirm_pending = None;
            self.preview = None;
        }
        self.expanded
    }

    /// Arms confirmation when replacing across multiple files, or returns `true` for immediate run.
    pub(crate) fn request_replace_all(&mut self, file_count: usize, match_count: usize) -> bool {
        if file_count == 0 || match_count == 0 {
            self.confirm_pending = None;
            return false;
        }
        if file_count > 1 {
            self.confirm_pending = Some((file_count, match_count));
            false
        } else {
            self.confirm_pending = None;
            true
        }
    }

    /// Cancels any pending multi-file confirmation prompt.
    pub(crate) fn cancel_confirm(&mut self) {
        self.confirm_pending = None;
        self.preview = None;
    }

    /// Consumes a pending confirmation prompt, returning `true` when one was active.
    pub(crate) fn confirm_replace_all(&mut self) -> bool {
        self.preview = None;
        self.confirm_pending.take().is_some()
    }

    /// Stores the final execution report and derives a concise localized status summary.
    pub(crate) fn record_report(&mut self, report: GlobalReplaceReport) {
        self.confirm_pending = None;
        self.preview = None;
        self.status_message = Some(report.summary_label());
        self.last_report = Some(report);
    }

    /// Clears the last report and inline status banner.
    pub(crate) fn clear_feedback(&mut self) {
        self.last_report = None;
        self.status_message = None;
    }
}

/// Complete presentation state bundle for Wave 8 / Wave D grouped global search and replace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchPanelViewState {
    pub(crate) tree: SearchTreeState,
    pub(crate) filters: SearchFilterState,
    pub(crate) replace: SearchReplaceUiState,
    pub(crate) view_mode: SearchViewMode,
    pub(crate) scope: SearchScopeConfig,
    pub(crate) dismissed_hits: BTreeSet<(String, u64, u64)>,
    pub(crate) dismissed_files: BTreeSet<String>,
    pub(crate) refreshing: bool,
    pub(crate) debounce_deadline_ms: Option<u64>,
    pub(crate) browse_deadline_ms: Option<u64>,
    pub(crate) conflict_queue: Vec<ReplaceReloadAction>,
    pub(crate) modal: SearchModalState,
}

impl SearchPanelViewState {
    /// Returns the active opacity for the result list (`0.45` while scanning a newer generation).
    #[must_use]
    pub(crate) const fn effective_results_opacity(&self) -> f32 {
        if self.refreshing {
            SEARCH_DIM_OPACITY
        } else {
            1.0
        }
    }

    /// Toggles between hierarchical `Tree` and compact `Flat` search result rendering.
    pub(crate) fn toggle_view_mode(&mut self) -> SearchViewMode {
        self.view_mode = match self.view_mode {
            SearchViewMode::Tree => SearchViewMode::Flat,
            SearchViewMode::Flat => SearchViewMode::Tree,
        };
        self.scope.view_mode = self.view_mode;
        self.view_mode
    }

    /// Marks one normalized hit `(path, line, col)` as dismissed from visible results.
    pub(crate) fn dismiss_hit(&mut self, path: &str, line: u64, column: u64) {
        self.dismissed_hits
            .insert((normalize_search_path(path), line, column));
    }

    /// Marks one normalized file path as dismissed from visible results.
    pub(crate) fn dismiss_file(&mut self, path: &str) {
        self.dismissed_files.insert(normalize_search_path(path));
    }

    /// Returns whether an individual hit or its enclosing file has been dismissed.
    #[must_use]
    pub(crate) fn is_hit_dismissed(&self, path: &str, line: u64, column: u64) -> bool {
        let normalized = normalize_search_path(path);
        self.dismissed_files.contains(&normalized)
            || self.dismissed_hits.contains(&(normalized, line, column))
    }

    /// Returns whether an entire file group has been dismissed.
    #[must_use]
    pub(crate) fn is_file_dismissed(&self, path: &str) -> bool {
        self.dismissed_files.contains(&normalize_search_path(path))
    }

    /// Single source of truth filtering dismissed hits for modal rendering, preview, and navigation.
    #[must_use]
    pub(crate) fn visible_hits<'a>(
        &self,
        hits: &'a [kode_core::search::SearchHit],
    ) -> Vec<&'a kode_core::search::SearchHit> {
        hits.iter()
            .filter(|h| !self.is_hit_dismissed(&h.path, h.line, h.column))
            .collect()
    }

    /// Returns the number of non-dismissed hits visible in modal and Search dock navigation.
    #[must_use]
    pub(crate) fn visible_hit_count(&self, hits: &[kode_core::search::SearchHit]) -> usize {
        hits.iter()
            .filter(|h| !self.is_hit_dismissed(&h.path, h.line, h.column))
            .count()
    }

    /// Returns the visible hit at `index` clamped to the non-dismissed hit list.
    #[must_use]
    pub(crate) fn visible_hit_at<'a>(
        &self,
        hits: &'a [kode_core::search::SearchHit],
        index: usize,
    ) -> Option<(&'a kode_core::search::SearchHit, usize)> {
        let visible = self.visible_hits(hits);
        if visible.is_empty() {
            return None;
        }
        let clamped = index.min(visible.len() - 1);
        Some((visible[clamped], clamped))
    }

    /// Builds the unified `ReplacementTemplate` matching live search and replace options.
    #[must_use]
    pub(crate) fn replacement_template(
        &self,
        pattern: &str,
        options: super::replace::preview::ReplacePreviewOptions,
    ) -> super::replace_regex::ReplacementTemplate {
        super::replace_regex::ReplacementTemplate::new(
            pattern,
            self.replace.replacement.as_str(),
            super::replace::preview::ReplacePreviewOptions {
                preserve_case: self.replace.preserve_case,
                ..options
            },
        )
    }

    /// Clears all per-hit and per-file dismissals when starting a fresh query.
    pub(crate) fn clear_dismissed(&mut self) {
        self.dismissed_hits.clear();
        self.dismissed_files.clear();
    }

    /// Enters refreshing mode so old results remain visible at `0.45` opacity without flashing.
    pub(crate) fn begin_refresh(&mut self) {
        self.refreshing = true;
        self.replace.cancel_confirm();
        self.clear_dismissed();
    }

    /// Leaves refreshing mode once the active generation completes.
    pub(crate) fn finish_refresh(&mut self) {
        self.refreshing = false;
        self.debounce_deadline_ms = None;
    }

    /// Schedules a short preview debounce so arrow-keying through hits does not open tabs.
    pub(crate) fn schedule_preview(&mut self, now_ms: u64, delay_ms: u64) {
        self.browse_deadline_ms = Some(now_ms.saturating_add(delay_ms));
    }

    /// Consumes the preview debounce once its deadline has elapsed.
    pub(crate) fn take_due_preview(&mut self, now_ms: u64) -> bool {
        match self.browse_deadline_ms {
            Some(deadline) if now_ms >= deadline => {
                self.browse_deadline_ms = None;
                true
            }
            _ => false,
        }
    }

    /// Records structured reload/conflict/CAS outcomes from Global Replace All.
    pub(crate) fn record_reload_actions(&mut self, actions: Vec<ReplaceReloadAction>) {
        self.conflict_queue = actions;
    }

    /// Counts unresolved dirty-buffer conflicts produced by the most recent replace pass.
    #[must_use]
    pub(crate) fn dirty_conflict_count(&self) -> usize {
        self.conflict_queue
            .iter()
            .filter(|a| matches!(a, ReplaceReloadAction::ConflictDirtyBuffer { .. }))
            .count()
    }

    /// Synchronizes modal `SingleLineInput` mirrors with legacy string fields after edits.
    pub(crate) fn sync_inputs_to_specs(&mut self) {
        self.filters.include_spec = self.modal.include_input.text().to_owned();
        self.filters.exclude_spec = self.modal.exclude_input.text().to_owned();
        self.replace.replacement = self.modal.replace_input.text().to_owned();
    }

    /// Synchronizes modal `SingleLineInput` buffers from legacy string fields before editing.
    pub(crate) fn sync_specs_to_inputs(&mut self) {
        self.modal
            .include_input
            .sync_from_external(&self.filters.include_spec);
        self.modal
            .exclude_input
            .sync_from_external(&self.filters.exclude_spec);
        self.modal
            .replace_input
            .sync_from_external(&self.replace.replacement);
    }
}

#[cfg(test)]
#[path = "view_state_tests.rs"]
mod tests;
