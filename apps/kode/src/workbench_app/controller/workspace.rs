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

    /// Refreshes loaded Explorer directories and the explicit Git projection boundary.
    pub(crate) fn refresh_workspace(&mut self) -> Result<(), String> {
        self.explorer
            .refresh_loaded()
            .map_err(|error| format!("explorer refresh could not start: {error}"))?;
        self.refresh_git_boundary();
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

    /// Polls completed explorer and search generations on the app-owned frame boundary.
    pub(crate) fn poll_services(&mut self) -> (usize, usize) {
        (self.poll_explorer(), self.poll_search())
    }

    /// Applies watcher batches after the interactive host receives filesystem notifications.
    #[allow(
        dead_code,
        reason = "The native workbench host connects filesystem notifications to this handler."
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
        if let Some(reason) = self.terminal.latest_failure()
            && !self
                .service_errors
                .iter()
                .any(|existing| existing == &reason)
        {
            if self.service_errors.len() >= 16 {
                self.service_errors.pop_front();
            }
            self.service_errors
                .push_back(format!("Terminal error: {reason}"));
        }
        applied
    }

    /// Drains retained async worker and terminal lifecycle errors for display in notices.
    pub(crate) fn take_service_errors(&mut self) -> Vec<String> {
        self.service_errors.drain(..).collect()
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
}
