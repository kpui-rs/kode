// @author kongweiguang
#![deny(unsafe_code)]

//! Thin controller facade delegating live LSP feature queries and safe cross-file renames.

#[path = "lsp_rename.rs"]
pub(crate) mod lsp_rename;

use std::collections::BTreeMap;

use kode_lsp::{InlayHintItem, LspDocumentSymbol};

use super::super::KodeWorkbench;
#[cfg(test)]
pub(crate) use self::lsp_rename::RenamePreviewSummary;
pub(crate) use self::lsp_rename::PrepareRenameSnapshot;
use crate::workbench_app::lsp::real_ops::PendingRenamePlan;

impl KodeWorkbench {
    /// Returns true when an external stdio language server is initialized and running.
    #[must_use]
    pub(crate) fn lsp_is_running(&self) -> bool {
        self.lsp.is_external_running()
    }

    /// Re-synchronizes the active open tab onto a freshly attached external LSP server.
    pub(crate) fn sync_active_doc_to_lsp(&mut self) {
        let Some(document_id) = self.registry.active_document_id() else {
            return;
        };
        let Some(tab) = self.registry.document(document_id) else {
            return;
        };
        let grammar_gen = self.editor.grammar_generation();
        let _ = self.lsp.refresh_stamp(tab.buffer(), grammar_gen);
    }

    /// Injects a queued background intel batch in unit tests.
    #[cfg(test)]
    pub(crate) fn set_pending_intel_for_test(
        &mut self,
        rx: std::sync::mpsc::Receiver<crate::workbench_app::lsp::intel_worker::IntelBatch>,
    ) {
        self.lsp.set_pending_intel_for_test(rx);
    }

    /// Attaches an in-process mock LSP transport and marks it running for integration tests.
    #[cfg(test)]
    pub(crate) fn attach_mock_lsp_for_test(
        &mut self,
        server_name: &str,
        transport: std::sync::Arc<dyn kode_lsp::LspTransport>,
        root_uri: Option<&str>,
    ) -> Result<(), String> {
        self.lsp
            .attach_and_initialize(server_name, transport, root_uri)?;
        self.lsp.mark_test_transport_running();
        Ok(())
    }

    /// Drains any background inlay-hint and document-symbol batch without blocking the UI.
    pub(crate) fn poll_lsp_intel(
        &mut self,
    ) -> Option<(u64, Vec<InlayHintItem>, Vec<LspDocumentSymbol>)> {
        let batch = self.lsp.poll_intel_batch()?;
        Some((batch.rev, batch.hints, batch.symbols))
    }

    /// Applies an explicitly confirmed multi-file rename plan safely across open and closed files.
    ///
    /// Both active and background open tabs are updated through `DocumentRegistry` + `UndoTree`
    /// provisional transactions; closed files verify disk fingerprints before atomic replacement.
    pub(crate) fn lsp_apply_pending_rename(
        &mut self,
        plan: &PendingRenamePlan,
    ) -> Result<usize, String> {
        lsp_rename::apply_pending_rename_safe(self, plan, &BTreeMap::new())
    }

    /// Summarizes affected open buffers and closed disk files for the rename confirmation preview.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn lsp_rename_preview_summary(
        &self,
        plan: &PendingRenamePlan,
    ) -> RenamePreviewSummary {
        lsp_rename::summarize_plan(self, plan)
    }

    /// Validates that the active cursor sits on a renameable identifier before opening preview.
    pub(crate) fn lsp_prepare_rename_snapshot(&self) -> Result<PrepareRenameSnapshot, String> {
        let (path, line, col) = self
            .active_nav_location()
            .ok_or_else(|| "no active document for rename".to_owned())?;
        if let Some(tab) = self.active_tab()
            && tab.buffer().metadata().source_policy()
                == kode_buffer::SourceConsistencyPolicy::LiveReadOnly
        {
            return Err("cannot rename symbol in a read-only file".to_owned());
        }
        let symbol = self
            .active_word_at_cursor()
            .ok_or_else(|| "place the cursor on a symbol to rename".to_owned())?;
        Ok(PrepareRenameSnapshot {
            symbol,
            line,
            col,
            path,
        })
    }

    /// Extracts the identifier word currently under the active editor cursor.
    pub(crate) fn active_word_at_cursor(&self) -> Option<String> {
        let (source, _) = self.active_document_snapshot()?;
        let (_, line, col) = self.active_nav_location()?;
        let line_text = source.lines().nth(line.saturating_sub(1) as usize)?;
        let byte = line_text
            .char_indices()
            .nth(col.saturating_sub(1) as usize)
            .map_or(line_text.len(), |(i, _)| i);
        let is_ident = |c: char| c.is_alphanumeric() || c == '_';
        let start = line_text[..byte]
            .rfind(|c: char| !is_ident(c))
            .map_or(0, |i| i + line_text[i..].chars().next().map_or(1, char::len_utf8));
        let end = line_text[byte..]
            .find(|c: char| !is_ident(c))
            .map_or(line_text.len(), |rel| byte + rel);
        let word = line_text[start..end].trim();
        (!word.is_empty()).then(|| word.to_owned())
    }
}

#[cfg(test)]
#[path = "w16_hover_tests.rs"]
mod w16_hover_tests;
