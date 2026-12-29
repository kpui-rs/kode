// @author kongweiguang
#![deny(unsafe_code)]

//! Secondary split-pane view projection keeping `controller/workspace_dialog_state.rs` and `emit/editor.rs` compact.

#[path = "search_replace_ops.rs"]
mod search_replace_ops;

use std::path::Path;
use std::sync::{Arc, Mutex};

use kode_core::search::GlobalSearchEngine;
use kode_core::workspace::{StdWorkspaceFs, WorkspaceTree};
use kpui::prelude::{Px, Size};

use super::KodeWorkbench;
use super::split_groups::EditorGroupId;
use crate::explorer::ExplorerController;
use crate::search_panel::SearchPanelController;
use crate::workbench_app::model::{EditorLineView, TabView};
use crate::workbench_app::shell_state::DrawerMode;
use crate::workbench_app::syntax::{LineWindow, visible_editor_lines_window_with_spans};

/// Independent view snapshot rendered in the Secondary pane when Split Editor is active.
#[derive(Clone, Debug)]
pub(crate) struct SecondaryPaneView {
    pub(crate) active_group: EditorGroupId,
    pub(crate) ratio: f32,
    pub(crate) primary_view_ids: Vec<kode_core::services::ViewId>,
    pub(crate) secondary_tabs: Vec<TabView>,
    pub(crate) secondary_active_path: String,
    pub(crate) secondary_lines: Vec<EditorLineView>,
    pub(crate) secondary_total_lines: u64,
    pub(crate) secondary_scroll_col: usize,
    pub(crate) secondary_cursor_line: u64,
    pub(crate) secondary_has_doc: bool,
    pub(crate) secondary_error: Option<String>,
    pub(crate) secondary_selection: Option<(u64, u64)>,
}

impl KodeWorkbench {
    /// Focuses either `Primary` or `Secondary` split group and activates that group's view.
    pub(crate) fn focus_split_group(&mut self, group: EditorGroupId) -> Result<(), String> {
        if !self.w8.split.focus_group(group) {
            return Ok(());
        }
        if let Some(vid) = self.w8.split.active_view_in(group) {
            self.activate_view(vid)?;
        }
        Ok(())
    }

    /// Projects the Secondary pane snapshot when Split Editor is active.
    #[allow(
        clippy::too_many_lines,
        reason = "Secondary pane projection mirrors the primary display-row slice in one pass"
    )]
    pub(crate) fn build_secondary_pane_view(
        &self,
        viewport: Size<Px>,
        drawer: DrawerMode,
        diff_toolbar: bool,
        all_tabs: &[TabView],
    ) -> Option<SecondaryPaneView> {
        if !self.w8.split.split_active || self.w8.split.secondary.is_empty() {
            return None;
        }
        let sec_order = &self.w8.split.secondary.tab_order;
        let sec_active = self.w8.split.secondary.active_view;
        let secondary_tabs: Vec<TabView> = sec_order
            .iter()
            .filter_map(|vid| {
                let mut tab = all_tabs.iter().find(|t| t.view_id == *vid)?.clone();
                tab.active = Some(*vid) == sec_active;
                Some(tab)
            })
            .collect();
        let primary_view_ids = self.w8.split.primary.tab_order.clone();
        let (lines, total_lines, scroll_col, cursor_line, active_path, has_doc, err, selection) =
            if let Some(vid) = sec_active
                && let Some(view_entry) = self.registry.view(vid)
                && let Some(doc) = self.registry.document(view_entry.document_id())
            {
                let vstate = self.view_states.get(&vid).copied().unwrap_or_default();
                let folding = self.editor.folding_for_view(vid);
                let total_display = folding.map_or_else(
                    || doc.buffer().line_count(),
                    |map| {
                        let rows = map.display_row_count();
                        if rows == 0 { doc.buffer().line_count() } else { rows }
                    },
                );
                let max_lines = self
                    .pane_heights
                    .editor_visible_lines(viewport.height.0, drawer, diff_toolbar)
                    .max(1);
                let start_row = vstate.scroll_line.min(total_display.saturating_sub(1));
                let mut doc_lines: Vec<u64> = Vec::new();
                match folding {
                    Some(map) => {
                        let mut row = start_row;
                        while row < total_display && (doc_lines.len() as u64) < max_lines {
                            if let Some(physical) = map.physical_line(row) {
                                doc_lines.push(physical);
                            }
                            row = row.saturating_add(1);
                        }
                    }
                    None => {
                        let end = doc
                            .buffer()
                            .line_count()
                            .min(start_row.saturating_add(max_lines));
                        doc_lines.extend(start_row..end);
                    }
                }
                let path = doc.display_path().to_owned();
                let mut lines = Vec::new();
                let mut err = None;
                let mut idx = 0_usize;
                while idx < doc_lines.len() {
                    let run_start = doc_lines[idx];
                    let mut run_len = 1_u64;
                    while idx + (run_len as usize) < doc_lines.len()
                        && doc_lines[idx + (run_len as usize)] == run_start.saturating_add(run_len)
                    {
                        run_len = run_len.saturating_add(1);
                    }
                    let win = LineWindow {
                        start_line: run_start,
                        max_lines: run_len,
                        start_col: vstate.scroll_col,
                        max_cols: 60,
                        cursor_offset: Some(vstate.offset),
                    };
                    let cached = self.editor.syntax_spans_for_window(
                        doc.document_id(),
                        doc.buffer(),
                        &path,
                        win,
                    );
                    match visible_editor_lines_window_with_spans(
                        doc.buffer(),
                        &path,
                        self.editor.language_override(doc.document_id()),
                        win,
                        cached.as_deref(),
                    ) {
                        Ok(mut seg) => lines.append(&mut seg),
                        Err(e) => {
                            if err.is_none() {
                                err = Some(e);
                            }
                        }
                    }
                    idx += run_len as usize;
                }
                let cursor_line = doc
                    .buffer()
                    .offset_to_line_col(kode_buffer::ByteOffset(vstate.offset))
                    .map_or(1, |p| p.line.saturating_add(1));
                (
                    lines,
                    total_display,
                    vstate.scroll_col,
                    cursor_line,
                    path,
                    true,
                    err,
                    vstate.selection_range(),
                )
            } else {
                (Vec::new(), 0, 0, 1, String::new(), false, None, None)
            };
        Some(SecondaryPaneView {
            active_group: self.w8.split.active_group,
            ratio: self.w8.split.ratio(),
            primary_view_ids,
            secondary_tabs,
            secondary_active_path: active_path,
            secondary_lines: lines,
            secondary_total_lines: total_lines,
            secondary_scroll_col: scroll_col,
            secondary_cursor_line: cursor_line,
            secondary_has_doc: has_doc,
            secondary_error: err,
            secondary_selection: selection,
        })
    }

    /// Rebinds open document paths inside `DocumentRegistry` after rename/cut-paste moves.
    pub(crate) fn apply_path_rewrites(&mut self, rewrites: &[crate::explorer::ops::PathRewrite]) {
        for rw in rewrites {
            let old_abs = self.root.join(&rw.old_path);
            let new_abs = self.root.join(&rw.new_path);
            let resource_id = self
                .registry
                .document_for_key(&kode_core::services::ResourceKey::File(old_abs))
                .map(|d| d.resource_id());
            if let Some(res_id) = resource_id {
                let _ = self
                    .registry
                    .rebind_file_path(res_id, &new_abs, rw.new_path.clone());
            }
        }
    }

    /// Returns unique relative file paths present in the current global search hit list.
    pub(crate) fn view_search_hit_paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        for hit in self.search.hits() {
            if !paths.contains(&hit.path) {
                paths.push(hit.path.clone());
            }
        }
        paths
    }

    /// Groups current global search hits into exact UTF-8 byte spans per file for safe replace.
    ///
    /// Reads live buffer contents for open dirty documents so unsaved edits are never masked by
    /// stale disk bytes.
    pub(crate) fn grouped_replace_targets(
        &self,
    ) -> Vec<(String, Vec<crate::search_panel::replace::ReplaceMatchSpan>)> {
        use std::collections::BTreeMap;
        let mut by_file: BTreeMap<String, Vec<crate::search_panel::replace::ReplaceMatchSpan>> =
            BTreeMap::new();
        for hit in self.search.hits() {
            let full = self.root.join(&hit.path);
            let live_text = std::fs::canonicalize(&full)
                .ok()
                .and_then(|canon| {
                    let key = kode_core::services::ResourceKey::File(canon);
                    self.registry
                        .document_for_key(&key)
                        .filter(|doc| doc.buffer().is_dirty())
                        .and_then(|doc| doc.buffer().read_text().ok())
                })
                .or_else(|| std::fs::read_to_string(&full).ok());
            let Some(text) = live_text else {
                continue;
            };
            let line_idx = hit.line.saturating_sub(1) as usize;
            let Some(line_start) = text
                .split_inclusive('\n')
                .take(line_idx)
                .map(str::len)
                .reduce(usize::saturating_add)
                .or_else(|| (line_idx == 0).then_some(0))
            else {
                continue;
            };
            let col_start = line_start.saturating_add(hit.column.saturating_sub(1) as usize);
            let end = col_start.saturating_add(hit.matched_text.len());
            if end <= text.len()
                && text.is_char_boundary(col_start)
                && text.is_char_boundary(end)
                && &text[col_start..end] == hit.matched_text.as_str()
            {
                by_file.entry(hit.path.clone()).or_default().push(
                    crate::search_panel::replace::ReplaceMatchSpan {
                        start_byte: col_start,
                        end_byte: end,
                        expected_text: hit.matched_text.clone(),
                    },
                );
            }
        }
        by_file.into_iter().collect()
    }

    /// Executes verified global replace routing dirty buffers through `UndoTree` and reloading
    /// clean open buffers after atomic disk writes.
    pub(crate) fn execute_confirmed_global_replace(
        &mut self,
        snapshots: &[crate::search_panel::replace::ReplaceSnapshot],
        replacement: &str,
    ) -> (
        crate::search_panel::replace::GlobalReplaceReport,
        Vec<std::path::PathBuf>,
    ) {
        self.sync_editor_views();
        let mut reload_queue = Vec::new();
        let mut touched_dirty_docs = Vec::new();
        let report = {
            let undo_history = &mut self.undo_history;
            let editor = &mut self.editor;
            let lsp = &mut self.lsp;
            let mut host = super::search_replace::WorkbenchReplaceHost::new(
                &self.root,
                self.w8.workspace_gen,
                &mut self.registry,
                &mut reload_queue,
                |reg, doc_id, tx| {
                    let is_active = reg.active_document_id() == Some(doc_id);
                    let doc = reg
                        .document_mut(doc_id)
                        .ok_or_else(|| "dirty document unavailable".to_string())?;
                    let deltas =
                        crate::workbench_app::editor::deltas_for_edits(doc.buffer(), tx.edits());
                    let entry = undo_history.entry(doc_id).or_default();
                    entry.apply_external_transaction(doc.buffer_mut(), tx)?;
                    let buffer = doc.buffer();
                    editor.apply_edit_deltas(
                        doc_id,
                        &deltas,
                        buffer.revision().raw(),
                        buffer.source_generation().raw(),
                        buffer.line_count(),
                    );
                    let grammar_generation = editor.grammar_generation();
                    if is_active {
                        let _ = lsp.refresh_stamp(buffer, grammar_generation);
                    } else {
                        lsp.invalidate_document_diagnostics(buffer.id().raw());
                    }
                    touched_dirty_docs.push(doc_id);
                    Ok(())
                },
            );
            crate::search_panel::replace::execute_global_replace(snapshots, replacement, &mut host)
        };
        for doc_id in touched_dirty_docs {
            self.clamp_doc_views_utf8(doc_id);
            self.request_analysis(doc_id);
        }
        let mut reloaded_paths = Vec::new();
        for canon_path in reload_queue {
            if self.reload_clean_open_buffer(&canon_path) {
                reloaded_paths.push(canon_path);
            }
        }
        if report.replaced_matches > 0 {
            self.git_refresh_dirty = true;
        }
        (report, reloaded_paths)
    }

    /// Clamps every view referencing `doc_id` to valid UTF-8 boundaries after bulk edits.
    fn clamp_doc_views_utf8(&mut self, doc_id: kode_core::services::DocumentId) {
        let Some(doc) = self.registry.document(doc_id) else {
            return;
        };
        let buffer = doc.buffer();
        let doc_len = buffer.len();
        for view_id in self.registry.views_for_document(doc_id) {
            if let Some(state) = self.view_states.get_mut(&view_id) {
                state.offset =
                    super::super::util::floor_utf8_boundary(buffer, state.offset.min(doc_len))
                        .unwrap_or(0);
                state.selection_anchor = state.selection_anchor.map(|anchor| {
                    super::super::util::floor_utf8_boundary(buffer, anchor.min(doc_len))
                        .unwrap_or(0)
                });
                state.preferred_col = None;
            }
        }
    }

    /// Reloads an open clean buffer from disk after atomic replacement on the filesystem.
    fn reload_clean_open_buffer(&mut self, canon_path: &Path) -> bool {
        let key = kode_core::services::ResourceKey::File(canon_path.to_path_buf());
        let Some((doc_id, buffer_id)) = self
            .registry
            .document_for_key(&key)
            .filter(|doc| !doc.buffer().is_dirty())
            .map(|doc| (doc.document_id(), doc.buffer().id()))
        else {
            return false;
        };
        let Ok(fresh_buf) = kode_buffer::TextBuffer::open_recovering(canon_path, buffer_id) else {
            return false;
        };
        let is_active = self.registry.active_document_id() == Some(doc_id);
        let Some(doc) = self.registry.document_mut(doc_id) else {
            return false;
        };
        *doc.buffer_mut() = fresh_buf;
        self.undo_history.remove(&doc_id);
        let _ = self.editor.replace_document(doc);
        let grammar_generation = self.editor.grammar_generation();
        if is_active {
            let _ = self.lsp.refresh_stamp(doc.buffer(), grammar_generation);
        } else {
            self.lsp
                .invalidate_document_diagnostics(doc.buffer().id().raw());
        }
        self.clamp_doc_views_utf8(doc_id);
        true
    }
}

/// Builds the initial Explorer tree and global search engine over one workspace root.
pub(super) fn mount_workspace_projections(
    root: &Path,
    expand_root: bool,
) -> Result<(ExplorerController, SearchPanelController), String> {
    let workspace_fs = Arc::new(StdWorkspaceFs::new(root.to_path_buf()));
    let root_label = root
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .filter(|label| !label.is_empty())
        .unwrap_or("workspace");
    let mut workspace = WorkspaceTree::new(root_label, workspace_fs)
        .map_err(|error| format!("workspace tree could not be created: {error}"))?;
    if expand_root {
        workspace
            .expand_dir("")
            .map_err(|error| format!("workspace root could not be projected: {error}"))?;
    }
    let explorer = ExplorerController::mount(workspace.clone())
        .map_err(|error| format!("explorer controller could not be mounted: {error}"))?;
    let engine = GlobalSearchEngine::from_source(workspace.search_source(), 4);
    Ok((explorer, SearchPanelController::mount(engine)))
}

/// Finds the first directory that startup should expand without scanning the full tree.
pub(super) fn first_expandable_directory(explorer: &ExplorerController) -> Option<String> {
    explorer
        .snapshot()
        .rows
        .into_iter()
        .find(|row| row.depth == 1 && row.has_children)
        .map(|row| row.path)
}

/// Recovers poisoned controller locks without discarding the last owned state.
pub(super) fn lock_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
