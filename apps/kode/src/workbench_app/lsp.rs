// @author kongweiguang
#![deny(unsafe_code)]

//! Trust-gated LSP lifecycle, diagnostics polling, and formatter services for the workbench.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use kode_buffer::TextBuffer;
use kode_core::services::WorkspaceTrust;
#[cfg(test)]
use kode_core::workbench::authorize_capability;
#[cfg(test)]
use kode_lsp::StampedDiagnostics;
use kode_lsp::{
    AnalysisStamp, ChannelPeer, ChannelTransport, DiagnosticsStore, DocumentId as LspDocId,
    ExternalFormatterDescriptor, FormatterPipeline, LspFeatureClient, LspSession, StdioTransport,
};

/// Bounded lifecycle status surfaced in Settings and the Problems panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LspServerStatus {
    Idle,
    BlockedUntrusted,
    Disabled,
    #[cfg(test)]
    Running(String),
    #[cfg(test)]
    Failed(String),
}

impl LspServerStatus {
    /// Returns a concise UI label for Settings and status display.
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Idle => "未启动（内置会话）".to_string(),
            Self::BlockedUntrusted => "已阻止（需信任工作区）".to_string(),
            Self::Disabled => "已禁用".to_string(),
            #[cfg(test)]
            Self::Running(name) => format!("运行中：{name}"),
            #[cfg(test)]
            Self::Failed(reason) => format!("失败：{reason}"),
        }
    }
}

/// One redacted problem row projected from freshness-gated LSP diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProblemItemView {
    pub(crate) path: String,
    pub(crate) line: u64,
    pub(crate) column: u64,
    pub(crate) is_error: bool,
    pub(crate) message: String,
}

#[derive(Clone, Debug)]
struct TrackedDocument {
    stamp: AnalysisStamp,
    uri: String,
    path: String,
    version: u64,
    source: String,
}

/// Owns one language-server session and keeps analysis results tied to exact document stamps.
#[derive(Debug)]
pub(crate) struct LspIntegration {
    session: Arc<LspSession>,
    _peer: Option<ChannelPeer>,
    stdio: Option<Arc<StdioTransport>>,
    client: LspFeatureClient,
    diagnostics: DiagnosticsStore,
    formatter: FormatterPipeline,
    active_stamp: Option<AnalysisStamp>,
    tracked: BTreeMap<LspDocId, TrackedDocument>,
    trust: WorkspaceTrust,
    enabled: bool,
    status: LspServerStatus,
    wake: Option<crate::fixture::host::AsyncWakeHandle>,
}

impl LspIntegration {
    /// Starts a bounded in-process transport so the feature client is usable before a server starts.
    pub(crate) fn new(trust: WorkspaceTrust) -> Result<Self, String> {
        let (transport, peer) = ChannelTransport::pair();
        let session = Arc::new(
            LspSession::new(Arc::new(transport))
                .map_err(|error| format!("LSP session startup failed: {error:?}"))?,
        );
        let client = LspFeatureClient::new(Arc::clone(&session), Duration::from_secs(2));
        let formatter = FormatterPipeline::new(
            LspFeatureClient::new(Arc::clone(&session), Duration::from_secs(2)),
            trust,
        )
        .with_external_formatter(ExternalFormatterDescriptor::new("rustfmt", Vec::new()));
        Ok(Self {
            session,
            _peer: Some(peer),
            stdio: None,
            client,
            diagnostics: DiagnosticsStore::default(),
            formatter,
            active_stamp: None,
            tracked: BTreeMap::new(),
            trust,
            enabled: true,
            status: LspServerStatus::Idle,
            wake: None,
        })
    }

    /// Installs the coalesced wake handle signaled on LSP state changes and accepted diagnostics.
    ///
    /// Note: `kode_lsp::LspSession` exposes only non-blocking `try_diagnostics()`, so unsolicited
    /// background server notifications still rely on the host's platform-relative poll deadline.
    pub(crate) fn set_wake_handle(&mut self, wake: crate::fixture::host::AsyncWakeHandle) {
        self.wake = Some(wake);
    }

    fn notify_wake(&self) {
        if let Some(wake) = self.wake.as_ref() {
            wake.notify();
        }
    }

    /// Launches a real external LSP server only when enabled and authorized by Workspace Trust.
    #[cfg(test)]
    pub(crate) fn start_external_server(
        &mut self,
        program: &str,
        args: &[String],
    ) -> Result<(), String> {
        if !self.enabled {
            self.status = LspServerStatus::Disabled;
            return Err("LSP is disabled in settings".to_string());
        }
        if authorize_capability("lsp.server", self.trust).is_err() {
            self.status = LspServerStatus::BlockedUntrusted;
            return Err(
                "workspace trust is required before launching an external LSP server".to_string(),
            );
        }
        let trimmed = program.trim();
        if trimmed.is_empty() {
            return Err("LSP server executable cannot be empty".to_string());
        }
        self.stop_external_server();
        let transport = match StdioTransport::spawn(trimmed, args) {
            Ok(transport) => Arc::new(transport),
            Err(error) => {
                let message = format!("LSP server launch failed: {error:?}");
                self.status = LspServerStatus::Failed(message.clone());
                return Err(message);
            }
        };
        let dyn_transport: Arc<dyn kode_lsp::LspTransport> = transport.clone();
        if let Err(error) = self.session.restart(dyn_transport) {
            transport.shutdown_bounded(Duration::from_millis(200));
            let message = format!("LSP session restart failed: {error:?}");
            self.status = LspServerStatus::Failed(message.clone());
            return Err(message);
        }
        self._peer = None;
        self.stdio = Some(transport);
        self.client = LspFeatureClient::new(Arc::clone(&self.session), Duration::from_secs(2));
        self.formatter = FormatterPipeline::new(
            LspFeatureClient::new(Arc::clone(&self.session), Duration::from_secs(2)),
            self.trust,
        )
        .with_external_formatter(ExternalFormatterDescriptor::new("rustfmt", Vec::new()));
        self.status = LspServerStatus::Running(trimmed.to_string());
        self.tracked.clear();
        self.active_stamp = None;
        Ok(())
    }

    /// Gracefully stops any live external LSP process and returns to the safe in-process transport.
    pub(crate) fn stop_external_server(&mut self) {
        if let Some(transport) = self.stdio.take() {
            transport.shutdown_bounded(Duration::from_millis(200));
            let (fallback, peer) = ChannelTransport::pair();
            let _ = self.session.restart(Arc::new(fallback));
            self._peer = Some(peer);
            self.tracked.clear();
            self.active_stamp = None;
        }
        self.status = if self.enabled {
            LspServerStatus::Idle
        } else {
            LspServerStatus::Disabled
        };
        self.notify_wake();
    }

    /// Enables or disables external language servers immediately.
    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.stop_external_server();
        } else if matches!(self.status, LspServerStatus::Disabled) {
            self.status = LspServerStatus::Idle;
        }
    }

    /// Returns the current server lifecycle status.
    pub(crate) const fn server_status(&self) -> &LspServerStatus {
        &self.status
    }

    /// Publishes the active document revision and grammar generation as one freshness identity.
    pub(crate) fn refresh_stamp(
        &mut self,
        buffer: &TextBuffer,
        grammar_generation: u64,
    ) -> Result<AnalysisStamp, String> {
        let document_id = LspDocId::new(buffer.id().raw());
        let stamp = self.session.analysis_stamp(
            document_id,
            buffer.revision().raw(),
            buffer.source_generation().raw(),
            grammar_generation,
            grammar_generation,
        );
        self.session
            .set_current_stamp(stamp)
            .map_err(|error| format!("LSP analysis stamp publication failed: {error:?}"))?;
        self.active_stamp = Some(stamp);
        if let Some(path) = buffer.metadata().path() {
            let display = path.to_string_lossy().replace('\\', "/");
            let uri = format!("file:///{}", display.trim_start_matches('/'));
            let source = if buffer.len() <= 256 * 1024 {
                buffer.read_text().unwrap_or_default()
            } else {
                String::new()
            };
            self.tracked.insert(
                document_id,
                TrackedDocument {
                    stamp,
                    uri,
                    path: display,
                    version: buffer.revision().raw(),
                    source,
                },
            );
        }
        Ok(stamp)
    }

    /// Drops stale tracked diagnostics when an inactive document advances its source generation.
    pub(crate) fn invalidate_document_diagnostics(&mut self, doc_id_raw: u64) {
        self.tracked.remove(&LspDocId::new(doc_id_raw));
    }

    /// Rebuilds formatter authorization and stops external servers when trust is revoked.
    pub(crate) fn update_trust(&mut self, trust: WorkspaceTrust) {
        self.trust = trust;
        if trust == WorkspaceTrust::Untrusted && self.stdio.is_some() {
            self.stop_external_server();
            self.status = LspServerStatus::BlockedUntrusted;
        }
        self.formatter = FormatterPipeline::new(
            LspFeatureClient::new(Arc::clone(&self.session), Duration::from_secs(2)),
            trust,
        )
        .with_external_formatter(ExternalFormatterDescriptor::new("rustfmt", Vec::new()));
    }

    /// Polls bounded freshness-gated diagnostics notifications from the live session.
    pub(crate) fn poll_diagnostics(&mut self) -> usize {
        let mut accepted = 0_usize;
        while let Ok(Some(notification)) = self.session.try_diagnostics() {
            if let Some(doc) = self.tracked.get(&notification.stamp.document_id)
                && self
                    .diagnostics
                    .publish(&notification, doc.stamp, &doc.uri, doc.version, &doc.source)
                    .unwrap_or(false)
            {
                accepted = accepted.saturating_add(1);
            }
        }
        accepted
    }

    /// Publishes one externally received diagnostics notification under exact stamp validation.
    #[cfg(test)]
    pub(crate) fn publish_diagnostics_checked(
        &self,
        notification: &StampedDiagnostics,
        active_uri: &str,
        active_version: u64,
        source: &str,
    ) -> Result<bool, String> {
        let active_stamp = self
            .active_stamp
            .ok_or_else(|| "no active LSP stamp".to_string())?;
        let accepted = self
            .diagnostics
            .publish(
                notification,
                active_stamp,
                active_uri,
                active_version,
                source,
            )
            .map_err(|error| format!("diagnostics publish rejected: {error:?}"))?;
        if accepted {
            self.notify_wake();
        }
        Ok(accepted)
    }

    /// Returns the active document stamp for the interactive language-service host.
    #[cfg(test)]
    pub(crate) const fn active_stamp(&self) -> Option<AnalysisStamp> {
        self.active_stamp
    }

    /// Clears the active projection when no registry view remains open.
    pub(crate) fn clear_stamp(&mut self) {
        self.active_stamp = None;
    }

    /// Rejects stale results before the interactive language-service host publishes them.
    #[cfg(test)]
    pub(crate) fn validate_stamp(&self, stamp: AnalysisStamp) -> Result<(), String> {
        self.session
            .validate_active_stamp(stamp)
            .map_err(|error| format!("stale LSP analysis stamp: {error:?}"))
    }

    /// Counts only diagnostics whose complete stamp still matches the active document.
    pub(crate) fn diagnostics_count(&self) -> usize {
        self.active_stamp.map_or(0, |stamp| {
            self.diagnostics
                .snapshot(stamp.document_id, stamp)
                .map_or(0, |(_, diagnostics, _)| diagnostics.len())
        })
    }

    /// Returns LSP error and warning totals from the same freshness-gated snapshot.
    pub(crate) fn diagnostic_counts(&self) -> (usize, usize) {
        let Some(stamp) = self.active_stamp else {
            return (0, 0);
        };
        let Some((_, diagnostics, _)) = self.diagnostics.snapshot(stamp.document_id, stamp) else {
            return (0, 0);
        };
        let errors = diagnostics
            .iter()
            .filter(|d| d.severity() == Some(1))
            .count();
        let warnings = diagnostics
            .iter()
            .filter(|d| d.severity() == Some(2))
            .count();
        (errors, warnings)
    }

    /// Returns error and warning totals across all tracked documents with valid stamps.
    pub(crate) fn project_diagnostic_counts(&self) -> (usize, usize) {
        let mut errors = 0_usize;
        let mut warnings = 0_usize;
        for doc in self.tracked.values() {
            if let Some((_, diagnostics, _)) =
                self.diagnostics.snapshot(doc.stamp.document_id, doc.stamp)
            {
                errors = errors.saturating_add(
                    diagnostics
                        .iter()
                        .filter(|d| d.severity() == Some(1))
                        .count(),
                );
                warnings = warnings.saturating_add(
                    diagnostics
                        .iter()
                        .filter(|d| d.severity() == Some(2))
                        .count(),
                );
            }
        }
        (errors, warnings)
    }

    /// Projects bounded diagnostic rows for either current-file or project Problems scopes.
    pub(crate) fn problem_items(&self, project_scope: bool) -> Vec<ProblemItemView> {
        let mut items = Vec::new();
        let active_id = self.active_stamp.map(|stamp| stamp.document_id);
        for (doc_id, doc) in &self.tracked {
            if !project_scope && Some(*doc_id) != active_id {
                continue;
            }
            let Some((_, diagnostics, _)) = self.diagnostics.snapshot(*doc_id, doc.stamp) else {
                continue;
            };
            let label = doc.path.rsplit('/').next().unwrap_or(&doc.path).to_string();
            for diag in diagnostics.into_iter().take(64) {
                items.push(ProblemItemView {
                    path: label.clone(),
                    line: diag.range().start().line() as u64 + 1,
                    column: diag.range().start().character() as u64 + 1,
                    is_error: diag.severity() == Some(1),
                    message: diag.message().to_string(),
                });
                if items.len() >= 128 {
                    return items;
                }
            }
        }
        items
    }

    /// Returns whether the configured formatter passes the interactive trust gate.
    #[cfg(test)]
    pub(crate) fn formatter_authorized(&self) -> Result<bool, String> {
        self.formatter
            .authorize_external_formatter()
            .map(|descriptor| descriptor.is_some())
            .map_err(|error| format!("formatter trust gate rejected the request: {error:?}"))
    }

    /// Returns the client handle used for authorized language features.
    pub(crate) const fn client(&self) -> &LspFeatureClient {
        &self.client
    }

    /// Exposes the trust-aware formatter pipeline for an authorized host request.
    pub(crate) const fn formatter(&self) -> &FormatterPipeline {
        &self.formatter
    }

    /// Exposes the bounded diagnostics store for exact-version publication and inspection.
    pub(crate) const fn diagnostics(&self) -> &DiagnosticsStore {
        &self.diagnostics
    }
}

impl Drop for LspIntegration {
    /// Ensures any spawned external language server is cleanly terminated on teardown.
    fn drop(&mut self) {
        if let Some(transport) = self.stdio.take() {
            transport.shutdown_bounded(Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_publish_rejects_stale_stamp_and_accepts_current() {
        let mut lsp = LspIntegration::new(WorkspaceTrust::Untrusted)
            .unwrap_or_else(|e| panic!("lsp init failed: {e}"));
        let buffer = TextBuffer::new("fn main() {}\n").unwrap_or_else(|e| panic!("{e}"));
        let current = lsp
            .refresh_stamp(&buffer, 1)
            .unwrap_or_else(|e| panic!("refresh failed: {e}"));
        let stale = lsp.session.analysis_stamp(
            current.document_id,
            current.revision.saturating_add(1),
            buffer.source_generation().raw(),
            1,
            1,
        );
        let uri = "file:///main.rs";
        let notif_stale = StampedDiagnostics {
            stamp: stale,
            params: kode_lsp::DiagnosticsParams {
                uri: uri.to_string(),
                version: Some(buffer.revision().raw()),
                diagnostics: Vec::new(),
            },
        };
        assert_eq!(
            lsp.publish_diagnostics_checked(
                &notif_stale,
                uri,
                buffer.revision().raw(),
                "fn main() {}\n"
            ),
            Ok(false)
        );
        let notif_current = StampedDiagnostics {
            stamp: current,
            ..notif_stale
        };
        assert_eq!(
            lsp.publish_diagnostics_checked(
                &notif_current,
                uri,
                buffer.revision().raw(),
                "fn main() {}\n"
            ),
            Ok(true)
        );
        assert_eq!(lsp.diagnostic_counts(), (0, 0));
    }
}
