// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking Git refresh scheduling at open/save/switch and explicit write boundaries.
//!
//! Open/save/switch only *schedule* background Git work (stale state kept with an "updating"
//! marker) so the UI never waits on a subprocess. Explicit write operations reuse the same
//! boundary but may run synchronously for immediate model feedback in tests.

use kode_core::services::DocumentId;

use super::super::KodeWorkbench;

impl KodeWorkbench {
    /// Reuses the explicit open/save Git boundary for the Explorer refresh action.
    pub(crate) fn refresh_git_boundary(&mut self) {
        if let Some(document_id) = self.registry.active_document_id() {
            self.refresh_git(document_id);
        }
    }

    /// Synchronously refreshes Git for tests that assert on the immediately-updated model.
    #[cfg(test)]
    pub(crate) fn refresh_git_for_test(&mut self) {
        self.refresh_git_boundary();
    }

    /// Refreshes the saved document rather than whichever view became active later.
    pub(crate) fn refresh_saved_document(&mut self, document_id: DocumentId) {
        self.schedule_git_refresh(document_id);
    }

    /// Schedules a non-blocking Git snapshot + active-file diff for `document_id`.
    ///
    /// File I/O and UI state update immediately; the Git projection keeps its previous values with
    /// an "updating" marker rather than clearing (no blank flash). Immediate (cheap) validation
    /// errors are surfaced synchronously, while subprocess failures arrive through the frame poll.
    pub(crate) fn schedule_git_refresh(&mut self, document_id: DocumentId) {
        let mut warnings = Vec::new();
        let active_abs = self
            .registry
            .document(document_id)
            .and_then(|tab| tab.buffer().metadata().path().map(std::path::Path::to_path_buf));
        if let Some(ref abs_path) = active_abs {
            self.follow_repo_for_path(abs_path);
        }
        if self.git_multi.open_rx.is_some() {
            // Sub-repo handle is opening asynchronously; `poll_opened_repo` schedules the refresh.
            self.git_refresh_dirty = true;
            return;
        }
        let repo_root = self.active_git_repo_root();
        match self.registry.document(document_id) {
            Some(tab)
                if tab
                    .buffer()
                    .metadata()
                    .path()
                    .is_some_and(|path| path.starts_with(&repo_root)) =>
            {
                let label = tab
                    .buffer()
                    .metadata()
                    .path()
                    .and_then(|p| p.strip_prefix(&repo_root).ok())
                    .map(|rel| rel.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|| tab.display_path().to_string());
                if let Err(warning) = self.git.request_async_diff(&label, tab.buffer()) {
                    warnings.push(warning);
                }
            }
            _ => {}
        }
        if self.git.has_repo() {
            let wake = self.wake.clone();
            let _ = self.git.request_async_refresh(move || {
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
            });
        }
        if warnings.is_empty() {
            // Keep stale state visible; the polled worker will clear/replace it on completion.
            self.git_refresh_dirty = true;
        } else {
            self.finish_git_refresh(warnings);
        }
    }

    /// Contains every Git failure as a notice instead of a document operation failure.
    pub(crate) fn refresh_git(&mut self, document_id: DocumentId) {
        let mut warnings = Vec::new();
        let warning = match self.registry.document(document_id) {
            Some(tab)
                if tab
                    .buffer()
                    .metadata()
                    .path()
                    .is_some_and(|path| path.starts_with(&self.root)) =>
            {
                let label = tab.display_path().to_string();
                self.git.refresh_diff(&label, tab.buffer()).err()
            }
            Some(_) => None,
            None => Some(String::from("Git document state is unavailable")),
        };
        if let Some(warning) = warning {
            warnings.push(warning);
        }
        if let Err(error) = self.git.refresh() {
            warnings.push(error);
        }
        self.finish_git_refresh(warnings);
    }

    /// Keeps Git dirtiness sticky on failure and recomputes it after full success.
    pub(crate) fn finish_git_refresh(&mut self, warnings: Vec<String>) {
        self.git.finish_refresh(warnings);
        self.git_refresh_dirty = self.git.last_warning().is_some()
            || self.registry.documents().any(|entry| {
                entry.buffer().is_dirty() && entry.buffer().metadata().path().is_some()
            });
    }
}
