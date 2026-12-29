// @author kongweiguang
#![deny(unsafe_code)]

//! Workbench identity and non-blocking LSP interaction dispatch.

use super::KodeWorkbench;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::lsp::real_ops::async_aux::{AsyncAux, AuxRequest};
use crate::workbench_app::lsp::real_ops::async_navigation::{
    AsyncNavigation, InteractionContext, InteractionFence, NavigationKind,
};
use kode_core::i18n::ArgValue;

/// Preserves OS error detail while localizing the surrounding navigation notice.
fn target_open_error(error: impl std::fmt::Display) -> String {
    let detail = error.to_string();
    tr_args(
        "dialog-lsp-open-failed",
        &[("detail", ArgValue::Str(&detail))],
    )
}

impl KodeWorkbench {
    /// Starts one interaction after synchronizing a newly opened active document.
    #[allow(
        clippy::too_many_arguments,
        reason = "The slot and captured editor identity are independent"
    )]
    pub(crate) fn start_lsp_interaction(
        &mut self,
        slots: &mut AsyncNavigation,
        offset: u64,
        hover_gen: u64,
        anchor: Option<(i32, i32)>,
        kind: Option<NavigationKind>,
    ) -> Result<InteractionFence, String> {
        if !self.lsp.has_opened_active_doc() || self.lsp_interaction_context().is_none() {
            self.sync_active_doc_to_lsp();
        }
        let view = self
            .active_view_id()
            .ok_or_else(|| tr("dialog-lsp-no-document"))?;
        self.lsp.start_interaction(
            slots,
            self.workspace_gen(),
            view.raw(),
            offset,
            hover_gen,
            anchor,
            kind,
        )
    }

    /// Captures the origin using byte columns, matching the editor's file-open contract.
    pub(crate) fn lsp_origin_at_offset(&self, offset: u64) -> Option<kode_lsp::NavLocation> {
        let tab = self.active_tab()?;
        let end = offset.min(tab.buffer().len());
        let prefix = tab
            .buffer()
            .read_range(kode_buffer::ByteOffset(0), kode_buffer::ByteOffset(end))
            .ok()?;
        let line = prefix.iter().filter(|&&b| b == b'\n').count() as u64 + 1;
        let start = prefix
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        Some(kode_lsp::NavLocation {
            path: self.active_display_path()?,
            line,
            col: (prefix.len() - start) as u64 + 1,
        })
    }

    /// Opens an LSP-selected local file, including dependency sources outside the workspace.
    pub(crate) fn open_lsp_location(
        &mut self,
        target: &kode_lsp::NavLocation,
    ) -> Result<(), String> {
        let path =
            std::fs::canonicalize(self.root.join(&target.path)).map_err(target_open_error)?;
        if !path.is_file() {
            return Err(tr("dialog-lsp-not-file"));
        }
        if path.starts_with(&self.root) {
            return self
                .open_file_at(&target.path, target.line, target.col)
                .map(|_| ())
                .map_err(target_open_error);
        }
        let opened = match self
            .registry
            .focus_existing_file(&path)
            .map_err(target_open_error)?
        {
            Some(existing) => existing,
            None => {
                let display = kode_core::format_display_path(&path).replace('\\', "/");
                let opened = self
                    .registry
                    .open_file(&path, display)
                    .map_err(target_open_error)?;
                self.record_document_disk_stamp(opened.document_id(), &path);
                opened
            }
        };
        let document_id = opened.document_id();
        self.sync_split_after_view_change();
        self.ensure_external_read_only(document_id, &path)?;
        self.refresh_active_document().map_err(target_open_error)?;
        self.sync_cursor_from_active_view();
        let offset = self.active_tab().map_or(0, |tab| {
            let buffer = tab.buffer();
            let line = target
                .line
                .saturating_sub(1)
                .min(buffer.line_count().saturating_sub(1));
            let start = buffer
                .line_to_offset(line)
                .unwrap_or(kode_buffer::ByteOffset::ZERO)
                .0;
            let end = buffer
                .line_to_offset(line.saturating_add(1))
                .map_or(buffer.len(), |o| o.0);
            start.saturating_add(target.col.saturating_sub(1).min(end.saturating_sub(start)))
        });
        self.clear_active_selection();
        self.set_active_cursor_offset(offset);
        Ok(())
    }

    /// Reopens an external target under the live read-only buffer policy.
    fn ensure_external_read_only(
        &mut self,
        document_id: kode_core::services::DocumentId,
        path: &std::path::Path,
    ) -> Result<(), String> {
        let buffer_id = kode_buffer::DocumentId::new(document_id.raw());
        let read_only = kode_buffer::TextBuffer::open_with_consistency_policy(
            path,
            buffer_id,
            Some(kode_buffer::SourceConsistencyPolicy::LiveReadOnly),
        )
        .map_err(target_open_error)?;
        let Some(document) = self.registry.document_mut(document_id) else {
            return Err(target_open_error("document registry entry is missing"));
        };
        *document.buffer_mut() = read_only;
        Ok(())
    }

    /// Restores the active view's vertical scroll line after history navigation.
    pub(crate) fn restore_lsp_scroll_line(&mut self, line: u64) {
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let max_scroll = self.active_display_row_count().saturating_sub(1);
        let mut state = self.active_view_state();
        state.scroll_line = line.min(max_scroll);
        state.scroll_sub_line_px = 0.0;
        self.view_states.insert(view_id, state);
    }

    /// Dispatches a non-navigation feature without retaining the controller on its worker.
    pub(crate) fn start_lsp_aux(
        &mut self,
        slots: &mut AsyncAux,
        hover_gen: u64,
        request: AuxRequest,
    ) -> Result<(), String> {
        if !self.lsp.has_opened_active_doc() || self.lsp_interaction_context().is_none() {
            self.sync_active_doc_to_lsp();
        }
        let view = self
            .active_view_id()
            .ok_or_else(|| tr("dialog-lsp-no-document"))?;
        self.lsp.start_aux(
            slots,
            self.workspace_gen(),
            view.raw(),
            self.active_view_state().offset,
            hover_gen,
            request,
        )
    }

    /// Reads the live view and buffer identity without trusting a previously active LSP stamp.
    pub(crate) fn lsp_interaction_context(&self) -> Option<InteractionContext> {
        let (view, rev) = self.active_document_identity()?;
        let doc_id = self.active_tab()?.buffer().id().raw();
        self.lsp
            .interaction_context(self.workspace_gen(), view.raw(), doc_id, rev)
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use kode_buffer::SourceConsistencyPolicy;
    use kode_lsp::NavLocation;

    use super::KodeWorkbench;

    static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

    /// Creates a canonical temporary workspace plus one external sibling file.
    fn workspace() -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!(
            "kode-lsp-nav-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let ws = base.join("ws");
        let ext = base.join("ext");
        std::fs::create_dir_all(&ws).unwrap_or_else(|e| panic!("ws: {e}"));
        std::fs::create_dir_all(&ext).unwrap_or_else(|e| panic!("ext: {e}"));
        (
            std::fs::canonicalize(&ws).unwrap_or_else(|e| panic!("canon ws: {e}")),
            std::fs::canonicalize(&ext).unwrap_or_else(|e| panic!("canon ext: {e}")),
        )
    }

    /// Workspace UTF-8 targets land on the exact byte offset after multibyte characters.
    #[test]
    fn workspace_location_uses_utf8_byte_columns() {
        let (root, ext) = workspace();
        std::fs::write(root.join("u.rs"), "let s = \"你好\";\nlet t = 1;\n")
            .unwrap_or_else(|e| panic!("write: {e}"));
        let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("new: {e}"));
        controller
            .open_lsp_location(&NavLocation::new("u.rs", 1, 16))
            .unwrap_or_else(|e| panic!("open: {e}"));
        assert_eq!(controller.active_view_state().offset, 15);
        drop(controller);
        let _ = std::fs::remove_dir_all(root.parent().unwrap_or(Path::new(".")));
        let _ = ext;
    }

    /// Out-of-workspace targets open read-only and keep their full path visible.
    #[test]
    fn external_location_opens_read_only() {
        let (root, ext) = workspace();
        let external = ext.join("dep.rs");
        std::fs::write(&external, "fn external() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
        let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("new: {e}"));
        let path = external.to_string_lossy().replace('\\', "/");
        controller
            .open_lsp_location(&NavLocation::new(path, 1, 4))
            .unwrap_or_else(|e| panic!("external open: {e}"));
        let tab = controller.active_tab().unwrap_or_else(|| panic!("tab"));
        assert_eq!(
            tab.buffer().metadata().source_policy(),
            SourceConsistencyPolicy::LiveReadOnly
        );
        assert!(
            controller
                .active_display_path()
                .is_some_and(|display| display.ends_with("dep.rs"))
        );
        assert_eq!(controller.active_view_state().offset, 3);
        drop(controller);
        let _ = std::fs::remove_dir_all(root.parent().unwrap_or(Path::new(".")));
    }

    /// Deleted targets fail with a localized error instead of opening a blank tab.
    #[test]
    fn deleted_target_returns_error() {
        let (root, _ext) = workspace();
        let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("new: {e}"));
        let error = controller.open_lsp_location(&NavLocation::new("gone.rs", 1, 1));
        assert!(error.is_err());
        drop(controller);
        let _ = std::fs::remove_dir_all(root.parent().unwrap_or(Path::new(".")));
    }
}
