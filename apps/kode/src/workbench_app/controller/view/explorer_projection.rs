// @author kongweiguang
#![deny(unsafe_code)]

//! The shared, unwindowed Explorer projection used by rendering and input.

use super::super::KodeWorkbench;
use crate::explorer::ExplorerRow;
use crate::workbench_app::emit::project::explorer::view_options::{
    ExplorerViewOptions, apply_explorer_view_options,
};

impl KodeWorkbench {
    /// Returns the active Explorer view options (`sort_mode`, `show_dotfiles`).
    #[cfg(test)]
    pub(crate) const fn explorer_view_options(&self) -> ExplorerViewOptions {
        self.explorer_view_options
    }

    /// Applies full Explorer view options hydrated from persisted settings.
    pub(crate) fn set_explorer_view_options(&mut self, options: ExplorerViewOptions) {
        self.explorer_view_options = options;
    }

    /// Sets Explorer sibling sort order explicitly (`Name` or `Type`).
    pub(crate) fn set_explorer_sort_mode(
        &mut self,
        sort_mode: crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode,
    ) -> ExplorerViewOptions {
        self.explorer_view_options.sort_mode = sort_mode;
        self.explorer_view_options
    }

    /// Toggles Explorer sibling sort order between `Name` and `Type` on the authoritative controller.
    pub(crate) fn toggle_explorer_sort_mode(&mut self) -> ExplorerViewOptions {
        self.explorer_view_options.sort_mode = self.explorer_view_options.sort_mode.toggled();
        self.explorer_view_options
    }

    /// Toggles whether Explorer keeps directories grouped above files.
    pub(crate) fn toggle_explorer_folders_first(&mut self) -> ExplorerViewOptions {
        self.explorer_view_options.folders_first = !self.explorer_view_options.folders_first;
        self.explorer_view_options
    }

    /// Toggles Explorer dotfile visibility on the authoritative controller.
    pub(crate) fn toggle_explorer_dotfiles(&mut self) -> ExplorerViewOptions {
        self.explorer_view_options.show_dotfiles = !self.explorer_view_options.show_dotfiles;
        self.explorer_view_options
    }

    /// Selects an Explorer row without expanding it or changing editor state.
    pub(crate) fn select_explorer_path(&mut self, path: String) {
        self.explorer.select_path(Some(path));
    }

    /// Navigates against the complete filtered projection, never a viewport slice.
    pub(crate) fn navigate_explorer(
        &mut self,
        filter: &str,
        key: crate::explorer::ExplorerKey,
    ) -> Result<crate::explorer::ExplorerKeyOutcome, String> {
        let rows = self.explorer_projected_rows(filter);
        crate::explorer::handle_explorer_key(&mut self.explorer, &rows, key)
            .map_err(|error| error.to_string())
    }

    /// Resolves a renamed path only after the workspace has registered the destination identity.
    pub(crate) fn resolve_explorer_anchor(
        &self,
        anchor: &crate::explorer::scroll_anchor::ExplorerScrollAnchor,
        rows: &[ExplorerRow],
        visible: usize,
    ) -> (usize, f32) {
        if let Some(path) = self
            .explorer
            .renamed_path_since(&anchor.anchor_path, anchor.projection_gen)
            && self.explorer.contains_path(&path)
        {
            let mut renamed = anchor.clone();
            renamed.anchor_key = None;
            renamed.anchor_path = path;
            return renamed.resolve(rows, true, crate::theme::metrics::TREE_ROW, visible);
        }
        anchor.resolve(
            rows,
            self.explorer_path_is_live(&anchor.anchor_path),
            crate::theme::metrics::TREE_ROW,
            visible,
        )
    }

    /// Exposes the tree revision used to fence rename history for a captured viewport.
    pub(crate) fn explorer_projection_generation(&self) -> u64 {
        self.explorer.index_gen()
    }

    /// Records application-initiated path rewrites before asynchronous refresh publishes rows.
    ///
    /// Also rebinds Explorer selection paths and marks Git badges dirty so moved/renamed items
    /// (single or multi-select) remain highlighted and trigger a fresh Git status scan.
    pub(crate) fn note_explorer_renames(&mut self, rewrites: &[crate::explorer::ops::PathRewrite]) {
        let pairs: Vec<(String, String)> = rewrites
            .iter()
            .map(|rw| (rw.old_path.clone(), rw.new_path.clone()))
            .collect();
        for rewrite in rewrites {
            self.explorer
                .note_path_rename(&rewrite.old_path, &rewrite.new_path);
        }
        if !pairs.is_empty() {
            self.explorer.rebind_selection_paths(&pairs);
            self.git_refresh_dirty = true;
        }
    }

    /// Returns whether a hidden Explorer path still belongs to the registered workspace tree.
    pub(crate) fn explorer_path_is_live(&self, path: &str) -> bool {
        self.explorer.contains_path(path)
    }

    /// Returns cumulative Explorer projection cache `(hits, rebuilds)` for steady-state tests.
    #[cfg(test)]
    pub(crate) fn explorer_cache_stats(&self) -> (u64, u64) {
        self.explorer_cache.borrow().stats()
    }

    /// Borrows the cached full projection so steady-state view slicing stays viewport-bounded.
    pub(crate) fn with_explorer_projected_rows<R>(
        &self,
        filter: &str,
        consume: impl FnOnce(&[ExplorerRow]) -> R,
    ) -> R {
        if !self.explorer.is_mounted() {
            return consume(&[]);
        }
        let view_options = self.explorer_view_options;
        let key = super::ExplorerProjectionKey {
            workspace_gen: self.workspace_gen(),
            index_gen: self.explorer.index_gen(),
            git_gen: self.git.git_gen(),
            multi_git_rev: self.git_multi.status_rev(),
            diag_gen: self.lsp.diagnostics_count() as u64,
            dirty_set_rev: 0,
            filter_rev: 0,
            compact_folders: true,
            sort_mode: view_options.sort_mode,
            show_dotfiles: view_options.show_dotfiles,
            folders_first: view_options.folders_first,
        };
        let mut cache = self.explorer_cache.borrow_mut();
        let rows = cache.get_or_rebuild(key, filter, || {
            let mut rows = self.explorer.snapshot().rows;
            let multi_statuses = self.git_multi.aggregated_explorer_statuses();
            let active_prefix = self.git_multi.active_repo_prefix();
            for row in &mut rows {
                let row_norm = row.path.replace('\\', "/");
                let active_rel = active_prefix.as_deref().and_then(|prefix| {
                    if prefix.is_empty() {
                        Some(row_norm.as_str())
                    } else {
                        row_norm
                            .strip_prefix(prefix)
                            .and_then(|rest| rest.strip_prefix('/'))
                    }
                });
                let status = active_rel
                    .and_then(|rel| self.git.status_for(rel))
                    .or_else(|| multi_statuses.get(&row_norm).copied())
                    .or_else(|| {
                        if active_prefix.is_none() {
                            self.git.status_for(&row_norm)
                        } else {
                            None
                        }
                    });
                if let Some(status) = status {
                    row.status = status;
                    row.badge = status.badge_text();
                }
            }
            crate::explorer::propagate_dirty_status(&mut rows);
            for (idx, (display_name, abs_path)) in
                self.secondary_workspace_roots().into_iter().enumerate()
            {
                let raw_key = (1_u64 << 60).saturating_add(idx as u64 + 1);
                if let Some(key) = kpui::prelude::RowKey::new(raw_key) {
                    rows.push(ExplorerRow {
                        key,
                        path: abs_path,
                        label: display_name,
                        depth: 0,
                        expanded: false,
                        has_children: true,
                        status: kode_core::workspace::GitFileStatus::Clean,
                        badge: None,
                        selected: false,
                        dirty_descendant: false,
                    });
                }
            }
            let idx_paths = if filter.trim().is_empty() {
                Vec::new()
            } else {
                self.explorer.index_paths_with_root(self.workspace_root_path(), 4096)
            };
            project_rows_with_options(&rows, filter, true, &idx_paths, view_options)
        });
        consume(rows)
    }

    /// Copies the full projection only for operations that need to mutate the controller.
    pub(crate) fn explorer_projected_rows(&self, filter: &str) -> Vec<ExplorerRow> {
        self.with_explorer_projected_rows(filter, <[ExplorerRow]>::to_vec)
    }
}

/// Keeps filter ancestors before compaction so compact rows retain registered tree identities.
#[cfg(test)]
pub(crate) fn project_rows(rows: &[ExplorerRow], filter: &str, compact: bool) -> Vec<ExplorerRow> {
    project_rows_with_options(rows, filter, compact, &[], ExplorerViewOptions::default())
}

/// Projects Explorer rows with filter, pre-compaction view options, and optional folder compaction.
///
/// Dotfile filtering and sibling type sorting run BEFORE compaction and viewport slicing so
/// dot-directories scrolled above the viewport never leak children and `explorer_total_rows`,
/// scrollbar geometry, keyboard navigation, and click hit-testing share one source of truth.
fn project_rows_with_options(
    rows: &[ExplorerRow],
    filter: &str,
    compact: bool,
    index_paths: &[String],
    view_options: ExplorerViewOptions,
) -> Vec<ExplorerRow> {
    let filtered = if filter.trim().is_empty() {
        rows.to_vec()
    } else if !index_paths.is_empty() {
        crate::explorer::filter::filter_explorer_rows_with_index(
            rows,
            &kode_core::workspace::FilesExcludeMatcher::new(),
            filter,
            index_paths,
        )
    } else {
        crate::explorer::filter::filter_explorer_rows(
            rows,
            &kode_core::workspace::FilesExcludeMatcher::new(),
            filter,
        )
    };
    let ordered = apply_explorer_view_options(&filtered, view_options);
    if compact {
        crate::explorer::compact_tree_rows(&ordered)
    } else {
        ordered
    }
}

#[cfg(test)]
mod tests;
