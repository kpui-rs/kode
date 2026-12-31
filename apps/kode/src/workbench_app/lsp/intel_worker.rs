// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking background inlay-hint and document-symbol polling plus crate-root discovery.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kode_lsp::{
    CancellationToken, InlayHintItem, LspDocumentSymbol, LspFeatureClient, Utf8Position, Utf8Range,
};

use super::LspIntegration;

const LIVE_INDEX_QUERY_TIMEOUT: Duration = Duration::from_millis(2_000);
const INTEL_POLL_ATTEMPTS: usize = 12;
const INTEL_POLL_INTERVAL: Duration = Duration::from_millis(450);
/// Bounded capacity for background inlay-hint and document-symbol batches.
const INTEL_CHANNEL_CAP: usize = 64;

/// Decoded background inlay-hint and document-symbol batch tied to one document revision.
#[derive(Clone, Debug, Default)]
pub(crate) struct IntelBatch {
    pub(crate) rev: u64,
    pub(crate) hints: Vec<InlayHintItem>,
    pub(crate) symbols: Vec<LspDocumentSymbol>,
}

impl LspIntegration {
    /// Schedules a non-blocking background fetch for inlay hints and document symbols.
    pub(crate) fn schedule_intel_fetch(&mut self) {
        if !self.is_external_running() {
            return;
        }
        let _ = self.flush_pending_sync();
        let Some(doc) = self.active_doc_snapshot() else {
            return;
        };
        let key = (doc.stamp().document_id.raw(), doc.stamp().revision);
        if self.intel_requested_for == Some(key) {
            return;
        }
        let Ok(range) = full_document_range(doc.text()) else {
            return;
        };
        self.intel_requested_for = Some(key);
        let client = LspFeatureClient::new(Arc::clone(&self.session), LIVE_INDEX_QUERY_TIMEOUT);
        let wake = self.wake.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(INTEL_CHANNEL_CAP);
        self.pending_intel = Some(rx);
        let _ = std::thread::Builder::new()
            .name("kode-lsp-intel".to_owned())
            .spawn(move || {
                let mut hints = Vec::new();
                let mut symbols = Vec::new();
                for _ in 0..INTEL_POLL_ATTEMPTS {
                    if hints.is_empty()
                        && let Ok(mut req) =
                            client.inlay_hints(&doc, range.clone(), CancellationToken::default())
                        && let Ok(res) = req.recv_timeout(LIVE_INDEX_QUERY_TIMEOUT)
                        && let Ok(items) = res.into_value_for(doc.stamp())
                    {
                        hints = items;
                    }
                    if symbols.is_empty()
                        && let Ok(mut req) =
                            client.document_symbols(&doc, CancellationToken::default())
                        && let Ok(res) = req.recv_timeout(LIVE_INDEX_QUERY_TIMEOUT)
                        && let Ok(items) = res.into_value_for(doc.stamp())
                    {
                        symbols = items;
                    }
                    if !hints.is_empty() || !symbols.is_empty() {
                        let _ = tx.try_send(IntelBatch {
                            rev: key.1,
                            hints: hints.clone(),
                            symbols: symbols.clone(),
                        });
                        if let Some(handle) = wake.as_ref() {
                            handle.notify();
                        }
                    }
                    if !hints.is_empty() && !symbols.is_empty() {
                        break;
                    }
                    std::thread::sleep(INTEL_POLL_INTERVAL);
                }
            });
    }

    /// Injects a queued background intel batch in unit tests.
    #[cfg(test)]
    pub(crate) fn set_pending_intel_for_test(&mut self, rx: std::sync::mpsc::Receiver<IntelBatch>) {
        self.pending_intel = Some(rx);
    }

    /// Drains the newest completed background intel batch without blocking the UI thread.
    pub(crate) fn poll_intel_batch(&mut self) -> Option<IntelBatch> {
        let rx = self.pending_intel.as_ref()?;
        let mut latest = None;
        loop {
            match rx.try_recv() {
                Ok(batch) => latest = Some(batch),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.pending_intel = None;
                    break;
                }
            }
        }
        latest
    }
}

/// Walks up ancestor directories to find a directory containing one of the server's root markers.
pub(super) fn resolve_lsp_workspace_root(
    workspace_root: Option<&Path>,
    active_file: Option<&Path>,
    root_markers: &[String],
) -> Option<PathBuf> {
    let start = active_file.and_then(Path::parent).or(workspace_root)?;
    if !root_markers.is_empty() {
        for dir in start.ancestors() {
            if root_markers.iter().any(|marker| dir.join(marker).exists()) {
                return Some(dir.to_path_buf());
            }
        }
    }
    workspace_root.map(Path::to_path_buf)
}

fn full_document_range(text: &str) -> Result<Utf8Range, String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let last_line = lines.len().saturating_sub(1);
    let last_col = lines
        .last()
        .map_or(0, |l| l.strip_suffix('\r').unwrap_or(l).len());
    Utf8Range::new(
        Utf8Position::new(0, 0),
        Utf8Position::new(last_line, last_col),
    )
    .map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn intel_channel_is_bounded_and_disconnects_cleanly() {
        let (tx, rx) = mpsc::sync_channel::<IntelBatch>(INTEL_CHANNEL_CAP);
        for rev in 0..INTEL_CHANNEL_CAP {
            assert!(tx.try_send(IntelBatch {
                rev: rev as u64,
                ..IntelBatch::default()
            }).is_ok());
        }
        assert!(matches!(
            tx.try_send(IntelBatch::default()),
            Err(mpsc::TrySendError::Full(_))
        ));
        drop(rx);
        assert!(matches!(
            tx.try_send(IntelBatch::default()),
            Err(mpsc::TrySendError::Disconnected(_))
        ));
    }
}
