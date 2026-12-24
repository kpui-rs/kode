// @author kongweiguang
#![deny(unsafe_code)]

//! Workspace explorer and global search polling entry points.

use kode_core::search::SearchQuery;

use super::KodeWorkbench;

impl KodeWorkbench {
    /// Queues an asynchronous folder expansion for the next workbench frame.
    pub(crate) fn expand_directory(&mut self, relative_directory: &str) -> Result<(), String> {
        self.explorer
            .request_expand(relative_directory.to_owned())
            .map_err(|error| format!("explorer expansion could not start: {error}"))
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

    /// Applies completed explorer work without joining any still-running directory worker.
    pub(crate) fn poll_explorer(&mut self) -> usize {
        self.explorer
            .poll_updates()
            .into_iter()
            .filter(Result::is_ok)
            .count()
    }

    /// Starts a generation-aware global search over the workspace source.
    pub(crate) fn search(&mut self, query: impl Into<String>) -> Result<(), String> {
        self.search
            .update_query(SearchQuery::new(query))
            .map(|_| ())
            .map_err(|error| format!("workspace search could not start: {error}"))
    }

    /// Polls only ready search batches and returns the newly accepted result count.
    pub(crate) fn poll_search(&mut self) -> usize {
        self.search.poll_updates()
    }
}
