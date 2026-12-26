// @author kongweiguang
#![deny(unsafe_code)]

//! WP-P1 controller methods for LSP lifecycle, previews, ignore rules, and file clipboard.

use kode_core::workspace::IgnoreTraversal;

use super::KodeWorkbench;
use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::clipboard::ClipboardBatchOutcome;
use crate::workbench_app::shell_state::SettingsState;

const MAX_IMAGE_PREVIEW_BYTES: u64 = 16 * 1024 * 1024;

impl KodeWorkbench {
    /// Installs the host coalesced wake handle used by background producers.
    pub(crate) fn set_wake_handle(&mut self, wake: AsyncWakeHandle) {
        self.explorer.set_wake_handle(wake.clone());
        self.search.set_wake_handle(wake.clone());
        self.lsp.set_wake_handle(wake.clone());
        self.terminal.set_wake_handle(wake.clone());
        self.git_log.set_wake_handle(wake.clone());
        let wake_qo = wake.clone();
        self.w8
            .quick_open_index
            .set_wake_callback(std::sync::Arc::new(move || {
                wake_qo.notify();
            }));
        self.wake = Some(wake);
        self.start_workspace_watcher();
        self.request_lsp_auto_start();
    }

    /// Signals the host event loop to wake and poll completed background work.
    pub(crate) fn notify_wake(&self) {
        if let Some(wake) = self.wake.as_ref() {
            wake.notify();
        }
    }

    /// Stages persisted startup settings for one-shot hydration into `ShellState`.
    pub(crate) fn set_startup_settings(&mut self, settings: SettingsState) {
        let _ = self.set_ignored_files_visible(!settings.respect_ignore_rules);
        self.git_auto_refresh = settings.git_auto_refresh;
        self.lsp.set_enabled(settings.lsp_enabled);
        self.configure_lsp_auto_start(settings.lsp_enabled, settings.jsonc_source.clone());
        self.set_terminal_confirm_close(settings.confirm_close);
        self.startup_settings = Some(settings);
    }

    /// Maps the Settings confirm-close choice into the terminal manager policy.
    pub(crate) fn set_terminal_confirm_close(
        &mut self,
        choice: crate::workbench_app::shell_state::ConfirmCloseChoice,
    ) {
        use crate::workbench_app::shell_state::ConfirmCloseChoice;
        let policy = match choice {
            ConfirmCloseChoice::Running => kode_terminal::TerminalConfirmClose::Running,
            ConfirmCloseChoice::Always => kode_terminal::TerminalConfirmClose::Always,
            ConfirmCloseChoice::Never => kode_terminal::TerminalConfirmClose::Never,
        };
        self.terminal.set_confirm_close(policy);
    }

    /// Opens a native terminal session rooted at the active workspace directory.
    pub(crate) fn open_terminal(&mut self, command: impl Into<String>) -> Result<(), String> {
        #[cfg(windows)]
        let transport = kode_terminal::driver::TerminalTransport::ConPty {
            command: command.into(),
        };
        #[cfg(not(windows))]
        let transport = kode_terminal::driver::TerminalTransport::Helper {
            command: command.into(),
        };
        let workspace_gen = self.terminal.workspace_gen();
        self.terminal
            .open_in(transport, Some(&self.root), workspace_gen)
            .map(|_| ())
    }

    /// Provides mutable access to the managed terminal slot for selection, scroll snap, and shortcuts.
    pub(crate) fn terminal_slot_mut(
        &mut self,
    ) -> &mut crate::workbench_app::terminal::TerminalSlot {
        &mut self.terminal
    }

    /// Returns the configured editor visible-line budget for pointer hit resolution.
    pub(crate) const fn visible_lines_count(&self) -> u64 {
        self.visible_lines
    }

    /// Returns the active document line count for keyboard and wheel bounds.
    pub(crate) fn active_line_count(&self) -> u64 {
        self.active_tab()
            .map_or(1, |tab| tab.buffer().line_count().max(1))
    }

    /// Records the exact terminal row budget used by the latest emitted frame.
    pub(crate) fn set_terminal_visible_rows(&mut self, rows: usize) {
        self.last_terminal_rows = rows.max(1);
    }

    /// Returns the exact terminal row budget used by the latest emitted frame.
    pub(crate) const fn terminal_visible_rows(&self) -> usize {
        self.last_terminal_rows
    }

    /// Opens the default native shell session rooted at the active workspace when none are open.
    pub(crate) fn ensure_default_terminal(&mut self, command: &str) -> Result<(), String> {
        let workspace_gen = self.terminal.workspace_gen();
        self.terminal
            .ensure_default_session_in(command, Some(&self.root), workspace_gen)
    }

    /// Switches the active terminal session without tearing down existing PTYs.
    pub(crate) fn switch_terminal_session(&self, id: kode_terminal::TerminalSessionId) -> bool {
        self.terminal.switch_session(id)
    }

    /// Resizes the active terminal session grid non-blockingly.
    pub(crate) fn resize_terminal(&mut self, cols: u16, rows: u16) {
        self.terminal.resize_active(cols, rows);
    }

    /// Scrolls the active terminal session's independent history mirror.
    pub(crate) fn scroll_active_terminal(&mut self, delta: i64, visible: usize) -> bool {
        self.terminal.scroll_active(delta, visible)
    }

    /// Writes raw encoded terminal bytes to the active session.
    pub(crate) fn write_terminal_bytes(&self, bytes: &[u8]) -> Result<(), String> {
        self.terminal.write_active_bytes(bytes)
    }

    /// Sends clipboard text into the active terminal without blocking the UI thread.
    pub(crate) fn paste_terminal_async(&self, text: String) {
        self.terminal.paste_active_async(text);
    }

    /// Consumes staged startup settings on the first reducer pass after runtime creation.
    pub(crate) fn take_startup_settings(&mut self) -> Option<SettingsState> {
        self.startup_settings.take()
    }

    /// Updates whether background Git status refresh is enabled and propagates to the watcher.
    pub(crate) fn set_git_auto_refresh(&mut self, enabled: bool) {
        self.git_auto_refresh = enabled;
        if let Some(svc) = &self.git_service {
            svc.set_auto_refresh(enabled);
        }
        self.notify_wake();
    }

    /// Returns whether background Git status refresh is enabled.
    #[cfg(test)]
    pub(crate) const fn git_auto_refresh(&self) -> bool { self.git_auto_refresh }
    /// Exposes the shared Git service handle to unit tests verifying watcher gating.
    #[cfg(test)]
    pub(crate) fn git_service_for_test(&self) -> Option<std::sync::Arc<kode_git::SharedGitService>> { self.git_service.clone() }

    /// Returns whether the active workspace belongs to a Git repository.
    pub(crate) const fn is_git_repo(&self) -> bool {
        self.git_service.is_some()
    }

    /// Returns whether a rich preview snapshot is currently mounted in the center card.
    pub(crate) fn has_preview_snapshot(&self) -> bool {
        self.preview.snapshot().is_some()
    }

    /// Polls Explorer, Search, Terminal, and LSP diagnostics, returning whether redraw is needed.
    pub(crate) fn poll_async_services(&mut self) -> bool {
        let poll_started = std::time::Instant::now();
        let had_error = self.oldest_service_error().is_some();
        let startup_changed = self.poll_startup_hydration();
        let lsp_started = self.poll_lsp_auto_start();
        self.request_lsp_auto_start();
        let diagnostics_applied = self.lsp.poll_diagnostics();
        let watcher_applied = self.poll_workspace_watcher();
        let explorer_applied = self.poll_explorer().saturating_add(watcher_applied);
        let search_changed = self.poll_search_changed();
        let terminal_changed = self.terminal.poll_deltas();
        let now = std::time::Instant::now();
        let mut git_watcher_changed = self.git.poll_async_refresh();
        let async_git = self.git_log.poll_async_git();
        if async_git.refresh_panel { self.refresh_git_state(); }
        git_watcher_changed |= async_git.changed;
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        if self.git_log.poll_filter_debounce(now_ms).is_some() { git_watcher_changed = true; }
        if let Some(svc) = self.git_service.clone() {
            let actions = svc.poll_watcher(now);
            if actions.refresh_status { let _ = self.git.request_async_refresh(|| {}); git_watcher_changed = true; }
            if actions.reload_log { self.git_refresh_dirty = true; git_watcher_changed = true; }
        }
        let has_error = self.oldest_service_error().is_some();
        let ipc_changed = self.drain_ipc_requests();
        super::startup::warn_if_slow("poll_async_services", poll_started);
        startup_changed || lsp_started || ipc_changed || diagnostics_applied > 0 || explorer_applied > 0 || search_changed || git_watcher_changed || terminal_changed || (!had_error && has_error)
    }

    /// Sets Explorer ignore traversal policy explicitly (used by Settings -> Search).
    pub(crate) fn set_ignored_files_visible(&mut self, show_ignored: bool) -> Result<(), String> {
        self.show_ignored_files = show_ignored;
        let policy = if show_ignored { IgnoreTraversal::BrowseIgnored } else { IgnoreTraversal::RespectRules };
        self.explorer
            .set_ignore_traversal(policy)
            .map_err(|error| format!("explorer ignore policy update failed: {error}"))
    }

    /// Enables or disables external LSP servers cleanly.
    pub(crate) fn set_lsp_enabled(&mut self, enabled: bool) {
        self.lsp.set_enabled(enabled);
        self.set_lsp_auto_enabled(enabled);
        self.request_lsp_auto_start();
        self.notify_wake();
    }

    /// Returns the active lifecycle status for statusbar synchronization.
    pub(crate) fn lsp_server_status(&self) -> crate::workbench_app::lsp::LspServerStatus {
        self.lsp.server_status().clone()
    }

    /// Returns the concise localized LSP status label for Settings.
    pub(crate) fn lsp_status_label(&self) -> String {
        self.lsp.server_status().label()
    }

    /// Launches a validated external LSP server process.
    #[cfg(test)]
    pub(crate) fn start_lsp_server(
        &mut self,
        program: &str,
        args: &[String],
    ) -> Result<(), String> {
        self.lsp
            .start_external_server_in_dir(program, args, Some(&self.root))
    }

    /// Clears the active preview tab and returns control to the source buffer.
    pub(crate) fn clear_preview(&mut self) {
        self.preview.clear();
    }

    /// Opens the active file-backed document as a streaming CSV preview.
    pub(crate) fn preview_active_csv(&mut self) -> Result<(), String> {
        let path = self
            .active_tab()
            .and_then(|tab| {
                tab.buffer()
                    .metadata()
                    .path()
                    .map(std::path::Path::to_path_buf)
            })
            .ok_or_else(|| "CSV preview requires a file-backed tab".to_string())?;
        self.preview.open_csv_file(path)
    }

    /// Opens the active file-backed document as a paged read-only Hex preview.
    pub(crate) fn preview_active_hex(&mut self) -> Result<(), String> {
        let path = self
            .active_tab()
            .and_then(|tab| {
                tab.buffer()
                    .metadata()
                    .path()
                    .map(std::path::Path::to_path_buf)
            })
            .ok_or_else(|| "Hex preview requires a file-backed tab".to_string())?;
        self.preview.open_hex_file(path)
    }

    /// Opens the active file-backed document as a decoded Image preview within byte limits.
    pub(crate) fn preview_active_image(&mut self) -> Result<(), String> {
        let path = self
            .active_tab()
            .and_then(|tab| {
                tab.buffer()
                    .metadata()
                    .path()
                    .map(std::path::Path::to_path_buf)
            })
            .ok_or_else(|| "Image preview requires a file-backed tab".to_string())?;
        let meta = std::fs::metadata(&path)
            .map_err(|error| format!("image metadata read failed: {error}"))?;
        if meta.len() > MAX_IMAGE_PREVIEW_BYTES {
            return Err("image preview exceeds 16 MiB safety limit".to_string());
        }
        let bytes =
            std::fs::read(&path).map_err(|error| format!("image preview read failed: {error}"))?;
        self.preview.open_image(&bytes)
    }

    /// Copies the currently selected Explorer entry into the workspace file clipboard.
    pub(crate) fn clipboard_copy_selected(&mut self) {
        if let Some(selected) = self.explorer.selected_path().map(str::to_string) {
            self.clipboard.copy(vec![selected]);
        }
    }

    /// Cuts the currently selected Explorer entry into the workspace file clipboard.
    pub(crate) fn clipboard_cut_selected(&mut self) {
        if let Some(selected) = self.explorer.selected_path().map(str::to_string) {
            self.clipboard.cut(vec![selected]);
        }
    }

    /// Pastes staged clipboard entries into the active Explorer directory and refreshes tree.
    pub(crate) fn clipboard_paste_active(&mut self) -> Result<ClipboardBatchOutcome, String> {
        let dest_dir = self.active_entry_base_dir();
        let outcome = self.clipboard.paste_into(&self.file_ops, &dest_dir)?;
        if !outcome.applied.is_empty() {
            self.refresh_workspace()?;
        }
        Ok(outcome)
    }

    /// Handles drag-and-drop move via `FileOpLifecycle` conflict and recursion checks.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Production drag-drop entry wired by Explorer drop handler")
    )]
    pub(crate) fn drop_move_entry(
        &mut self,
        source: &str,
        dest_dir: &str,
    ) -> Result<ClipboardBatchOutcome, String> {
        let outcome = crate::workbench_app::clipboard::FileClipboard::drop_move(
            &self.file_ops,
            source,
            dest_dir,
        )?;
        if !outcome.applied.is_empty() {
            self.refresh_workspace()?;
        }
        Ok(outcome)
    }

    /// Returns a bounded view of freshness-gated diagnostics for current-file or project scope.
    pub(super) fn problems_projection(
        &self,
        project_scope: bool,
    ) -> Vec<crate::workbench_app::lsp::ProblemItemView> {
        self.lsp.problem_items(project_scope)
    }

    /// Returns the live preview snapshot if any preview tab is active.
    pub(super) fn preview_snapshot(
        &self,
    ) -> Option<crate::workbench_app::preview::PreviewSnapshot> {
        self.preview.snapshot()
    }

    /// Publishes one freshness-gated diagnostics notification in unit tests.
    #[cfg(test)]
    pub(crate) fn inject_diagnostics_for_test(
        &mut self,
        notification: &kode_lsp::StampedDiagnostics,
        uri: &str,
        version: u64,
        source: &str,
    ) -> Result<bool, String> {
        self.lsp
            .publish_diagnostics_checked(notification, uri, version, source)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use kode_core::WorkbenchSettings;
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    use crate::fixture::create_workbench_runtime_with_settings;
    use crate::search_panel::SearchPanelState;
    use crate::workbench_app::shell_state::SettingsState;

    static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn poll_async_services_requests_redraw_on_zero_hit_search_completion() {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kode-zero-hit-search-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));

        let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
        let session = create_workbench_runtime_with_settings(
            &WorkbenchSettings::new(),
            SettingsState::default(),
            host,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));

        // Drain initial startup Explorer work so only our search completion triggers redraw.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let mut controller = session.controller.borrow_mut();
            if !controller.poll_async_services() && !controller.has_pending_async_work() {
                break;
            }
            std::thread::yield_now();
        }

        session
            .controller
            .borrow_mut()
            .search("zzzz-definitely-zero-hits-pattern")
            .unwrap_or_else(|e| panic!("search start failed: {e}"));

        let search_deadline = Instant::now() + Duration::from_secs(2);
        let mut requested_redraw = false;
        while Instant::now() < search_deadline {
            let mut controller = session.controller.borrow_mut();
            if controller.poll_async_services() {
                requested_redraw = true;
            }
            if controller.search_state() == SearchPanelState::Complete {
                break;
            }
            std::thread::yield_now();
        }
        assert_eq!(
            session.controller.borrow().search_state(),
            SearchPanelState::Complete
        );
        assert!(
            requested_redraw,
            "zero-hit search completion must trigger poll_async_services() -> true"
        );
        assert!(!session.controller.borrow_mut().poll_async_services());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn single_repo_instance_and_shared_console() {
        let dir = std::env::temp_dir().join(format!("kode-wpe1-single-repo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let init = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["init", "-b", "main"])
            .output()
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(init.status.success());

        let mut wb = super::KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let panel_svc = wb
            .git
            .service()
            .cloned()
            .unwrap_or_else(|| panic!("missing panel svc"));
        let log_svc = wb
            .git_log
            .service()
            .cloned()
            .unwrap_or_else(|| panic!("missing log svc"));
        assert!(std::sync::Arc::ptr_eq(&panel_svc, &log_svc));
        assert_eq!(panel_svc.repo_id(), kode_git::RepoId::new(1));

        // Both GitPanel (status) and GitLogController (log refresh) write into the single 2,000-entry ring buffer.
        let snap = panel_svc.console_snapshot();
        assert_eq!(wb.git_log.console_count(), snap.len());
        assert!(snap.len() >= 2);
        assert!(
            snap.entries()
                .iter()
                .any(|e| e.command_label.contains("porcelain=v2 -z -b"))
        );
        let initial_console = wb.git_log.console_count();

        // Single refresh_git_state pass records exactly 1 status subprocess (no double/branch spawn).
        wb.refresh_git_state();
        assert_eq!(wb.git_log.console_count(), initial_console + 1);

        // Disabling git_auto_refresh genuinely gates the watcher coalescer.
        wb.set_git_auto_refresh(false);
        assert!(!panel_svc.is_auto_refresh_enabled());
        wb.set_git_auto_refresh(true);
        assert!(panel_svc.is_auto_refresh_enabled());

        let _ = fs::remove_dir_all(&dir);
    }
}
