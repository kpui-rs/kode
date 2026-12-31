// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated Wave 8 controller state keeping `controller.rs` well under 500 lines.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kode_buffer::save_reload::{DiskStamp, EncodingSpec};
use kode_core::services::DocumentId;

use super::KodeWorkbench;
use super::explorer_ops::ExplorerOpsController;
use super::split_groups::{CloseViewDisposition, EditorGroupId, SplitLayoutState};
use crate::workbench_app::quick_open::FileIndexCoordinator;

/// Captured external-modification conflict for one file-backed document (E0-003).
#[allow(
    dead_code,
    reason = "Captured conflict payload is consumed by resolution entry points and tests."
)]
#[derive(Clone, Debug)]
pub(crate) struct ExternalConflictSnapshot {
    pub(crate) path: PathBuf,
    pub(crate) disk_text: String,
    pub(crate) spec: EncodingSpec,
    pub(crate) disk_stamp: DiskStamp,
}

/// One view kept open while its backing file is read off the UI thread (async open).
#[allow(
    dead_code,
    reason = "display/token identify the loading placeholder for projection and tests."
)]
#[derive(Debug)]
pub(crate) struct LoadingOpen {
    pub(crate) relative_path: String,
    pub(crate) display_name: String,
    pub(crate) token: u64,
    pub(crate) rx: std::sync::mpsc::Receiver<(u64, Result<(), String>)>,
}

/// Bundles Wave 8 Explorer ops, real 2-pane split groups, workspace generation, and file index.
#[derive(Debug)]
pub(crate) struct Wave8ControllerState {
    pub(crate) workspace_gen: u64,
    pub(crate) explorer_ops: ExplorerOpsController,
    pub(crate) workspaces: kode_core::session::MultiWorkspaceRegistry,
    pub(crate) split: SplitLayoutState,
    pub(crate) quick_open_index: FileIndexCoordinator,
    pub(crate) disk_stamps: BTreeMap<DocumentId, DiskStamp>,
    pub(crate) ipc_server: Option<std::sync::Arc<crate::cli::SingleInstanceServer>>,
    pub(crate) ipc_wait_channels: Vec<std::net::TcpStream>,
    pub(crate) multi_root: Option<kode_core::workspace::MultiRootWorkspace>,
    /// Single dirty tab awaiting an explicit save/discard decision (E0-002).
    pub(crate) pending_close_tab: Option<kode_core::services::ViewId>,
    /// Documents whose unsaved edits were explicitly discarded, so drafts are never resurrected.
    pub(crate) discarded_recovery: std::collections::BTreeSet<DocumentId>,
    /// External disk conflicts awaiting an explicit Compare / Keep Mine / Reload / Save As choice.
    pub(crate) external_conflicts: BTreeMap<DocumentId, ExternalConflictSnapshot>,
    /// File-backed documents currently deleted or moved on disk (in-memory buffer stays intact).
    pub(crate) missing_on_disk: std::collections::BTreeSet<DocumentId>,
    /// Tabs whose backing file is still being read off the UI thread, keyed by placeholder view.
    pub(crate) loading_opens: BTreeMap<kode_core::services::ViewId, LoadingOpen>,
    /// Zero-idle debounce scheduler for `files.autoSave = afterDelay`.
    pub(crate) auto_save_scheduler: super::editor_ops::AutoSaveScheduler,
    /// Save-time normalization policy (`trimTrailingWhitespaceOnSave` / `insertFinalNewline`).
    pub(crate) save_actions: super::editor_ops::SaveActionsPolicy,
    /// Deduplicated background sparse-index workers for large (`>= 32 MiB`) files.
    pub(crate) sparse_indexer: super::documents::SparseIndexCoordinator,
}

impl Wave8ControllerState {
    /// Initializes Wave 8 state for a freshly opened workspace root.
    pub(crate) fn new(root: PathBuf, recent_store: Option<PathBuf>) -> Self {
        let mut state = Self::new_lazy(root.clone(), recent_store);
        state.quick_open_index.start_scan(root, 1);
        state
    }

    /// Initializes Wave 8 state without launching background file scanning before frame 0.
    pub(crate) fn new_lazy(root: PathBuf, recent_store: Option<PathBuf>) -> Self {
        let mut workspaces = kode_core::session::MultiWorkspaceRegistry::new();
        let _ = workspaces.open_workspace(root.to_string_lossy().as_ref());
        let explorer_ops = match recent_store {
            Some(path) => ExplorerOpsController::with_recent_store(root, 1, path),
            None => ExplorerOpsController::new(root, 1),
        };
        Self {
            workspace_gen: 1,
            explorer_ops,
            workspaces,
            split: SplitLayoutState::new(),
            quick_open_index: FileIndexCoordinator::new(),
            disk_stamps: BTreeMap::new(),
            ipc_server: None,
            ipc_wait_channels: Vec::new(),
            multi_root: None,
            pending_close_tab: None,
            discarded_recovery: std::collections::BTreeSet::new(),
            external_conflicts: BTreeMap::new(),
            missing_on_disk: std::collections::BTreeSet::new(),
            loading_opens: BTreeMap::new(),
            auto_save_scheduler: super::editor_ops::AutoSaveScheduler::default(),
            save_actions: super::editor_ops::SaveActionsPolicy::default(),
            sparse_indexer: super::documents::SparseIndexCoordinator::default(),
        }
    }

    /// Returns a cloned path to the persistent recent-workspaces JSON store if configured.
    ///
    /// Disabled under `#[cfg(test)]` so unit tests never pollute the user's real MRU history.
    pub(crate) fn recent_store_path() -> Option<PathBuf> {
        if cfg!(test) {
            return None;
        }
        kode_core::workbench::resolve_user_data_dir().map(|dir| dir.join("recent-workspaces.json"))
    }
}

impl KodeWorkbench {
    /// Completes startup directory expansion, recent recording, and entry file open.
    pub(super) fn finish_init(
        workbench: &mut Self,
        initial_directory: Option<String>,
    ) -> Result<(), String> {
        workbench.record_current_workspace_recent();
        if let Some(directory) = initial_directory {
            workbench.expand_directory_chain(&directory)?;
        }
        workbench
            .terminal
            .set_workspace_root(Some(workbench.root.clone()), 1);
        if let Some(path) = super::super::util::startup_entry_file(&workbench.root) {
            workbench.open_file(path)?;
        }
        Ok(())
    }

    /// Returns the active canonical workspace root path as UTF-8 text.
    pub(crate) fn workspace_root_str(&self) -> String {
        self.root.to_string_lossy().into_owned()
    }

    /// Returns the current workspace generation counter fencing async Wave 8 operations.
    pub(crate) const fn workspace_gen(&self) -> u64 {
        self.w8.workspace_gen
    }

    /// Exposes the Explorer ops controller (including `RecentProjectsService`).
    pub(crate) const fn explorer_ops(&self) -> &ExplorerOpsController {
        &self.w8.explorer_ops
    }

    /// Exposes mutable access to the Explorer ops controller.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "Controller accessor for Explorer rename and trash operations."
        )
    )]
    pub(crate) fn explorer_ops_mut(&mut self) -> &mut ExplorerOpsController {
        &mut self.w8.explorer_ops
    }

    /// Exposes read-only access to the real 2-pane split layout state.
    pub(crate) const fn split_layout(&self) -> &SplitLayoutState {
        &self.w8.split
    }

    /// Exposes mutable access to the real 2-pane split layout state.
    #[cfg(test)]
    pub(crate) fn split_layout_mut(&mut self) -> &mut SplitLayoutState {
        &mut self.w8.split
    }

    /// Polls the background `WorkspaceFileIndex` coordinator for a fresh snapshot.
    pub(crate) fn poll_quick_open_index(
        &mut self,
    ) -> Option<std::sync::Arc<kode_core::WorkspaceFileIndex>> {
        self.w8.quick_open_index.poll()
    }

    /// Invalidates the background file index after filesystem mutations and restarts scanning.
    #[allow(dead_code, reason = "Called by Explorer mutations and watcher hooks")]
    pub(crate) fn invalidate_quick_open_index(&mut self) {
        self.w8
            .quick_open_index
            .start_scan(self.root.clone(), self.w8.workspace_gen);
    }

    /// Returns all currently open `ViewId`s in document registry order.
    pub(crate) fn registry_view_ids(&self) -> Vec<kode_core::services::ViewId> {
        let mut live = Vec::new();
        for doc in self.registry.documents() {
            live.extend(self.registry.views_for_document(doc.document_id()));
        }
        live
    }

    /// Removes duplicate `active_view_id` (already defined in `cursor.rs`).
    /// Returns the display path for `view_id`, or `None` if unknown or untitled.
    pub(crate) fn display_path_for_view(
        &self,
        view_id: kode_core::services::ViewId,
    ) -> Option<String> {
        let entry = self.registry.view(view_id)?;
        let doc = self.registry.document(entry.document_id())?;
        let path = doc.display_path();
        (!path.is_empty()).then(|| path.to_owned())
    }

    /// Returns whether the document referenced by `view_id` currently has unsaved edits.
    pub(crate) fn is_view_dirty(&self, view_id: kode_core::services::ViewId) -> bool {
        self.registry
            .view(view_id)
            .and_then(|v| self.registry.document(v.document_id()))
            .is_some_and(|d| d.buffer().is_dirty())
    }

    /// Jumps the active caret to a 0-based `(line, col)` and scrolls it into view.
    pub(crate) fn jump_to_line_col(&mut self, line: u64, col: u64) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let buffer = tab.buffer();
        let max_line = buffer.line_count().saturating_sub(1);
        let target_line = line.min(max_line);
        let line_start = buffer.line_to_offset(target_line).map_or(0, |off| off.0);
        let line_end = super::cursor::line_end_offset(buffer, target_line, line_start);
        let byte = super::super::grapheme::offset_at_grapheme_col(
            buffer,
            line_start,
            line_end,
            col as usize,
        )
        .0;
        self.place_cursor_at_byte(byte, false);
    }

    /// Jumps the active caret to a 0-based `(line, col)` and centers it vertically in the viewport.
    pub(crate) fn jump_to_line_col_centered(&mut self, line: u64, col: u64) {
        self.jump_to_line_col(line, col);
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let target_display = self.display_row_for_line(self.cursor_line.saturating_sub(1));
        let total_display = self.active_display_row_count();
        let visible = self.visible_lines.max(1);
        let max_scroll = total_display.saturating_sub(visible);
        let centered_scroll = target_display.saturating_sub(visible / 2).min(max_scroll);
        if let Some(state) = self.view_states.get_mut(&view_id) {
            state.scroll_line = centered_scroll;
            state.scroll_sub_line_px = 0.0;
        }
    }

    /// Selects the matched text span at 1-based byte `(line, col)` when jumping from a search hit.
    pub(crate) fn select_search_hit_span_if_present(&mut self, rel_path: &str, line: u64, col: u64) {
        use crate::search_panel::view_state::normalize_search_path;
        let norm = normalize_search_path(rel_path);
        let span_len = self.search.hits().iter().find(|h| {
            normalize_search_path(&h.path) == norm
                && h.line == line
                && h.column == col
                && !h.matched_text.is_empty()
        }).map(|h| h.matched_text.len() as u64);
        let Some(span_len) = span_len else { return; };
        let bounds = self.active_tab().map(|tab| {
            let buf = tab.buffer();
            let line_zero = line.saturating_sub(1).min(buf.line_count().saturating_sub(1));
            let line_start = buf.line_to_offset(line_zero).map_or(0, |off| off.0);
            let start = line_start.saturating_add(col.saturating_sub(1)).min(buf.len());
            let end = start.saturating_add(span_len).min(buf.len());
            (start, end)
        });
        if let Some((start, end)) = bounds && end > start {
            self.place_cursor_at_byte(start, false);
            self.place_cursor_at_byte(end, true);
            if let Some(view_id) = self.registry.active_view() {
                let target_display = self.display_row_for_line(self.cursor_line.saturating_sub(1));
                let visible = self.visible_lines.max(1);
                let max_scroll = self.active_display_row_count().saturating_sub(visible);
                let centered = target_display.saturating_sub(visible / 2).min(max_scroll);
                if let Some(state) = self.view_states.get_mut(&view_id) {
                    state.scroll_line = centered;
                    state.scroll_sub_line_px = 0.0;
                }
            }
        }
    }

    /// Opens the active document in the Secondary split pane using an independent `ViewId`.
    pub(crate) fn open_active_in_secondary_split(&mut self) -> Result<(), String> {
        let Some(source_view) = self.registry.active_view() else {
            return Err("no active document to split".to_string());
        };
        let Some(doc_id) = self.registry.active_document_id() else {
            return Err("no active document to split".to_string());
        };
        let mut live = Vec::new();
        for doc in self.registry.documents() {
            live.extend(self.registry.views_for_document(doc.document_id()));
        }
        self.w8.split.sync_with_registry(&live, Some(source_view));
        let plan = self
            .w8
            .split
            .open_in_secondary_split(doc_id, Some(source_view), |vid| {
                self.registry.view(vid).map(|v| v.document_id())
            });
        if let Some(existing) = plan.reuse_existing_view {
            self.w8
                .split
                .focus_view_in_group(EditorGroupId::Secondary, existing);
            return self.activate_view(existing);
        }
        if plan.needs_new_view {
            let Some(resource_id) = self.registry.document(doc_id).map(|d| d.resource_id()) else {
                return Err("document resource unavailable for split".to_string());
            };
            let opened = self
                .registry
                .open_view(resource_id)
                .map_err(|e| format!("failed to open secondary view: {e}"))?;
            let new_view = opened.view_id();
            if let Some(state) = self.view_states.get(&source_view).copied() {
                self.view_states.insert(new_view, state);
            }
            self.w8.split.commit_secondary_split_view(new_view);
            return self.activate_view(new_view);
        }
        Ok(())
    }

    /// Installs the live single-instance loopback server for idle-loop request draining.
    pub(crate) fn attach_ipc_server(
        &mut self,
        server: std::sync::Arc<crate::cli::SingleInstanceServer>,
    ) {
        self.w8.ipc_server = Some(server);
    }

    /// Returns a cloned handle to the host coalesced wake notifier, if attached.
    pub(crate) fn wake_handle(&self) -> Option<crate::fixture::host::AsyncWakeHandle> {
        self.wake.clone()
    }

    /// Drains authenticated single-instance IPC requests into the live workbench.
    ///
    /// Keeps `--wait` (`GIT_EDITOR`) TCP streams open until the workbench closes so callers
    /// block until editing completes and exit cleanly with code `0` on EOF.
    pub(crate) fn drain_ipc_requests(&mut self) -> bool {
        let Some(server) = self.w8.ipc_server.clone() else {
            return false;
        };
        let requests = server.drain_requests();
        if requests.is_empty() {
            return false;
        }
        let mut changed = false;
        for pending in requests {
            let intent = super::cli_launch::LaunchIntent {
                targets: pending.req.targets,
                diff: pending.req.diff,
                wait: pending.req.wait,
            };
            if self.apply_launch_intent(&intent).is_ok() {
                changed = true;
            }
            if let Some(stream) = pending.wait_stream {
                self.w8.ipc_wait_channels.push(stream);
            }
        }
        changed
    }

    /// Reconciles `split_layout` against the live `DocumentRegistry` view list so single-pane
    /// bulk tab-close actions (`CloseOthers`, `CloseToRight`, `CloseSaved`, `CloseAll`) never
    /// operate on a stale empty group list.
    pub(crate) fn sync_split_layout(&mut self) {
        let live: Vec<kode_core::services::ViewId> = self
            .live_tab_view_ids()
            .into_iter()
            .map(kode_core::services::ViewId::new)
            .collect();
        let active = self.registry.active_view();
        self.w8.split.sync_with_registry(&live, active);
    }

    /// Closes one view inside `group` while keeping shared `Document`s alive across split panes.
    pub(crate) fn close_view_in_split_group(
        &mut self,
        group: EditorGroupId,
        view_id: kode_core::services::ViewId,
    ) -> Result<(), String> {
        let doc_of = |vid| self.registry.view(vid).map(|v| v.document_id());
        let disposition = self.w8.split.close_view_in_group(group, view_id, doc_of);
        match disposition {
            CloseViewDisposition::KeepDocument { .. } => {
                self.view_states.remove(&view_id);
                let _ = self.registry.close_view(view_id);
                if let Some(next_active) = self.w8.split.active_view() {
                    let _ = self.activate_view(next_active);
                }
                Ok(())
            }
            CloseViewDisposition::CloseDocumentIfCleanOrPrompt { .. }
            | CloseViewDisposition::UnknownDocument { .. }
            | CloseViewDisposition::NotFound => self.close_view(view_id),
        }
    }

    /// Switches the active workspace root in-place, rotating `workspace_gen` and recording MRU.
    pub(crate) fn switch_workspace_root(&mut self, new_root: &Path) -> Result<(), String> {
        let canonical = std::fs::canonicalize(new_root)
            .map_err(|e| format!("workspace root could not be opened: {e}"))?;
        let mut next = Self::new(&canonical)?;
        next.inherit_lsp_auto_preferences(self);
        let next_gen = self.w8.workspace_gen.saturating_add(1);
        let mut recent = self.w8.explorer_ops.recent().clone();
        let mut workspaces = self.w8.workspaces.clone();
        let _ = workspaces.open_workspace(canonical.to_string_lossy().as_ref());
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let _ = recent.record_open(canonical.to_string_lossy().as_ref(), now_secs);
        let wake = self.wake.clone();
        self.stop_workspace_watcher();
        *self = next;
        self.w8.workspace_gen = next_gen;
        self.w8
            .explorer_ops
            .switch_workspace(canonical.clone(), next_gen);
        self.w8.workspaces = workspaces;
        *self.w8.explorer_ops.recent_mut() = recent;
        self.w8.quick_open_index.start_scan(canonical, next_gen);
        self.terminal
            .set_workspace_root(Some(self.root.clone()), next_gen);
        if let Some(handle) = wake {
            self.set_wake_handle(handle);
        }
        Ok(())
    }

    /// Syncs `RecentProjectsService` on startup without overwriting unrelated entries.
    pub(crate) fn record_current_workspace_recent(&mut self) {
        let path_str = self.root.to_string_lossy().into_owned();
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let _ = self
            .w8
            .explorer_ops
            .recent_mut()
            .record_open(&path_str, now_secs);
    }

    /// Extracts outline symbol candidates from the active document for Quick Open `@` mode.
    #[allow(dead_code, reason = "Used directly via set_active_document_context")]
    pub(crate) fn active_outline_symbols(
        &self,
    ) -> Vec<crate::workbench_app::quick_open::OutlineSymbol> {
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        let path = tab.display_path();
        let Ok(text) = tab.buffer().read_text() else {
            return Vec::new();
        };
        crate::workbench_app::quick_open::extract_symbols(path, &text)
    }
}

#[cfg(test)]
mod tests_centered_jump {
    use super::super::KodeWorkbench;

    #[test]
    fn jump_to_line_col_centered_centers_target_row() {
        let dir = std::env::temp_dir().join(format!("kode-w25-center-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let content: String = (1..=200).map(|i| format!("let v_{i} = {i};\n")).collect();
        std::fs::write(dir.join("big.rs"), content).unwrap_or_else(|e| panic!("write: {e}"));
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        wb.open_file("big.rs").unwrap_or_else(|e| panic!("open: {e}"));
        wb.visible_lines = 40;
        wb.jump_to_line_col_centered(99, 0);
        let scroll = wb.active_view_state().scroll_line;
        assert_eq!(wb.cursor_line, 100);
        assert_eq!(scroll, 79);
        wb.jump_to_line_col_centered(2, 0);
        assert_eq!(wb.cursor_line, 3);
        assert_eq!(wb.active_view_state().scroll_line, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
