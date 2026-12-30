// @author kongweiguang
#![deny(unsafe_code)]

//! Coalesced LSP source-shadow splicing and flush boundaries before requests.

use std::time::Instant;

use kode_lsp::DocumentId as LspDocId;

use super::super::LspIntegration;
use super::infer_language_id;

impl LspIntegration {
    /// Splices one edit into the tracked LSP source shadow without reading the buffer.
    pub(crate) fn record_incremental_edit(
        &mut self,
        document_id_raw: u64,
        old_start: u64,
        old_end: u64,
        replacement: &str,
    ) {
        let Some(doc) = self.tracked.get_mut(&LspDocId::new(document_id_raw)) else {
            return;
        };
        let (Ok(start), Ok(end)) = (usize::try_from(old_start), usize::try_from(old_end)) else {
            doc.source.clear();
            doc.opened_on_server = false;
            return;
        };
        if start > end
            || end > doc.source.len()
            || !doc.source.is_char_boundary(start)
            || !doc.source.is_char_boundary(end)
        {
            doc.source.clear();
            doc.opened_on_server = false;
            return;
        }
        doc.source.replace_range(start..end, replacement);
    }

    /// Flushes any pending coalesced sync to the latest tracked revision before an LSP request.
    pub(crate) fn flush_pending_sync(&mut self) -> Result<(), String> {
        let Some(document_id) = self.pending_sync.take() else {
            return Ok(());
        };
        self.sync_coalescer.clear();
        if let Some(len) = self.tracked.get(&document_id).map(|d| d.source.len() as u64) {
            self.refresh_builtin_json_diagnostics(document_id, len);
        }
        if !self.initialized {
            return Ok(());
        }
        if self.session.sync_kind() == kode_lsp::TextDocumentSyncKind::None {
            return Ok(());
        }
        let Some(doc) = self.tracked.get(&document_id) else {
            return Ok(());
        };
        if !doc.opened_on_server && doc.source.is_empty() {
            return Ok(());
        }
        let stamp = doc.stamp;
        let uri = doc.uri.clone();
        let path = doc.path.clone();
        let version = doc.version;
        let source = doc.source.clone();
        let prev_synced = doc.last_synced_source.clone();
        let was_open = doc.opened_on_server;
        let mut opened_on_server = was_open;
        let mut synced = false;
        if !was_open {
            let params = kode_lsp::DidOpenParams {
                uri,
                language_id: infer_language_id(&path).to_owned(),
                version,
                text: source.clone(),
            };
            if self.session.did_open(stamp, params).is_ok() {
                opened_on_server = true;
                synced = true;
            }
        } else {
            synced = super::incremental::send_did_change_for_sync_kind(
                &self.session,
                stamp,
                uri,
                version,
                Some(prev_synced.as_str()),
                &source,
            );
        }
        if let Some(doc) = self.tracked.get_mut(&document_id) {
            doc.opened_on_server = opened_on_server;
            if synced {
                doc.last_synced_source = source;
            }
        }
        if self.is_external_running() && opened_on_server {
            self.schedule_intel_fetch();
        }
        Ok(())
    }

    /// Flushes a pending sync once the `100ms` coalescing window has elapsed.
    pub(crate) fn poll_coalesced_sync(&mut self, now: Instant) -> bool {
        if self.pending_sync.is_none() {
            return false;
        }
        if self.sync_coalescer.poll_flush(now).is_none() {
            return false;
        }
        let _ = self.flush_pending_sync();
        true
    }
}
