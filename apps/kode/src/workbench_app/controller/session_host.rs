// @author kongweiguang
#![deny(unsafe_code)]

//! Live workbench session persistence and restore wired to `kode_core::session`.
//!
//! Stores per-workspace snapshots and crash-safe hot-exit drafts under
//! `<resolve_user_data_dir()>/sessions/`, keeping unit tests isolated unless an
//! explicit temporary directory is passed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kode_buffer::ByteOffset;
use kode_core::services::{DocumentId, ResourceKey, ViewId};
use kode_core::session::{
    DockLayoutSnapshot, HotExitDraft, SessionCodecError, SessionTabSnapshot, SplitLayoutSnapshot,
    WorkspaceSessionSnapshot, load_hot_exit_drafts, load_snapshot, normalize_workspace_path,
    remove_hot_exit_draft, save_snapshot_atomic, write_hot_exit_draft_atomic,
};

use super::KodeWorkbench;
use crate::workbench_app::chrome::tokens::EDITOR_ACTUAL_ROW_HEIGHT_PX;
use crate::workbench_app::messages::chrome_layout::W10State;
use crate::workbench_app::shell_state::ShellState;
use crate::workbench_app::util::cursor_coordinates;

/// Maximum UTF-8 buffer byte size eligible for atomic hot-exit draft persistence.
const MAX_HOT_EXIT_BYTES: u64 = 1024 * 1024;

/// Returns the isolated `<user_data_dir>/sessions` root when outside unit tests.
pub(crate) fn default_sessions_dir() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    kode_core::workbench::resolve_user_data_dir().map(|dir| dir.join("sessions"))
}

/// Computes deterministic per-workspace `(snapshot_path, drafts_dir)` inside `base_dir`.
#[must_use]
pub(crate) fn workspace_session_paths(base_dir: &Path, root_path: &str) -> (PathBuf, PathBuf) {
    let normalized = normalize_workspace_path(root_path);
    let slug = fnv1a_hex(&normalized);
    (
        base_dir.join(format!("{slug}.json")),
        base_dir.join(format!("{slug}-drafts")),
    )
}

impl KodeWorkbench {
    /// Captures the live open tabs, active tab, cursor/scroll, docks, and split layout.
    #[must_use]
    pub(crate) fn capture_session_snapshot(
        &self,
        shell: &ShellState,
        w10: &W10State,
    ) -> WorkspaceSessionSnapshot {
        let mut snap = WorkspaceSessionSnapshot::new(self.workspace_root_str());
        let active_doc = self.registry.active_document_id();
        for entry in self.registry.documents() {
            let key = entry.resource_key();
            if matches!(key, ResourceKey::Welcome) {
                continue;
            }
            let view_id = self
                .registry
                .views_for_document(entry.document_id())
                .into_iter()
                .next();
            let vstate = view_id
                .and_then(|vid| self.view_states.get(&vid).copied())
                .unwrap_or_default();
            let (cursor_line, cursor_col) =
                cursor_coordinates(entry.buffer(), vstate.offset).unwrap_or((1, 1));
            let pinned = view_id.is_some_and(|vid| shell.w6.tabs_ui.is_pinned(vid.raw()));
            let mut tab = match key {
                ResourceKey::Untitled(_) => SessionTabSnapshot::untitled(entry.display_path()),
                _ => SessionTabSnapshot::file(entry.display_path()),
            };
            tab.cursor_line = cursor_line;
            tab.cursor_col = cursor_col;
            tab.scroll_top_px = vstate.scroll_line as f64 * f64::from(EDITOR_ACTUAL_ROW_HEIGHT_PX);
            tab.scroll_left_px = vstate.scroll_col as f64;
            tab.pinned = pinned;
            if active_doc == Some(entry.document_id()) {
                tab.folded_lines = self
                    .editor
                    .folding()
                    .collapsed_anchor_lines()
                    .into_iter()
                    .collect();
                snap.active_tab = Some(snap.tabs.len());
            }
            snap.tabs.push(tab);
        }
        snap.docks = DockLayoutSnapshot {
            left_open: shell.left.open,
            left_width_px: f64::from(w10.layout_prefs.left_dock_width_px),
            right_open: shell.right.open,
            right_width_px: f64::from(w10.layout_prefs.right_dock_width_px),
            bottom_open: shell.bottom.open,
            bottom_height_px: f64::from(w10.layout_prefs.bottom_drawer_height_px),
        };
        snap.bottom_active_panel = Some(shell.bottom.active.raw().to_string());
        if self.w8.split.split_active {
            let sec_tab = self
                .w8
                .split
                .secondary
                .active_view
                .and_then(|vid| self.registry.view(vid))
                .and_then(|ve| self.registry.document(ve.document_id()))
                .and_then(|doc| {
                    let display = doc.display_path();
                    snap.tabs.iter().position(|t| {
                        if matches!(doc.resource_key(), ResourceKey::Untitled(_)) {
                            t.is_untitled && t.title == display
                        } else {
                            !t.is_untitled && t.path == display
                        }
                    })
                });
            snap.split = Some(SplitLayoutSnapshot {
                split_ratio: f64::from(self.w8.split.ratio()),
                vertical: self.w8.split.axis() == super::split_groups::SplitAxisKind::Horizontal,
                secondary_tab_index: sec_tab,
            });
        }
        snap
    }

    /// Saves the live session snapshot and syncs atomic hot-exit drafts under `base_dir`.
    pub(crate) fn save_session_to_dir(
        &self,
        base_dir: &Path,
        shell: &ShellState,
        w10: &W10State,
    ) -> Result<(), SessionCodecError> {
        let root_str = self.workspace_root_str();
        let (snap_path, drafts_dir) = workspace_session_paths(base_dir, &root_str);
        let snap = self.capture_session_snapshot(shell, w10);
        save_snapshot_atomic(&snap_path, &snap)?;

        let mut live_dirty_ids = BTreeSet::new();
        for entry in self.registry.documents() {
            let Some(draft_id) = draft_id_for_resource(entry.resource_key(), entry.display_path())
            else {
                continue;
            };
            // E0-017: a document whose unsaved edits were explicitly discarded must never leave a
            // hot-exit draft behind, otherwise reopening would resurrect the discarded content.
            if self.w8.discarded_recovery.contains(&entry.document_id()) {
                let _ = remove_hot_exit_draft(&drafts_dir, &draft_id);
                continue;
            }
            let buf = entry.buffer();
            if !buf.is_dirty() || buf.len() > MAX_HOT_EXIT_BYTES {
                let _ = remove_hot_exit_draft(&drafts_dir, &draft_id);
                continue;
            }
            let Ok(content) = buf.read_text() else {
                continue;
            };
            let target_path = match entry.resource_key() {
                ResourceKey::File(_) => Some(entry.display_path().to_owned()),
                _ => None,
            };
            let draft = HotExitDraft {
                draft_id: draft_id.clone(),
                target_path,
                title: entry.display_path().to_owned(),
                content,
                saved_revision: buf.durable_revision().raw(),
                current_revision: buf.revision().raw(),
            };
            write_hot_exit_draft_atomic(&drafts_dir, &draft)?;
            live_dirty_ids.insert(draft_id);
        }
        prune_stale_drafts(&drafts_dir, &live_dirty_ids);
        Ok(())
    }

    /// Restores docks, open tabs, active tab, cursor/scroll, split, and hot-exit drafts.
    ///
    /// Returns `true` when any real tab or draft was restored so fallback startup hydration
    /// will not replace the user's active tab with a default entry file.
    pub(crate) fn restore_session_from_dir(
        &mut self,
        base_dir: &Path,
        shell: &mut ShellState,
        w10: &mut W10State,
    ) -> bool {
        let root_str = self.workspace_root_str();
        let (snap_path, drafts_dir) = workspace_session_paths(base_dir, &root_str);
        let mut restored_any = false;
        let mut restored_views: Vec<Option<ViewId>> = Vec::new();
        let mut pending_folds: Option<(ViewId, Vec<u64>)> = None;

        if let Ok(snap) = load_snapshot(&snap_path)
            && snap.root_path == normalize_workspace_path(&root_str)
        {
            apply_dock_layout(shell, w10, snap.docks);
            if let Some(raw_str) = snap.bottom_active_panel.as_deref()
                && let Ok(raw) = raw_str.parse::<u64>()
                && let Some(panel) = crate::workbench_app::shell_state::PanelId::from_raw(raw)
            {
                shell.bottom.active = panel;
            }
            for tab in &snap.tabs {
                let opened = if tab.is_untitled {
                    self.new_untitled()
                        .ok()
                        .and_then(|()| self.registry.active_view())
                } else if self.root.join(&tab.path).is_file() {
                    self.open_file_deferred_git(&tab.path)
                        .ok()
                        .map(|doc| doc.view_id())
                } else {
                    None
                };
                if let Some(vid) = opened {
                    self.apply_restored_tab_view(vid, tab, shell);
                    restored_any = true;
                }
                restored_views.push(opened);
            }
            if let Some(split) = snap.split {
                self.w8.split.set_ratio(split.split_ratio as f32);
                self.w8.split.set_axis(if split.vertical {
                    super::split_groups::SplitAxisKind::Horizontal
                } else {
                    super::split_groups::SplitAxisKind::Vertical
                });
                if let Some(sec_idx) = split.secondary_tab_index
                    && let Some(Some(sec_vid)) = restored_views.get(sec_idx).copied()
                {
                    let _ = self.activate_view(sec_vid);
                    let _ = self.open_active_in_secondary_split();
                }
            }
            if let Some(active_idx) = snap.active_tab
                && let Some(Some(active_vid)) = restored_views.get(active_idx).copied()
            {
                let _ = self.activate_view(active_vid);
                if let Some(active_tab) = snap.tabs.get(active_idx)
                    && !active_tab.folded_lines.is_empty()
                {
                    pending_folds = Some((active_vid, active_tab.folded_lines.clone()));
                }
            }
        }

        if self.restore_hot_exit_drafts(&drafts_dir) {
            restored_any = true;
        }
        if restored_any {
            self.close_clean_welcome_if_superseded();
            self.mark_entry_file_opened();
        }
        // Record restored folds as pending so the first published background analysis applies
        // them once and out-of-range anchors are discarded instead of retried.
        if let Some((active_vid, folded_lines)) = pending_folds
            && self.registry.active_view() == Some(active_vid)
            && let Some(document_id) = self.active_tab().map(|tab| tab.document_id())
        {
            self.editor
                .set_pending_fold_restore(document_id, Some(active_vid), folded_lines);
        }
        restored_any
    }

    /// Records `document_ids` as discarded and removes any hot-exit draft under `base_dir` (E0-017).
    ///
    /// Called when the user approves `Don't Save / Discard & Close` so the crash-recovery draft and
    /// the buffer WAL barrier together guarantee a discarded document cannot be resurrected.
    pub(crate) fn purge_discarded_recovery(
        &mut self,
        base_dir: &Path,
        document_ids: &[DocumentId],
    ) {
        let root_str = self.workspace_root_str();
        let (_, drafts_dir) = workspace_session_paths(base_dir, &root_str);
        for doc_id in document_ids {
            self.w8.discarded_recovery.insert(*doc_id);
            let Some(entry) = self.registry.document(*doc_id) else {
                continue;
            };
            if let Some(draft_id) =
                draft_id_for_resource(entry.resource_key(), entry.display_path())
            {
                let _ = remove_hot_exit_draft(&drafts_dir, &draft_id);
            }
        }
    }

    /// Clears the discarded flag when a document becomes dirty again (new edits after discard).
    #[allow(
        dead_code,
        reason = "Called when a discarded-then-reopened document is edited again."
    )]
    pub(crate) fn forget_discarded_recovery(&mut self, document_id: DocumentId) {
        self.w8.discarded_recovery.remove(&document_id);
    }

    /// Saves the active session into the isolated default sessions directory, if enabled.
    pub(crate) fn save_default_session(&self, shell: &ShellState, w10: &W10State) {
        if let Some(dir) = default_sessions_dir() {
            let _ = self.save_session_to_dir(&dir, shell, w10);
        }
    }

    /// Restores the active session from the isolated default sessions directory, if enabled.
    pub(crate) fn restore_default_session(
        &mut self,
        shell: &mut ShellState,
        w10: &mut W10State,
    ) -> bool {
        let Some(dir) = default_sessions_dir() else {
            return false;
        };
        self.restore_session_from_dir(&dir, shell, w10)
    }

    fn apply_restored_tab_view(
        &mut self,
        vid: ViewId,
        tab: &SessionTabSnapshot,
        shell: &mut ShellState,
    ) {
        if tab.pinned {
            shell.w6.tabs_ui.pinned_views.insert(vid.raw());
        }
        let _ = self.activate_view(vid);
        if let Some(active) = self.active_tab() {
            let buf = active.buffer();
            let zero_line = tab
                .cursor_line
                .saturating_sub(1)
                .min(buf.line_count().saturating_sub(1));
            let line_start = buf.line_to_offset(zero_line).map_or(0, |o| o.0);
            let next_start = buf
                .line_to_offset(zero_line.saturating_add(1))
                .map_or(buf.len(), |o| o.0);
            let max_col = next_start.saturating_sub(line_start);
            let offset = line_start.saturating_add(tab.cursor_col.saturating_sub(1).min(max_col));
            let mut vstate = self.view_states.get(&vid).copied().unwrap_or_default();
            vstate.offset = offset;
            vstate.selection_anchor = None;
            let row_h = f64::from(EDITOR_ACTUAL_ROW_HEIGHT_PX).max(1.0);
            let scroll_line = (tab.scroll_top_px.max(0.0) / row_h).round() as u64;
            vstate.scroll_line = scroll_line.min(buf.line_count().saturating_sub(1));
            vstate.scroll_col = tab.scroll_left_px.max(0.0).round() as usize;
            self.view_states.insert(vid, vstate);
        }
        self.sync_cursor_from_active_view();
    }

    fn restore_hot_exit_drafts(&mut self, drafts_dir: &Path) -> bool {
        let Ok(drafts) = load_hot_exit_drafts(drafts_dir) else {
            return false;
        };
        let mut restored = false;
        for draft in drafts {
            if let Some(rel) = draft.target_path.as_deref() {
                if !self.root.join(rel).is_file() {
                    continue;
                }
                if self.open_file_deferred_git(rel).is_err() {
                    continue;
                }
                let Some(buf) = self.active_tab().map(|t| t.buffer()) else {
                    continue;
                };
                let existing = buf.read_text().unwrap_or_default();
                if existing == draft.content {
                    continue;
                }
                let end = ByteOffset(buf.len());
                if self.edit_active(ByteOffset(0), end, &draft.content).is_ok() {
                    let _ = self.replace_active_document_analysis();
                    restored = true;
                }
            } else if self.new_untitled().is_ok() {
                if !draft.content.is_empty() {
                    let _ = self.edit_active(ByteOffset(0), ByteOffset(0), &draft.content);
                    let _ = self.replace_active_document_analysis();
                }
                restored = true;
            }
        }
        restored
    }

    fn close_clean_welcome_if_superseded(&mut self) {
        let welcome_vid = self
            .registry
            .documents()
            .find(|doc| {
                matches!(doc.resource_key(), ResourceKey::Welcome) && !doc.buffer().is_dirty()
            })
            .and_then(|doc| {
                self.registry
                    .views_for_document(doc.document_id())
                    .into_iter()
                    .next()
            });
        if let Some(vid) = welcome_vid
            && self.registry.view_count() > 1
        {
            let _ = self.close_view(vid);
        }
    }
}

/// Applies persisted dock open flags and dimensions through `PersistedLayoutPrefs::sanitized`.
fn apply_dock_layout(shell: &mut ShellState, w10: &mut W10State, docks: DockLayoutSnapshot) {
    shell.left.open = docks.left_open;
    shell.right.open = docks.right_open;
    shell.bottom.open = docks.bottom_open;
    w10.layout_prefs.left_dock_width_px = docks.left_width_px as f32;
    w10.layout_prefs.right_dock_width_px = docks.right_width_px as f32;
    w10.layout_prefs.bottom_drawer_height_px = docks.bottom_height_px as f32;
    w10.layout_prefs = w10.layout_prefs.sanitized();
}

/// Builds a traversal-safe deterministic draft identifier for a document resource.
fn draft_id_for_resource(key: &ResourceKey, display_path: &str) -> Option<String> {
    match key {
        ResourceKey::Welcome => None,
        ResourceKey::File(_) => {
            let norm = normalize_workspace_path(display_path);
            Some(format!("file-{}", fnv1a_hex(&norm)))
        }
        ResourceKey::Untitled(serial) => Some(format!("untitled-{serial}")),
        _ => None,
    }
}

/// Removes stale draft files whose owning documents are no longer dirty.
fn prune_stale_drafts(drafts_dir: &Path, live_dirty_ids: &BTreeSet<String>) {
    let Ok(existing) = load_hot_exit_drafts(drafts_dir) else {
        return;
    };
    for draft in existing {
        if !live_dirty_ids.contains(&draft.draft_id) {
            let _ = remove_hot_exit_draft(drafts_dir, &draft.draft_id);
        }
    }
}

/// Computes a stable 64-bit FNV-1a lowercase hex digest (zero external crates).
fn fnv1a_hex(input: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in input.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Returns whether a reducer message mutates persisted tabs, splits, or dock layout.
///
/// Persisting immediately on these transitions keeps session restore intact even if the
/// process terminates forcibly without running `WM_CLOSE`.
#[must_use]
pub(crate) const fn msg_affects_session(
    message: &crate::workbench_app::messages::WorkbenchMsg,
) -> bool {
    use crate::workbench_app::messages::WorkbenchMsg;
    matches!(
        message,
        WorkbenchMsg::OpenFile(_)
            | WorkbenchMsg::OpenLocation(_)
            | WorkbenchMsg::ActivateTab(_)
            | WorkbenchMsg::CloseTab(_)
            | WorkbenchMsg::NewTab
            | WorkbenchMsg::SplitEditor
            | WorkbenchMsg::SplitRight
            | WorkbenchMsg::SplitDown
            | WorkbenchMsg::CloseSplit
            | WorkbenchMsg::MoveTabToOtherPane
            | WorkbenchMsg::TogglePreview
            | WorkbenchMsg::TabRailAction(_)
            | WorkbenchMsg::ToggleLeftPanel(_)
            | WorkbenchMsg::ToggleRightPanel(_)
            | WorkbenchMsg::ToggleBottomPanel(_)
            | WorkbenchMsg::HidePanel(_)
            | WorkbenchMsg::RestorePanel(_)
            | WorkbenchMsg::MovePanel(_, _)
    )
}

/// Persists the active workbench session snapshot if the controller is not currently borrowed.
pub(crate) fn persist_default_session(state: &crate::workbench_app::messages::WorkbenchState) {
    if let Ok(controller) = state.controller.try_borrow() {
        controller.save_default_session(&state.shell, &state.w10);
    }
}

#[cfg(test)]
mod tests;
