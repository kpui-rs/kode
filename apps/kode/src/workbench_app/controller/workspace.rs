// @author kongweiguang
#![deny(unsafe_code)]

//! Workspace explorer and global search polling entry points.

use kode_core::search::SearchQuery;

use super::KodeWorkbench;

impl KodeWorkbench {
    /// Returns the human-readable workspace root directory name for window titles and pills.
    pub(crate) fn workspace_title(&self) -> String {
        self.root
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or("workspace")
            .to_string()
    }

    /// Queues an asynchronous folder expansion for the next workbench frame.
    pub(crate) fn expand_directory(&mut self, relative_directory: &str) -> Result<(), String> {
        self.explorer
            .request_expand(relative_directory.to_owned())
            .map_err(|error| format!("explorer expansion could not start: {error}"))
    }

    /// Toggles one real Explorer directory through the app-owned collapsed projection.
    pub(crate) fn toggle_directory(&mut self, relative_directory: &str) -> Result<bool, String> {
        self.explorer
            .toggle_directory(relative_directory)
            .map_err(|error| format!("explorer toggle could not start: {error}"))
    }

    /// Collapses all projected directories without discarding their stable row identities.
    pub(crate) fn collapse_all_directories(&mut self) {
        self.explorer.collapse_all();
    }

    /// Refreshes loaded Explorer directories and submits a non-blocking async Git ticket.
    pub(crate) fn refresh_workspace(&mut self) -> Result<(), String> {
        self.explorer
            .refresh_loaded()
            .map_err(|error| format!("explorer refresh could not start: {error}"))?;
        let wake = self.wake.clone();
        let _ticket = self.git.request_async_refresh(move || {
            if let Some(handle) = wake.as_ref() {
                handle.notify();
            }
        });
        Ok(())
    }

    /// Expands only the active file's ancestors and selects its stable Explorer row.
    pub(crate) fn locate_active_file(&mut self) -> Result<(), String> {
        let Some(path) = self.active_tab().map(|tab| tab.display_path().to_string()) else {
            return Ok(());
        };
        if path == "Welcome" {
            return Ok(());
        }
        self.explorer
            .locate(&path)
            .map_err(|error| format!("active file could not be located: {error}"))
    }

    /// Polls completed explorer, search, Git status, and LSP diagnostic work on the frame boundary.
    pub(crate) fn poll_services(&mut self) -> (usize, usize) {
        let _ = self.lsp.poll_diagnostics();
        let _ = self.git.poll_async_refresh();
        (self.poll_explorer(), self.poll_search())
    }

    /// Applies watcher batches forwarded from the native filesystem notification loop.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Forwarded from native host WorkspaceWatcher loop")
    )]
    pub(crate) fn apply_workspace_changes(
        &mut self,
        events: &[kode_core::workspace::FsChangeEvent],
    ) -> Result<(), String> {
        self.explorer
            .apply_changes(events)
            .map_err(|error| format!("workspace changes could not be applied: {error}"))
    }

    /// Applies completed explorer work and retains typed failures for visible UI notices.
    pub(crate) fn poll_explorer(&mut self) -> usize {
        let mut applied = 0_usize;
        for outcome in self.explorer.poll_updates() {
            match outcome {
                Ok(()) => applied = applied.saturating_add(1),
                Err(error) => {
                    if self.service_errors.len() >= 16 {
                        self.service_errors.pop_front();
                    }
                    self.service_errors.push_back(error.to_string());
                }
            }
        }
        if let Some(reason) = self.terminal.latest_failure() {
            let formatted = crate::workbench_app::i18n::tr_args(
                "common-term-error",
                &[("reason", kode_core::i18n::ArgValue::Str(&reason))],
            );
            if !self
                .service_errors
                .iter()
                .any(|existing| existing == &formatted)
            {
                if self.service_errors.len() >= 16 {
                    self.service_errors.pop_front();
                }
                self.service_errors.push_back(formatted);
                applied = applied.saturating_add(1);
            }
        }
        applied
    }

    /// Returns the oldest unacknowledged background service error without draining it.
    pub(crate) fn oldest_service_error(&self) -> Option<&str> {
        self.service_errors.front().map(String::as_str)
    }

    /// Removes one service error only after explicit user acknowledgement.
    pub(crate) fn acknowledge_service_error(&mut self) -> bool {
        self.service_errors.pop_front().is_some()
    }

    /// Reports whether Explorer, Search, or Terminal still has asynchronous work in flight.
    #[cfg(test)]
    pub(crate) fn has_pending_async_work(&self) -> bool {
        self.explorer.has_pending()
            || self.search.state() == crate::search_panel::SearchPanelState::Searching
            || self.terminal.has_starting()
    }

    /// Starts a generation-aware global search over the workspace source.
    pub(crate) fn search(&mut self, query: impl Into<String>) -> Result<(), String> {
        self.search_with_options(SearchQuery::new(query))
    }

    /// Starts a generation with the panel's current case, word-boundary, and regex options.
    pub(crate) fn search_with_options(&mut self, query: SearchQuery) -> Result<(), String> {
        if query.pattern.trim().is_empty() {
            self.search
                .close_panel()
                .map_err(|error| format!("workspace search could not close: {error}"))?;
            return Ok(());
        }
        self.search
            .update_query(query)
            .map(|_| ())
            .map_err(|error| format!("workspace search could not start: {error}"))
    }

    /// Polls only ready search batches and returns the newly accepted result count.
    pub(crate) fn poll_search(&mut self) -> usize {
        self.search.poll_updates()
    }

    /// Polls ready search batches and reports whether visible search state or metadata changed.
    pub(crate) fn poll_search_changed(&mut self) -> bool {
        self.search.poll_changed()
    }

    /// Returns the current global search panel lifecycle state for tests.
    #[cfg(test)]
    pub(crate) const fn search_state(&self) -> crate::search_panel::SearchPanelState {
        self.search.state()
    }

    /// Returns the retained global search hit count for wheel clamping.
    pub(crate) fn search_hit_count(&self) -> usize {
        self.search.hits().len()
    }

    /// Returns the current Outline declaration count for wheel clamping.
    pub(crate) fn outline_symbol_count(&self) -> usize {
        self.editor
            .symbols()
            .map_or(0, |symbols| symbols.declarations().len())
    }

    /// Returns the current Problems list count for wheel clamping.
    pub(crate) fn problem_count(&self, project_scope: bool) -> usize {
        let (errors, warnings) = if project_scope {
            self.lsp.project_diagnostic_counts()
        } else {
            self.lsp.diagnostic_counts()
        };
        errors.saturating_add(warnings)
    }
}
