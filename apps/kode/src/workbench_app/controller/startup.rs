// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking startup hydration keeping frame 0 pure in-memory and well under 300ms.
//!
//! `KodeWorkbench::new_skeleton(root)` mounts only empty in-memory controllers so the native
//! host window can appear and answer UIA immediately. After frame 0 is planned,
//! `start_background_hydration` runs Git discovery, entry-file probing, and Explorer root
//! expansion off the UI thread and wakes the event loop through `AsyncWakeHandle`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use kode_git::{
    DEFAULT_REPO_SCAN_DEPTH, DiscoveredRepo, GitCliRepo, RepoId, SharedGitService,
    discover_workspace_repos, repo_owning_path, resolve_git_dirs_in_ancestors,
};

use super::KodeWorkbench;

/// Single-frame or init-step blocking threshold above which a diagnostic warning is emitted.
pub(crate) const SLOW_UI_THRESHOLD_MS: u128 = 16;

/// Emits a concise diagnostic warning on stderr when a UI-thread step exceeds `SLOW_UI_THRESHOLD_MS`.
#[allow(
    clippy::print_stderr,
    reason = "Explicit UI-thread stall diagnostic warning emitted only when frame work exceeds 16ms"
)]
pub(crate) fn warn_if_slow(stage: &str, started: Instant) {
    let elapsed = started.elapsed();
    if elapsed.as_millis() > SLOW_UI_THRESHOLD_MS {
        eprintln!(
            "[kode-perf] UI-thread block: {stage} took {:.2}ms (budget {SLOW_UI_THRESHOLD_MS}ms)",
            elapsed.as_secs_f64() * 1000.0
        );
    }
}

/// Resolves the absolute path of a discovered startup entry file for repo matching.
fn entry_path_for_match(root: &std::path::Path, entry: &Option<String>) -> Option<PathBuf> {
    entry.as_deref().map(|rel| root.join(rel))
}

/// Completed background startup probes delivered non-blockingly to the UI thread.
pub(super) enum StartupHydrationEvent {
    EntryFile(Option<String>),
    GitReposReady {
        repos: Vec<DiscoveredRepo>,
        active_index: Option<usize>,
        repo: Option<GitCliRepo>,
        service: Option<Arc<SharedGitService>>,
    },
    Done,
}

/// Tracks asynchronous startup hydration across frame boundaries.
#[derive(Debug, Default)]
pub(super) struct StartupHydrationState {
    rx: Option<Receiver<StartupHydrationEvent>>,
    in_flight: bool,
    root_dir_expanded: bool,
    entry_file_opened: bool,
}

impl StartupHydrationState {
    /// Returns a clean idle hydration state for synchronous test construction.
    pub(super) const fn idle() -> Self {
        Self {
            rx: None,
            in_flight: false,
            root_dir_expanded: true,
            entry_file_opened: true,
        }
    }

    /// Returns a pending hydration state awaiting `start_background_hydration`.
    pub(super) const fn pending() -> Self {
        Self {
            rx: None,
            in_flight: true,
            root_dir_expanded: false,
            entry_file_opened: false,
        }
    }
}

impl KodeWorkbench {
    /// Returns whether initial background workspace hydration is still in flight.
    #[cfg(test)]
    pub(crate) const fn is_startup_hydrating(&self) -> bool {
        self.startup.in_flight
    }

    /// Dispatches workspace scanning, entry-file probing, and Git discovery off the UI thread.
    pub(crate) fn start_background_hydration(&mut self) {
        if self.startup.rx.is_some() {
            return;
        }
        self.startup.in_flight = true;
        self.record_current_workspace_recent();
        let root = self.root.clone();
        self.w8.quick_open_index.start_scan(root.clone(), 1);
        let _ = self.expand_directory("");
        let (tx, rx) = mpsc::channel();
        self.startup.rx = Some(rx);
        let wake = self.wake.clone();
        let spawn = std::thread::Builder::new()
            .name("kode-startup-hydration".to_owned())
            .spawn(move || {
                let entry = super::super::util::startup_entry_file(&root).map(str::to_owned);
                let entry_for_git = entry.clone();
                let _ = tx.send(StartupHydrationEvent::EntryFile(entry));
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }

                // Bounded recursive discovery resolves enclosing repos (subdirectory opens) AND
                // nested multi-repo layouts (such as `kpui/code/{kpui,kode,kpui-docs}`) without
                // spawning Git subprocesses or walking `target/`, `node_modules/`, `ref/`, `.wt-*`.
                let repos = discover_workspace_repos(&root, DEFAULT_REPO_SCAN_DEPTH);
                let active_index = if repos.is_empty() {
                    None
                } else {
                    let entry_abs = entry_path_for_match(&root, &entry_for_git);
                    entry_abs
                        .as_deref()
                        .and_then(|path| {
                            repo_owning_path(&repos, path).and_then(|owner| {
                                repos
                                    .iter()
                                    .position(|r| r.dirs.worktree_root == owner.dirs.worktree_root)
                            })
                        })
                        .or(Some(0))
                };
                let (repo, service) = match active_index.and_then(|i| repos.get(i)) {
                    Some(active) => {
                        let svc = Arc::new(SharedGitService::new(
                            RepoId::new((active_index.unwrap_or(0) as u64).saturating_add(1)),
                            active.dirs.clone(),
                        ));
                        let opened = GitCliRepo::open(&svc.dirs().worktree_root).ok();
                        (opened, Some(svc))
                    }
                    None => (None, None),
                };
                let _ = tx.send(StartupHydrationEvent::GitReposReady {
                    repos,
                    active_index,
                    repo,
                    service,
                });
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }

                let _ = tx.send(StartupHydrationEvent::Done);
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
            });
        if spawn.is_err() {
            self.startup.rx = None;
            self.startup.in_flight = false;
        }
    }

    /// Non-blockingly drains completed startup hydration events and applies incremental state.
    pub(super) fn poll_startup_hydration(&mut self) -> bool {
        let mut changed = false;
        let mut finished = false;
        let mut pending = Vec::new();
        if let Some(rx) = self.startup.rx.as_ref() {
            while let Ok(event) = rx.try_recv() {
                pending.push(event);
            }
        }
        for event in pending {
            match event {
                StartupHydrationEvent::EntryFile(path) => {
                    if !self.startup.entry_file_opened {
                        self.startup.entry_file_opened = true;
                        if let Some(rel) = path {
                            let _ = self.open_file_deferred_git(&rel);
                            changed = true;
                        }
                    }
                }
                StartupHydrationEvent::GitReposReady {
                    repos,
                    active_index,
                    repo,
                    service,
                } => {
                    self.apply_discovered_repos(repos, active_index, repo, service);
                    changed = true;
                }
                StartupHydrationEvent::Done => {
                    finished = true;
                    changed = true;
                }
            }
        }
        if finished {
            self.startup.rx = None;
            self.startup.in_flight = false;
        }
        if !self.startup.root_dir_expanded
            && let Some(first_dir) = super::first_expandable_directory(&self.explorer)
        {
            self.startup.root_dir_expanded = true;
            let _ = self.expand_directory_chain(&first_dir);
            changed = true;
        }
        let opens_changed = self.poll_async_opens();
        changed || opens_changed
    }

    /// Prevents background startup hydration from overwriting a restored session tab.
    pub(crate) fn mark_entry_file_opened(&mut self) {
        self.startup.entry_file_opened = true;
    }

    /// Triggers lazy Git Log hydration when the user opens the Git Log panel.
    pub(crate) fn ensure_git_log_loaded(&mut self) {
        self.git_log.ensure_loaded();
    }

    /// E0-014: auto-load Git Log history when a restored session reopens the Git Log tab.
    /// Without this a restart shows the false "Open a Git repository to view commit history"
    /// empty state until the user manually refreshes.
    pub(crate) fn auto_load_restored_git_log(&mut self, bottom_active_is_git: bool) {
        if bottom_active_is_git {
            self.ensure_git_log_loaded();
        }
    }

    /// Triggers lazy Commit panel metadata capture when the user opens Commit.
    pub(crate) fn ensure_commit_metadata_loaded(&mut self) {
        self.git.ensure_commit_metadata_loaded();
    }

    /// Resolves a canonical root path for workspace initialization.
    pub(super) fn canonical_root(root: &std::path::Path) -> Result<PathBuf, String> {
        std::fs::canonicalize(root)
            .map_err(|error| format!("workspace root could not be opened: {error}"))
    }

    /// Builds `GitPanel`, `GitLogController`, Wave 8 state, and hydration flags for a boot mode.
    pub(super) fn build_startup_parts(
        root: &std::path::Path,
        eager_sync: bool,
    ) -> (
        Option<Arc<SharedGitService>>,
        crate::workbench_app::git::GitPanel,
        super::GitLogController,
        super::workspace_dialog_state::Wave8ControllerState,
        StartupHydrationState,
    ) {
        let recent = super::workspace_dialog_state::Wave8ControllerState::recent_store_path();
        if eager_sync {
            let service = resolve_git_dirs_in_ancestors(root)
                .ok()
                .map(|dirs| Arc::new(SharedGitService::new(RepoId::new(1), dirs)));
            let git = crate::workbench_app::git::GitPanel::new_with_service(
                root.to_path_buf(),
                service.clone(),
            );
            let git_log =
                super::GitLogController::new_with_service(root.to_path_buf(), service.clone());
            let w8 = super::workspace_dialog_state::Wave8ControllerState::new(
                root.to_path_buf(),
                recent,
            );
            (service, git, git_log, w8, StartupHydrationState::idle())
        } else {
            let git = crate::workbench_app::git::GitPanel::new_lazy(root.to_path_buf(), None);
            let git_log = super::GitLogController::new_lazy(root.to_path_buf(), None);
            let w8 = super::workspace_dialog_state::Wave8ControllerState::new_lazy(
                root.to_path_buf(),
                recent,
            );
            (None, git, git_log, w8, StartupHydrationState::pending())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-coldstart-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("{e}"));
        dir
    }

    #[test]
    fn skeleton_init_is_instant_and_hydrates_async() {
        let dir = temp_dir("skeleton");
        let started = Instant::now();
        let mut wb = KodeWorkbench::new_skeleton(&dir).unwrap_or_else(|e| panic!("{e}"));
        let skeleton_ms = started.elapsed().as_millis();
        assert!(
            skeleton_ms < 100,
            "expected pure in-memory skeleton < 100ms, got {skeleton_ms}ms"
        );
        assert!(wb.is_startup_hydrating());
        assert!(
            wb.active_tab()
                .is_some_and(|t| t.display_path() == "Welcome")
        );

        wb.start_background_hydration();
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while Instant::now() < deadline {
            let _ = wb.poll_async_services();
            if !wb.is_startup_hydrating()
                && wb
                    .active_tab()
                    .is_some_and(|t| t.display_path() == "src/main.rs")
                && !wb.explorer.snapshot().rows.is_empty()
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!wb.is_startup_hydrating());
        assert!(
            wb.active_tab()
                .is_some_and(|t| t.display_path() == "src/main.rs"),
            "background hydration must open startup entry file"
        );
        assert!(
            !wb.explorer.snapshot().rows.is_empty(),
            "background hydration must populate Explorer root rows"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn early_commit_metadata_replays_and_subdir_resolves_parent_git_repo() {
        let root = temp_dir("parent_repo");
        let subdir = root.join("nested/pkg");
        std::fs::create_dir_all(&subdir).unwrap_or_else(|e| panic!("{e}"));
        let status = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(status.success());

        let mut wb = KodeWorkbench::new_skeleton(&subdir).unwrap_or_else(|e| panic!("{e}"));
        assert!(!wb.git.has_repo());
        // Click Commit panel before background `.git` discovery returns.
        wb.ensure_commit_metadata_loaded();
        wb.start_background_hydration();
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while Instant::now() < deadline {
            let _ = wb.poll_async_services();
            if !wb.is_startup_hydrating() && wb.git.has_repo() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            wb.git.has_repo(),
            "subdirectory launch must bind enclosing repo"
        );
        assert!(wb.git_service.is_some());
        let expected = std::fs::canonicalize(&root).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            wb.git_service
                .as_ref()
                .map(|s| s.dirs().worktree_root.clone()),
            Some(expected)
        );
        assert!(
            !wb.git.deferred_commit_metadata_for_test(),
            "deferred commit metadata must replay"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
