// @author kongweiguang

//! Persistence service wrapping `kode_core::RecentWorkspaces` for the topbar Project Switcher.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kode_core::{RecentWorkspaceEntry, RecentWorkspaces, RecentWorkspacesError};

/// Manages loading, recording, pruning, and atomically saving recently opened workspaces.
#[derive(Clone, Debug)]
pub(crate) struct RecentProjectsService {
    store_path: Option<PathBuf>,
    history: RecentWorkspaces,
    entries_arc: Arc<[RecentWorkspaceEntry]>,
    recent_gen: u64,
}

impl RecentProjectsService {
    fn from_parts(store_path: Option<PathBuf>, history: RecentWorkspaces) -> Self {
        let entries_arc = Arc::from(history.entries().to_vec());
        Self {
            store_path,
            history,
            entries_arc,
            recent_gen: 1,
        }
    }

    fn refresh_arc(&mut self) {
        self.entries_arc = Arc::from(self.history.entries().to_vec());
        self.recent_gen = self.recent_gen.saturating_add(1);
    }

    /// Creates an in-memory service without disk persistence.
    #[must_use]
    pub(crate) fn in_memory() -> Self {
        Self::from_parts(None, RecentWorkspaces::new())
    }

    /// Creates a service bound to `store_path` starting from an empty history.
    #[must_use]
    pub(crate) fn with_store_path(store_path: PathBuf) -> Self {
        Self::from_parts(Some(store_path), RecentWorkspaces::new())
    }

    /// Loads history from `store_path`, returning an empty list only when the file does not exist.
    pub(crate) fn load_checked(store_path: PathBuf) -> Result<Self, RecentWorkspacesError> {
        match RecentWorkspaces::load_from_path(&store_path) {
            Ok(history) => Ok(Self::from_parts(Some(store_path), history)),
            Err(RecentWorkspacesError::Io(err)) if err.kind() == io::ErrorKind::NotFound => {
                Ok(Self::from_parts(Some(store_path), RecentWorkspaces::new()))
            }
            Err(error) => Err(error),
        }
    }

    /// Loads history from `store_path`, falling back to empty state on missing or corrupt files.
    #[must_use]
    pub(crate) fn load_or_default(store_path: PathBuf) -> Self {
        Self::load_checked(store_path.clone()).unwrap_or_else(|_| Self::with_store_path(store_path))
    }

    /// Returns stored entries ordered from most recently opened to oldest.
    #[must_use]
    pub(crate) fn entries(&self) -> &[RecentWorkspaceEntry] {
        &self.entries_arc
    }

    /// Returns an O(1) shared slice handle for zero-clone regional projection.
    #[must_use]
    pub(crate) fn entries_arc(&self) -> Arc<[RecentWorkspaceEntry]> {
        Arc::clone(&self.entries_arc)
    }

    /// Returns the monotonic generation bumped whenever recent entries change.
    #[must_use]
    pub(crate) const fn recent_gen(&self) -> u64 {
        self.recent_gen
    }

    /// Records `path` in MRU order (capped at 12) and saves atomically when bound to a file.
    pub(crate) fn record_open(
        &mut self,
        path: impl Into<String>,
        now_secs: u64,
    ) -> Result<(), RecentWorkspacesError> {
        self.history.record_open(path, now_secs);
        self.refresh_arc();
        self.save()
    }

    /// Removes `path` canonically and persists the updated history when a change occurred.
    pub(crate) fn remove(&mut self, path: &str) -> Result<bool, RecentWorkspacesError> {
        let removed = self.history.remove(path);
        if removed {
            self.refresh_arc();
            self.save()?;
        }
        Ok(removed)
    }

    /// Toggles pinned status for `path`, keeps pinned items on top, and saves atomically.
    pub(crate) fn toggle_pin(&mut self, path: &str) -> Result<bool, RecentWorkspacesError> {
        let pinned = self.history.toggle_pin(path);
        self.refresh_arc();
        self.save()?;
        Ok(pinned)
    }

    /// Prunes entries whose directories no longer exist on disk and saves when modified.
    pub(crate) fn prune_missing(&mut self) -> Result<Vec<String>, RecentWorkspacesError> {
        let removed = self.history.prune_missing();
        if !removed.is_empty() {
            self.refresh_arc();
            self.save()?;
        }
        Ok(removed)
    }

    /// Returns the configured persistence file path, if any.
    #[must_use]
    pub(crate) fn store_path(&self) -> Option<&Path> {
        self.store_path.as_deref()
    }

    /// Persists the current history atomically if a store path is configured.
    pub(crate) fn save(&self) -> Result<(), RecentWorkspacesError> {
        let Some(path) = &self.store_path else {
            return Ok(());
        };
        self.history.save_to_path(path)
    }
}

/// Formats a filesystem path into a compact dimmed label safe for Unicode boundaries.
#[must_use]
pub(crate) fn format_dimmed_path(path: &str, max_chars: usize) -> String {
    let normalized = path.replace('\\', "/");
    let count = normalized.chars().count();
    if count <= max_chars || max_chars < 4 {
        return normalized;
    }
    let tail_len = max_chars - 1;
    let tail: String = normalized.chars().skip(count - tail_len).collect();
    format!("…{tail}")
}

/// Returns whether `entry_path` refers to the same workspace root as `active_root`.
#[must_use]
pub(crate) fn is_active_workspace(entry_path: &str, active_root: &str) -> bool {
    let left = entry_path
        .trim()
        .trim_end_matches(['/', '\\'])
        .replace('\\', "/");
    let right = active_root
        .trim()
        .trim_end_matches(['/', '\\'])
        .replace('\\', "/");
    if left.is_empty() || right.is_empty() {
        return false;
    }
    #[cfg(windows)]
    {
        left.eq_ignore_ascii_case(&right)
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::MAX_RECENT_WORKSPACES;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(1);

    struct ScratchDir(PathBuf);

    impl ScratchDir {
        fn new(label: &str) -> Self {
            let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("kode-recent-{label}-{}-{id}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
            Self(dir)
        }
    }

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn recent_projects_orders_mru_deduplicates_caps_at_12_and_persists_atomically() {
        let scratch = ScratchDir::new("cap12");
        let store = scratch.0.join("recent.json");

        let mut service = RecentProjectsService::load_checked(store.clone())
            .unwrap_or_else(|e| panic!("load failed: {e}"));
        assert!(service.entries().is_empty());

        for idx in 1..=15_u64 {
            let path = format!("/repos/project-{idx}");
            service
                .record_open(path, idx)
                .unwrap_or_else(|e| panic!("record failed: {e}"));
        }
        assert_eq!(MAX_RECENT_WORKSPACES, 12);
        assert_eq!(service.entries().len(), 12);
        assert_eq!(service.entries()[0].path, "/repos/project-15");
        assert_eq!(service.entries()[0].display_name, "project-15");
        assert_eq!(service.entries()[11].path, "/repos/project-4");

        // Re-opening an older entry promotes it to the top without duplicating it.
        service
            .record_open("/repos/project-6", 100)
            .unwrap_or_else(|e| panic!("promote failed: {e}"));
        assert_eq!(service.entries().len(), 12);
        assert_eq!(service.entries()[0].path, "/repos/project-6");
        assert_eq!(service.entries()[0].last_opened_epoch_secs, 100);

        // Reload from disk confirms atomic persistence.
        let reloaded = RecentProjectsService::load_checked(store)
            .unwrap_or_else(|e| panic!("reload failed: {e}"));
        assert_eq!(reloaded.entries(), service.entries());
    }

    #[test]
    fn format_dimmed_path_truncates_from_left_on_unicode_boundaries() {
        assert_eq!(format_dimmed_path("C:\\a\\b", 12), "C:/a/b");
        let long = "C:/Users/demo/工作区/awesome-kode-project";
        let formatted = format_dimmed_path(long, 18);
        assert!(formatted.starts_with('…'));
        assert_eq!(formatted.chars().count(), 18);
    }

    #[test]
    fn load_or_default_recovers_from_corrupt_json_and_remove_persists() {
        let scratch = ScratchDir::new("corrupt");
        let store = scratch.0.join("recent.json");
        fs::write(&store, "{not json").unwrap_or_else(|e| panic!("write failed: {e}"));
        assert!(RecentProjectsService::load_checked(store.clone()).is_err());

        let mut service = RecentProjectsService::load_or_default(store.clone());
        assert!(service.entries().is_empty());
        service
            .record_open("/repos/alpha", 1)
            .unwrap_or_else(|e| panic!("record failed: {e}"));
        assert!(
            service
                .remove("/repos/alpha")
                .unwrap_or_else(|e| panic!("remove failed: {e}"))
        );
        let reloaded = RecentProjectsService::load_checked(store)
            .unwrap_or_else(|e| panic!("reload failed: {e}"));
        assert!(reloaded.entries().is_empty());
    }

    #[test]
    fn active_workspace_comparison_normalizes_separators() {
        assert!(is_active_workspace("C:\\work\\kode\\", "C:/work/kode"));
        assert!(!is_active_workspace("/work/a", "/work/b"));
        assert!(!is_active_workspace("", "/work/b"));
    }
}
