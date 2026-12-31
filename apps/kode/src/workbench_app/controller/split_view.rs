// @author kongweiguang
#![deny(unsafe_code)]

//! Secondary split-pane view projection keeping `controller/workspace_dialog_state.rs` and `emit/editor.rs` compact.

#[path = "split_view/pane_ops.rs"]
mod pane_ops;
#[path = "split_view/pane_slice.rs"]
pub(crate) mod pane_slice;
#[path = "search_replace_ops.rs"]
mod search_replace_ops;

use std::path::Path;
use std::sync::{Arc, Mutex};

use kode_core::search::GlobalSearchEngine;
use kode_core::services::ViewId;
use kode_core::workspace::{StdWorkspaceFs, WorkspaceTree};
use kpui::prelude::{Px, Size};

pub(crate) use self::pane_slice::PaneViewSlice;
use self::pane_slice::project_pane_view_slice;
use super::KodeWorkbench;
use super::split_groups::{EditorGroupId, SplitAxisKind};
use crate::explorer::ExplorerController;
use crate::search_panel::SearchPanelController;
use crate::workbench_app::model::{EditorLineView, TabView};
use crate::workbench_app::shell_state::DrawerMode;

/// Independent view snapshot rendered for BOTH panes when Split Editor is active.
///
/// Carrying an explicit `primary` slice guarantees that focusing `Secondary` never bleeds
/// `registry.active_view()` lines or path into the `Primary` pane.
#[derive(Clone, Debug)]
pub(crate) struct SecondaryPaneView {
    pub(crate) active_group: EditorGroupId,
    pub(crate) axis: SplitAxisKind,
    pub(crate) ratio: f32,
    pub(crate) primary_view_ids: Vec<ViewId>,
    pub(crate) primary: PaneViewSlice,
    pub(crate) secondary_tabs: Vec<TabView>,
    pub(crate) secondary_active_path: String,
    pub(crate) secondary_lines: Vec<EditorLineView>,
    pub(crate) secondary_total_lines: u64,
    pub(crate) secondary_display_rows: u64,
    pub(crate) secondary_scroll_line: u64,
    pub(crate) secondary_scroll_col: usize,
    pub(crate) secondary_cursor_line: u64,
    pub(crate) secondary_has_doc: bool,
    pub(crate) secondary_error: Option<String>,
    pub(crate) secondary_selection: Option<(u64, u64)>,
    pub(crate) secondary_folding: Option<Arc<kode_editor::FoldingMap>>,
    pub(crate) secondary_doc_rev: u64,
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

    /// Projects independent Primary and Secondary pane snapshots when Split Editor is active.
    #[cfg(test)]
    pub(crate) fn build_secondary_pane_view(
        &self,
        viewport: Size<Px>,
        drawer: DrawerMode,
        diff_toolbar: bool,
        all_tabs: &[TabView],
    ) -> Option<SecondaryPaneView> {
        self.build_secondary_pane_view_with_row_height(
            viewport,
            drawer,
            diff_toolbar,
            self.editor_row_height_px(),
            all_tabs,
        )
    }

    /// Projects split panes using the live font-tier `row_height_px` so both panes fill the viewport.
    pub(crate) fn build_secondary_pane_view_with_row_height(
        &self,
        viewport: Size<Px>,
        drawer: DrawerMode,
        diff_toolbar: bool,
        row_height_px: f32,
        all_tabs: &[TabView],
    ) -> Option<SecondaryPaneView> {
        if !self.w8.split.split_active || self.w8.split.secondary.is_empty() {
            return None;
        }
        let max_lines = self
            .pane_heights
            .editor_visible_lines_with_row_height(
                viewport.height.0,
                drawer,
                diff_toolbar,
                row_height_px,
            )
            .max(1);
        let primary_view_ids = self.w8.split.primary.tab_order.clone();
        let primary = project_pane_view_slice(
            self,
            &primary_view_ids,
            self.w8.split.primary.active_view,
            all_tabs,
            max_lines,
            120,
        );
        let secondary = project_pane_view_slice(
            self,
            &self.w8.split.secondary.tab_order,
            self.w8.split.secondary.active_view,
            all_tabs,
            max_lines,
            120,
        );
        Some(SecondaryPaneView {
            active_group: self.w8.split.active_group,
            axis: SplitAxisKind::from_dock_axis(self.w8.split.axis_dock()),
            ratio: self.w8.split.ratio(),
            primary_view_ids,
            primary,
            secondary_tabs: secondary.tabs,
            secondary_active_path: secondary.active_path,
            secondary_lines: secondary.lines,
            secondary_total_lines: secondary.total_lines,
            secondary_display_rows: secondary.display_rows,
            secondary_scroll_line: secondary.scroll_line,
            secondary_scroll_col: secondary.scroll_col,
            secondary_cursor_line: secondary.cursor_line,
            secondary_has_doc: secondary.has_doc,
            secondary_error: secondary.error,
            secondary_selection: secondary.selection,
            secondary_folding: secondary.folding,
            secondary_doc_rev: secondary.doc_rev,
        })
    }

    /// Rebinds open document paths inside `DocumentRegistry` after rename/cut-paste/drag moves.
    ///
    /// Matches by canonical key when available and falls back to normalized `display_path`
    /// (including descendants of moved folders, case-folded on Windows) because `old_path` no
    /// longer exists on disk after the filesystem rename completes. Single-owned document buffers,
    /// dirty state, undo history, and all split-pane view cursors/scrolls stay intact.
    pub(crate) fn apply_path_rewrites(&mut self, rewrites: &[crate::explorer::ops::PathRewrite]) {
        let root_norm = kode_core::strip_verbatim_prefix(&self.root.to_string_lossy())
            .replace('\\', "/");
        let root_trim = root_norm.trim_end_matches('/');
        let norm_rel = |raw: &str| -> String {
            strip_root_prefix(raw, root_trim)
        };
        let mut rebound = false;
        for rw in rewrites {
            let old_norm = norm_rel(&rw.old_path);
            let new_norm = norm_rel(&rw.new_path);
            if old_norm.is_empty() || new_norm.is_empty() {
                continue;
            }
            let old_prefix = format!("{old_norm}/");
            let old_abs = self.root.join(&old_norm);
            let matches: Vec<(kode_core::services::ResourceId, std::path::PathBuf, String)> = self
                .registry
                .documents()
                .filter_map(|doc| {
                    let display_norm = norm_rel(doc.display_path());
                    let is_exact = doc.resource_key()
                        == &kode_core::services::ResourceKey::File(old_abs.clone())
                        || paths_equal_platform(&display_norm, &old_norm);
                    if is_exact {
                        return Some((
                            doc.resource_id(),
                            self.root.join(&new_norm),
                            new_norm.clone(),
                        ));
                    }
                    strip_dir_prefix_platform(&display_norm, &old_prefix).map(|suffix| {
                        let new_display = format!("{new_norm}/{suffix}");
                        (
                            doc.resource_id(),
                            self.root.join(&new_display),
                            new_display,
                        )
                    })
                })
                .collect();
            for (res_id, new_abs, new_display) in matches {
                if self
                    .registry
                    .rebind_file_path(res_id, &new_abs, new_display)
                    .is_ok()
                {
                    rebound = true;
                }
            }
        }
        if rebound {
            self.bump_tabs_gen();
            self.git_refresh_dirty = true;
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

    /// Executes verified global replace using a literal replacement string.
    #[cfg(test)]
    pub(crate) fn execute_confirmed_global_replace(
        &mut self,
        snapshots: &[crate::search_panel::replace::ReplaceSnapshot],
        replacement: &str,
    ) -> (
        crate::search_panel::replace::GlobalReplaceReport,
        Vec<std::path::PathBuf>,
    ) {
        let template = crate::search_panel::replace::ReplacementTemplate::literal(replacement);
        self.execute_confirmed_global_replace_with_template(snapshots, &template)
    }

    /// Executes verified global replace with `template`, routing dirty buffers through `UndoTree`
    /// and reloading clean open buffers after atomic disk writes.
    pub(crate) fn execute_confirmed_global_replace_with_template(
        &mut self,
        snapshots: &[crate::search_panel::replace::ReplaceSnapshot],
        template: &crate::search_panel::replace::ReplacementTemplate,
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
            crate::search_panel::replace::execute_global_replace_with_template(
                snapshots, template, &mut host,
            )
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
    pub(in crate::workbench_app::controller) fn clamp_doc_views_utf8(&mut self, doc_id: kode_core::services::DocumentId) {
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
    let overlay = crate::search_panel::dirty_overlay::DirtyOverlayHandle::new();
    let source = Arc::new(
        crate::search_panel::dirty_overlay::DirtyOverlaySearchSource::new(
            workspace.search_source(),
            overlay.clone(),
            Some(root.to_path_buf()),
        ),
    );
    let engine = GlobalSearchEngine::from_source(source, 4);
    let mut search = SearchPanelController::mount(engine);
    search.set_dirty_overlay(overlay);
    Ok((explorer, search))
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

/// Strips a verbatim prefix and workspace root prefix (case-folded on Windows).
fn strip_root_prefix(raw: &str, root_trim: &str) -> String {
    let cleaned = kode_core::strip_verbatim_prefix(raw).replace('\\', "/");
    let trimmed = cleaned.trim().trim_start_matches("./").trim_matches('/');
    match strip_dir_prefix_platform(trimmed, root_trim) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => rest.trim_matches('/').to_owned(),
        _ => trimmed.to_owned(),
    }
}

/// Compares normalized relative paths using platform case semantics.
fn paths_equal_platform(left: &str, right: &str) -> bool {
    if cfg!(windows) { left.eq_ignore_ascii_case(right) } else { left == right }
}

/// Strips a prefix using platform case semantics without splitting UTF-8 char boundaries.
fn strip_dir_prefix_platform<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    if cfg!(windows) {
        path.get(..prefix.len()).filter(|h| h.eq_ignore_ascii_case(prefix)).map(|_| &path[prefix.len()..])
    } else {
        path.strip_prefix(prefix)
    }
}

#[cfg(test)]
#[path = "split_view/tests.rs"]
mod tests;
