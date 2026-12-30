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
        self.locate_path(&path)
    }

    /// Expands ancestors and selects one workspace-relative file or folder path in Explorer.
    pub(crate) fn locate_path(&mut self, path: &str) -> Result<(), String> {
        let cleaned = kode_core::format_display_path(std::path::Path::new(path));
        if cleaned.is_empty() || cleaned == "Welcome" {
            return Ok(());
        }
        self.explorer
            .locate(&cleaned)
            .map_err(|error| format!("path could not be located: {error}"))
    }

    /// Polls completed explorer, search, Git status, LSP, and analysis work on the frame boundary.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Retained for synchronous test helpers")
    )]
    pub(crate) fn poll_services(&mut self) -> (usize, usize) {
        let _ = self.lsp.poll_diagnostics();
        let _ = self.git.poll_async_refresh();
        let _ = self.poll_deferred_analysis(std::time::Instant::now());
        (self.poll_explorer(), self.poll_search())
    }

    /// Applies watcher batches forwarded from the native filesystem notification loop.
    pub(crate) fn apply_workspace_changes(
        &mut self,
        events: &[kode_core::workspace::FsChangeEvent],
    ) -> Result<(), String> {
        self.explorer
            .apply_changes(events)
            .map_err(|error| format!("workspace changes could not be applied: {error}"))
    }

    /// Starts the background `WorkspaceWatcher` bound to the active workspace root.
    ///
    /// Uses event-driven Win32 `ReadDirectoryChangesW` (`kpui::platform_windows::DirWatcher`)
    /// on Windows to eliminate 20 Hz polling and 500 ms full-tree scans; non-Windows keeps
    /// `PollingFsWatchBackend`.
    pub(crate) fn start_workspace_watcher(&mut self) {
        self.stop_workspace_watcher();
        let wake = self.wake.clone();
        let on_ready = move || {
            if let Some(handle) = wake.as_ref() {
                handle.notify();
            }
        };
        #[cfg(windows)]
        let spawned = Win32DirWatchBackend::new(&self.root).and_then(|backend| {
            kode_core::workspace::WorkspaceWatcher::spawn(backend, on_ready)
        });
        #[cfg(not(windows))]
        let spawned = kode_core::workspace::WorkspaceWatcher::spawn(
            kode_core::workspace::PollingFsWatchBackend::new(self.root.clone()),
            on_ready,
        );
        match spawned {
            Ok(watcher) => self.workspace_watcher = Some(watcher),
            Err(error) => self.push_service_error(error),
        }
    }

    /// Stops any active background filesystem watcher before switching roots or dropping.
    pub(crate) fn stop_workspace_watcher(&mut self) {
        // A8: cancel every in-flight Git read so finishing workers cannot publish old-project data.
        self.cancel_in_flight_git();
        self.cancel_all_async_opens();
        if let Some(mut watcher) = self.workspace_watcher.take() {
            watcher.stop();
        }
    }

    /// Cancels or fences all in-flight Git status, diff, and log refresh tasks for this project.
    pub(crate) fn cancel_in_flight_git(&mut self) {
        self.git.cancel_in_flight();
        self.git_log.fence_async_git();
    }

    /// Drains ready coalesced filesystem watch batches into the live Explorer tree.
    pub(crate) fn poll_workspace_watcher(&mut self) -> usize {
        let Some(watcher) = self.workspace_watcher.as_ref() else {
            return 0;
        };
        let batches = watcher.drain_all();
        let mut applied = 0_usize;
        for outcome in batches {
            match outcome {
                kode_core::workspace::WatchBatchOutcome::Incremental(events) => {
                    if let Err(error) = self.apply_workspace_changes(&events) {
                        self.push_service_error(error);
                    } else {
                        applied = applied.saturating_add(1);
                    }
                }
                kode_core::workspace::WatchBatchOutcome::OverflowRescan { .. } => {
                    if let Err(error) = self.explorer.refresh_loaded() {
                        self.push_service_error(error.to_string());
                    } else {
                        applied = applied.saturating_add(1);
                    }
                }
                _ => {}
            }
        }
        if applied > 0 && self.poll_all_open_external_reloads() {
            applied = applied.saturating_add(1);
        }
        applied
    }

    /// Appends one background service failure to the bounded UI error queue.
    pub(super) fn push_service_error(&mut self, error: String) {
        if self.service_errors.len() >= 16 {
            self.service_errors.pop_front();
        }
        self.service_errors.push_back(error);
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
            || self.editor.has_pending_analysis()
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
        let extra = if self.multi_root_folders().len() >= 2 {
            self.search_multi_root_sync(&query.pattern, query.case_sensitive, 1)
        } else {
            Vec::new()
        };
        self.sync_dirty_search_overlay();
        self.search
            .update_query(query)
            .map(|_| ())
            .map_err(|error| format!("workspace search could not start: {error}"))?;
        self.search.append_extra_hits(extra);
        Ok(())
    }

    /// Polls only ready search batches and returns the newly accepted result count.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Retained for synchronous test helpers")
    )]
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

#[cfg(windows)]
struct Win32DirWatchBackend {
    watcher: kpui::platform_windows::DirWatcher,
    pending_rename_from: Option<String>,
}

#[cfg(windows)]
impl Win32DirWatchBackend {
    fn new(root: &std::path::Path) -> Result<Self, String> {
        let watcher = kpui::platform_windows::DirWatcher::watch(root, true)
            .map_err(|error| format!("Win32 directory watcher failed: {error}"))?;
        Ok(Self { watcher, pending_rename_from: None })
    }

    fn normalize_and_filter(rel: &std::path::Path) -> Option<String> {
        let norm = rel.to_string_lossy().replace('\\', "/");
        let clean = norm.trim_start_matches("./").trim_start_matches('/');
        if clean.is_empty()
            || clean == ".git/logs"
            || clean.starts_with(".git/logs/")
            || kode_core::workspace::should_ignore_watch_path(clean)
        {
            return None;
        }
        Some(clean.to_owned())
    }
}

#[cfg(windows)]
impl kode_core::workspace::FsWatchBackend for Win32DirWatchBackend {
    fn poll_events(&mut self, timeout: std::time::Duration) -> Result<kode_core::workspace::WatchPoll, String> {
        use kode_core::workspace::{FsChangeEvent, WatchPoll};
        use kpui::platform::WatchEventKind;
        let Some(batch) = self.watcher.recv_timeout(timeout) else {
            return Ok(WatchPoll::Idle);
        };
        if batch.overflow {
            self.pending_rename_from = None;
            return Ok(WatchPoll::Overflow);
        }
        let mut events = Vec::with_capacity(batch.events.len());
        for ev in batch.events {
            let Some(path) = Self::normalize_and_filter(&ev.relative_path) else {
                continue;
            };
            match ev.kind {
                WatchEventKind::Created => events.push(FsChangeEvent::Created(path)),
                WatchEventKind::Modified => events.push(FsChangeEvent::Modified(path)),
                WatchEventKind::Removed => events.push(FsChangeEvent::Removed(path)),
                WatchEventKind::RenamedFrom => {
                    if let Some(old) = self.pending_rename_from.replace(path) {
                        events.push(FsChangeEvent::Removed(old));
                    }
                }
                WatchEventKind::RenamedTo => match self.pending_rename_from.take() {
                    Some(from) => events.push(FsChangeEvent::Renamed { from, to: path }),
                    None => events.push(FsChangeEvent::Created(path)),
                },
                _ => {}
            }
        }
        if let Some(old) = self.pending_rename_from.take() {
            events.push(FsChangeEvent::Removed(old));
        }
        Ok(if events.is_empty() { WatchPoll::Idle } else { WatchPoll::Events(events) })
    }
}

#[cfg(test)]
mod watcher_wire_tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "kode-feat4-wire-{tag}-{}-{nanos}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            let _ = fs::create_dir_all(&dir);
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn live_watcher_detects_external_create_and_updates_explorer_rows() {
        let tmp = Scratch::new("live-fs");
        let _ = fs::write(tmp.0.join("initial.rs"), "fn init() {}\n");
        let mut wb = KodeWorkbench::new(&tmp.0).unwrap_or_else(|e| panic!("{e}"));
        let backend = kode_core::workspace::PollingFsWatchBackend::new(tmp.0.clone())
            .with_poll_interval(Duration::from_millis(30));
        let watcher = kode_core::workspace::WorkspaceWatcher::spawn(backend, || {})
            .unwrap_or_else(|e| panic!("{e}"));
        wb.workspace_watcher = Some(watcher);

        // Allow initial baseline snapshot before creating a new external file.
        std::thread::sleep(Duration::from_millis(90));
        let _ = fs::write(tmp.0.join("external.rs"), "pub fn ext() {}\n");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut found = false;
        while Instant::now() < deadline {
            if wb.poll_workspace_watcher() > 0 {
                let snap = wb.explorer.snapshot();
                if snap.rows.iter().any(|r| r.path == "external.rs") {
                    found = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(found, "external.rs must appear in Explorer rows via live WorkspaceWatcher");
        wb.stop_workspace_watcher();
    }

    #[cfg(windows)]
    #[test]
    fn win32_dir_watcher_detects_create_and_filters_noise() {
        let tmp = Scratch::new("win32-dw");
        let _ = fs::create_dir_all(tmp.0.join(".git/logs"));
        let _ = fs::create_dir_all(tmp.0.join(".git/objects"));
        let _ = fs::create_dir_all(tmp.0.join("target"));
        let _ = fs::create_dir_all(tmp.0.join("node_modules"));
        assert!(Win32DirWatchBackend::normalize_and_filter(std::path::Path::new(".git/logs/HEAD")).is_none());
        assert!(Win32DirWatchBackend::normalize_and_filter(std::path::Path::new(".git/objects/ab/cd")).is_none());
        assert!(Win32DirWatchBackend::normalize_and_filter(std::path::Path::new("target/debug/a.exe")).is_none());
        assert!(Win32DirWatchBackend::normalize_and_filter(std::path::Path::new("node_modules/p/i.js")).is_none());
        assert_eq!(Win32DirWatchBackend::normalize_and_filter(std::path::Path::new("src\\main.rs")).as_deref(), Some("src/main.rs"));

        let mut wb = KodeWorkbench::new(&tmp.0).unwrap_or_else(|e| panic!("{e}"));
        wb.start_workspace_watcher();
        let _ = fs::write(tmp.0.join("live_dw.rs"), "pub fn live() {}\n");
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut seen = false;
        while Instant::now() < deadline {
            if wb.poll_workspace_watcher() > 0
                && wb.explorer.snapshot().rows.iter().any(|r| r.path == "live_dw.rs")
            {
                seen = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(seen, "DirWatcher must deliver live_dw.rs incrementally");
        wb.stop_workspace_watcher();
    }

    #[test]
    fn explorer_drag_drop_moves_entry_and_updates_open_document_paths() {
        let tmp = Scratch::new("drag-wire");
        let _ = fs::create_dir_all(tmp.0.join("src"));
        let _ = fs::create_dir_all(tmp.0.join("dst"));
        let _ = fs::write(tmp.0.join("src/moved.rs"), "pub fn moved() {}\n");
        let mut wb = KodeWorkbench::new(&tmp.0).unwrap_or_else(|e| panic!("{e}"));
        let _ = wb
            .open_file("src/moved.rs")
            .unwrap_or_else(|e| panic!("{e}"));
        let ws_gen = wb.workspace_gen();

        let outcome = {
            let ops = kode_core::workspace::FileOpLifecycle::new(tmp.0.clone());
            wb.explorer_ops_mut()
                .begin_drag(vec!["src/moved.rs".to_owned()], ws_gen)
                .unwrap_or_else(|e| panic!("{e}"));
            wb.explorer_ops_mut()
                .hover_drop_target(Some("dst".to_owned()));
            assert_eq!(wb.explorer_ops().drag_hover_dir(), Some("dst"));
            wb.explorer_ops_mut()
                .commit_drop(&ops, "dst", ws_gen)
                .unwrap_or_else(|e| panic!("{e:?}"))
        };
        assert_eq!(outcome.rewrites.len(), 1);
        assert!(tmp.0.join("dst/moved.rs").exists());
        assert!(!tmp.0.join("src/moved.rs").exists());
        wb.apply_path_rewrites(&outcome.rewrites);
        assert_eq!(
            wb.active_tab().map(|t| t.display_path()),
            Some("dst/moved.rs")
        );
    }
}
