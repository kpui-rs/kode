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
                let display = path.to_string_lossy().replace('\\', "/");
                let opened = self
                    .registry
                    .open_file(&path, display)
                    .map_err(target_open_error)?;
                self.record_document_disk_stamp(opened.document_id(), &path);
                opened
            }
        };
        let _ = opened;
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
