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
        self.lsp_auto.manager.set_wake_handle(wake.clone());
        self.lsp_auto.formatter.set_wake_handle(wake.clone());
        self.terminal.set_wake_handle(wake.clone());
        self.git_log.set_wake_handle(wake.clone());
        self.editor.set_wake_handle(wake.clone());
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
        self.sync_plugins_from_settings(&settings.jsonc_source);
        self.set_terminal_confirm_close(settings.confirm_close);
        self.terminal.apply_env_from_jsonc(&settings.jsonc_source);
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
    pub(crate) const fn git_auto_refresh(&self) -> bool {
        self.git_auto_refresh
    }
    /// Exposes the shared Git service handle to unit tests verifying watcher gating.
    #[cfg(test)]
    pub(crate) fn git_service_for_test(
        &self,
    ) -> Option<std::sync::Arc<kode_git::SharedGitService>> {
        self.git_service.clone()
    }

    /// Returns whether the active workspace belongs to a Git repository.
    pub(crate) const fn is_git_repo(&self) -> bool {
        self.git_service.is_some()
    }

    /// Returns whether a rich preview snapshot is currently mounted in the center card.
    pub(crate) const fn has_preview_snapshot(&self) -> bool {
        self.preview.has_snapshot()
    }

    /// Polls Explorer, Search, Terminal, and LSP diagnostics, returning whether redraw is needed.
    pub(crate) fn poll_async_services(&mut self) -> bool {
        let poll_started = std::time::Instant::now();
        let had_error = self.oldest_service_error().is_some();
        let (queued_ran, queued_res) = self.apply_queued_actions_tracked();
        if let Err(error) = queued_res {
            self.push_service_error(error);
        }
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
        git_watcher_changed |= self.poll_git_multi_repo();
        let async_git = self.git_log.poll_async_git();
        if self.git_log.take_pending_buffer_reload() {
            let _ = self.reload_open_buffers_after_checkout();
        }
        if async_git.refresh_panel {
            self.request_git_async_refresh();
            if self.git_multi.repos.len() > 1 {
                self.spawn_multi_repo_summaries();
            }
        }
        git_watcher_changed |= async_git.changed;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if self.git_log.poll_filter_debounce(now_ms).is_some() {
            git_watcher_changed = true;
        }
        if let Some(svc) = self.git_service.clone() {
            let actions = svc.poll_watcher(now);
            if actions.refresh_status {
                let wake = self.wake.clone();
                let _ = self.git.request_async_refresh(move || {
                    if let Some(handle) = wake.as_ref() {
                        handle.notify();
                    }
                });
                git_watcher_changed = true;
            }
            if actions.reload_log {
                self.git_refresh_dirty = true;
                git_watcher_changed = true;
            }
        }
        let analysis_changed = self.poll_deferred_analysis(now);
        let sparse_index_changed = self.poll_sparse_indexing();
        let auto_saved = self.poll_scheduled_auto_save(now);
        let has_error = self.oldest_service_error().is_some();
        let ipc_changed = self.drain_ipc_requests();
        super::startup::warn_if_slow("poll_async_services", poll_started);
        startup_changed
            || queued_ran
            || lsp_started
            || ipc_changed
            || diagnostics_applied > 0
            || explorer_applied > 0
            || search_changed
            || git_watcher_changed
            || terminal_changed
            || analysis_changed
            || sparse_index_changed
            || auto_saved
            || (!had_error && has_error)
    }

    /// Sets Explorer ignore traversal policy explicitly (used by Settings -> Search).
    pub(crate) fn set_ignored_files_visible(&mut self, show_ignored: bool) -> Result<(), String> {
        self.show_ignored_files = show_ignored;
        let policy = if show_ignored {
            IgnoreTraversal::BrowseIgnored
        } else {
            IgnoreTraversal::RespectRules
        };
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
        allow(
            dead_code,
            reason = "Production drag-drop entry wired by Explorer drop handler"
        )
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

    /// Returns the monotonic diagnostics publication generation for cache invalidation.
    #[must_use]
    pub(crate) const fn diagnostics_gen(&self) -> u64 {
        self.lsp.diagnostics_gen()
    }

    /// Returns a bounded view of freshness-gated diagnostics for current-file or project scope.
    pub(crate) fn problems_projection(
        &self,
        project_scope: bool,
    ) -> Vec<crate::workbench_app::lsp::ProblemItemView> {
        self.lsp.problem_items(project_scope)
    }

    /// Builds the atomic 6-way diagnostics fan-out snapshot for editor squiggles and gutter dots.
    pub(crate) fn diagnostics_fanout(&self) -> crate::workbench_app::lsp::DiagnosticsFanoutSnapshot {
        self.lsp.diagnostics_fanout()
    }

    /// Returns active-document diagnostics with ranges and source/code metadata.
    pub(crate) fn active_doc_diagnostics(
        &self,
    ) -> Vec<crate::workbench_app::lsp::sync::hover_query::DiagnosticHoverInfo> {
        self.lsp.active_doc_diagnostics()
    }

    /// Returns active-document diagnostics covering 1-based `line` and UTF-8 `byte_col`.
    pub(crate) fn diagnostics_at_position(
        &self,
        line_1based: u64,
        byte_col: u64,
    ) -> Vec<crate::workbench_app::lsp::sync::hover_query::DiagnosticHoverInfo> {
        self.lsp.diagnostics_at_position(line_1based, byte_col)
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
#[path = "p1_services_tests.rs"]
mod tests;
