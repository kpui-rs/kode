// @author kongweiguang
#![deny(unsafe_code)]

//! The shared, unwindowed Explorer projection used by rendering and input.

use super::super::KodeWorkbench;
use crate::explorer::ExplorerRow;

impl KodeWorkbench {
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
    pub(crate) fn note_explorer_renames(&mut self, rewrites: &[crate::explorer::ops::PathRewrite]) {
        for rewrite in rewrites {
            self.explorer
                .note_path_rename(&rewrite.old_path, &rewrite.new_path);
        }
    }

    /// Returns whether a hidden Explorer path still belongs to the registered workspace tree.
    pub(crate) fn explorer_path_is_live(&self, path: &str) -> bool {
        self.explorer.contains_path(path)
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
        let key = super::ExplorerProjectionKey {
            workspace_gen: self.workspace_gen(),
            index_gen: self.explorer.index_gen(),
            git_gen: self.git.git_gen(),
            diag_gen: self.lsp.diagnostics_count() as u64,
            dirty_set_rev: 0,
            filter_rev: 0,
            compact_folders: true,
        };
        let mut cache = self.explorer_cache.borrow_mut();
        let rows = cache.get_or_rebuild(key, filter, || {
            let mut rows = self.explorer.snapshot().rows;
            for row in &mut rows {
                if let Some(status) = self.git.status_for(&row.path) {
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
            project_rows_with_index(&rows, filter, true, &idx_paths)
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
    project_rows_with_index(rows, filter, compact, &[])
}

/// Projects Explorer rows with optional workspace index paths to reveal collapsed matches.
fn project_rows_with_index(
    rows: &[ExplorerRow],
    filter: &str,
    compact: bool,
    index_paths: &[String],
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
    if compact {
        crate::explorer::compact_tree_rows(&filtered)
    } else {
        filtered
    }
}

#[cfg(test)]
mod tests;
