// @author kongweiguang
#![deny(unsafe_code)]

//! Trust-gated LSP lifecycle with real JSON-RPC handshake, document sync, and 6-way diagnostics.

#[cfg_attr(not(test), allow(dead_code, reason = "Coalescer and guarded format helpers wired on save/edit hooks"))]
pub(crate) mod sync;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use kode_buffer::TextBuffer;
use kode_core::i18n::ArgValue;
use kode_core::services::WorkspaceTrust;
use kode_core::workbench::authorize_capability;
use crate::workbench_app::i18n::tr_args;
#[cfg(test)]
use kode_lsp::StampedDiagnostics;
use kode_lsp::{
    AnalysisStamp, CancellationToken, ChannelPeer, ChannelTransport, DiagnosticsStore,
    DidChangeParams, DidCloseParams, DidOpenParams, DidSaveParams, DocumentId as LspDocId,
    ExternalFormatterDescriptor, FormatterPipeline, LspFeatureClient, LspSession, LspTransport,
    StdioTransport,
};

pub(crate) use self::sync::DiagnosticsFanoutSnapshot;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_millis(1_500);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(1_500);

/// Bounded lifecycle status surfaced in Settings and the Problems panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LspServerStatus {
    Idle,
    BlockedUntrusted,
    Disabled,
    Running(String),
    Failed(String),
}

impl LspServerStatus {
    /// Returns a concise localized UI label for Settings and status display.
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Idle => crate::workbench_app::i18n::tr("settings-lsp-idle"),
            Self::BlockedUntrusted => crate::workbench_app::i18n::tr("settings-lsp-blocked"),
            Self::Disabled => crate::workbench_app::i18n::tr("settings-lsp-disabled"),
            Self::Running(name) => tr_args(
                "settings-lsp-running",
                &[("name", ArgValue::Str(name))],
            ),
            Self::Failed(reason) => tr_args(
                "settings-lsp-failed",
                &[("reason", ArgValue::Str(reason))],
            ),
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
pub(super) struct TrackedDocument {
    pub(super) stamp: AnalysisStamp,
    pub(super) uri: String,
    pub(super) path: String,
    pub(super) version: u64,
    pub(super) source: String,
    pub(super) opened_on_server: bool,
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
    initialized: bool,
    status: LspServerStatus,
    wake: Option<crate::fixture::host::AsyncWakeHandle>,
}

impl LspIntegration {
    /// Starts a bounded in-process transport so the feature client is usable before a server starts.
    pub(crate) fn new(trust: WorkspaceTrust) -> Result<Self, String> {
        let (transport, peer) = ChannelTransport::pair();
        let session = Arc::new(
            LspSession::new(Arc::new(transport)).map_err(|error| {
                let detail = format!("{error:?}");
                tr_args("settings-lsp-startup-failed", &[("detail", ArgValue::Str(&detail))])
            })?,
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
            initialized: false,
            status: LspServerStatus::Idle,
            wake: None,
        })
    }

    /// Installs the coalesced wake handle signaled on LSP state changes and accepted diagnostics.
    pub(crate) fn set_wake_handle(&mut self, wake: crate::fixture::host::AsyncWakeHandle) {
        self.wake = Some(wake);
    }

    fn notify_wake(&self) {
        if let Some(wake) = self.wake.as_ref() {
            wake.notify();
        }
    }

    /// Launches a real external LSP server with JSON-RPC `initialize -> initialized` handshake.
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
                let detail = format!("{error:?}");
                let message = tr_args("settings-lsp-launch-failed", &[("detail", ArgValue::Str(&detail))]);
                self.status = LspServerStatus::Failed(message.clone());
                return Err(message);
            }
        };
        let dyn_transport: Arc<dyn LspTransport> = transport.clone();
        if let Err(error) = self.attach_and_initialize(trimmed, dyn_transport, None) {
            transport.shutdown_bounded(Duration::from_millis(200));
            return Err(error);
        }
        self._peer = None;
        self.stdio = Some(transport);
        Ok(())
    }

    /// Attaches a transport (stdio or mock `ChannelTransport`) and executes `initialize -> initialized`.
    pub(crate) fn attach_and_initialize(
        &mut self,
        server_name: &str,
        transport: Arc<dyn LspTransport>,
        root_uri: Option<&str>,
    ) -> Result<(), String> {
        if let Err(error) = self.session.restart(transport) {
            let detail = format!("{error:?}");
            let message = tr_args("settings-lsp-restart-failed", &[("detail", ArgValue::Str(&detail))]);
            self.status = LspServerStatus::Failed(message.clone());
            return Err(message);
        }
        let mut req = self
            .session
            .initialize_workspace(root_uri, HANDSHAKE_TIMEOUT, CancellationToken::default())
            .map_err(|e| {
                let detail = format!("{e:?}");
                let msg = tr_args("settings-lsp-init-req-failed", &[("detail", ArgValue::Str(&detail))]);
                self.status = LspServerStatus::Failed(msg.clone());
                msg
            })?;
        let resp = req.recv_timeout(HANDSHAKE_TIMEOUT).map_err(|e| {
            let detail = format!("{e:?}");
            let msg = tr_args("settings-lsp-init-handshake-failed", &[("detail", ArgValue::Str(&detail))]);
            self.status = LspServerStatus::Failed(msg.clone());
            msg
        })?;
        self.session
            .accept_initialize_response(&resp.response)
            .map_err(|e| {
                let detail = format!("{e:?}");
                let msg = tr_args("settings-lsp-init-caps-rejected", &[("detail", ArgValue::Str(&detail))]);
                self.status = LspServerStatus::Failed(msg.clone());
                msg
            })?;
        self.client = LspFeatureClient::new(Arc::clone(&self.session), Duration::from_secs(2));
        self.formatter = FormatterPipeline::new(
            LspFeatureClient::new(Arc::clone(&self.session), Duration::from_secs(2)),
            self.trust,
        )
        .with_external_formatter(ExternalFormatterDescriptor::new("rustfmt", Vec::new()));
        self.initialized = true;
        self.tracked.clear();
        self.active_stamp = None;
        self.status = LspServerStatus::Running(server_name.to_string());
        Ok(())
    }

    /// Gracefully sends `shutdown -> exit` when initialized and restores the safe fallback transport.
    pub(crate) fn stop_external_server(&mut self) {
        if self.initialized {
            if let Ok(mut req) = self.session.shutdown_request(SHUTDOWN_TIMEOUT) {
                let _ = req.recv_timeout(Duration::from_millis(400));
            }
            let _ = self.session.exit_notification();
            self.initialized = false;
        }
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

    /// Publishes the active document stamp and sends `didOpen` / `didChange` when initialized.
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
        self.session.set_current_stamp(stamp).map_err(|error| {
            let detail = format!("{error:?}");
            tr_args("settings-lsp-stamp-failed", &[("detail", ArgValue::Str(&detail))])
        })?;
        self.active_stamp = Some(stamp);
        if let Some(path) = buffer.metadata().path() {
            let display = path.to_string_lossy().replace('\\', "/");
            let uri = sync::canonical_file_uri(&display);
            let source = if buffer.len() <= 256 * 1024 {
                buffer.read_text().unwrap_or_default()
            } else {
                String::new()
            };
            let was_open = self
                .tracked
                .get(&document_id)
                .is_some_and(|d| d.opened_on_server);
            let mut opened_on_server = was_open;
            if self.initialized && !source.is_empty() {
                if !was_open {
                    let params = DidOpenParams {
                        uri: uri.clone(),
                        language_id: sync::infer_language_id(&display).to_owned(),
                        version: buffer.revision().raw(),
                        text: source.clone(),
                    };
                    if self.session.did_open(stamp, params).is_ok() {
                        opened_on_server = true;
                    }
                } else {
                    let params = DidChangeParams {
                        uri: uri.clone(),
                        version: buffer.revision().raw(),
                        text: source.clone(),
                    };
                    let _ = self.session.did_change(stamp, params);
                }
            }
            self.tracked.insert(
                document_id,
                TrackedDocument {
                    stamp,
                    uri,
                    path: display,
                    version: buffer.revision().raw(),
                    source,
                    opened_on_server,
                },
            );
        }
        Ok(stamp)
    }

    /// Emits `textDocument/didSave` when the document is synchronized on an initialized server.
    #[cfg_attr(not(test), allow(dead_code, reason = "Called by host save pipeline"))]
    pub(crate) fn sync_did_save(&self, doc_id_raw: u64) -> Result<(), String> {
        let Some(doc) = self.tracked.get(&LspDocId::new(doc_id_raw)) else {
            return Ok(());
        };
        if !self.initialized || !doc.opened_on_server {
            return Ok(());
        }
        self.session
            .did_save(
                doc.stamp,
                DidSaveParams {
                    uri: doc.uri.clone(),
                    text: None,
                },
            )
            .map_err(|e| {
                let detail = format!("{e:?}");
                tr_args("settings-lsp-did-save-failed", &[("detail", ArgValue::Str(&detail))])
            })
    }

    /// Emits `textDocument/didClose` and clears stale tracked diagnostics for `doc_id_raw`.
    pub(crate) fn invalidate_document_diagnostics(&mut self, doc_id_raw: u64) {
        if let Some(doc) = self.tracked.remove(&LspDocId::new(doc_id_raw))
            && self.initialized
            && doc.opened_on_server
        {
            let _ = self.session.did_close(
                doc.stamp,
                DidCloseParams { uri: doc.uri },
            );
        }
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

    /// Builds one atomic 6-way diagnostics fan-out snapshot across all workbench consumers.
    #[cfg_attr(not(test), allow(dead_code, reason = "Consumed by editor/ruler/explorer diagnostic fan-out"))]
    pub(crate) fn diagnostics_fanout(&self) -> DiagnosticsFanoutSnapshot {
        let active_id = self.active_stamp.map(|s| s.document_id);
        sync::build_diagnostics_fanout(&self.diagnostics, &self.tracked, active_id)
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

    #[cfg(test)]
    pub(crate) const fn active_stamp(&self) -> Option<AnalysisStamp> {
        self.active_stamp
    }

    pub(crate) fn clear_stamp(&mut self) {
        self.active_stamp = None;
    }

    #[cfg(test)]
    pub(crate) fn validate_stamp(&self, stamp: AnalysisStamp) -> Result<(), String> {
        self.session
            .validate_active_stamp(stamp)
            .map_err(|error| format!("stale LSP analysis stamp: {error:?}"))
    }

    pub(crate) fn diagnostics_count(&self) -> usize {
        self.active_stamp.map_or(0, |stamp| {
            self.diagnostics
                .snapshot(stamp.document_id, stamp)
                .map_or(0, |(_, diagnostics, _)| diagnostics.len())
        })
    }

    pub(crate) fn diagnostic_counts(&self) -> (usize, usize) {
        sync::diagnostic_counts(&self.diagnostics, self.active_stamp)
    }

    pub(crate) fn project_diagnostic_counts(&self) -> (usize, usize) {
        sync::project_diagnostic_counts(&self.diagnostics, &self.tracked)
    }

    pub(crate) fn problem_items(&self, project_scope: bool) -> Vec<ProblemItemView> {
        let active_id = self.active_stamp.map(|stamp| stamp.document_id);
        sync::problem_items(&self.diagnostics, &self.tracked, active_id, project_scope)
    }

    #[cfg(test)]
    pub(crate) fn formatter_authorized(&self) -> Result<bool, String> {
        self.formatter
            .authorize_external_formatter()
            .map(|descriptor| descriptor.is_some())
            .map_err(|error| format!("formatter trust gate rejected the request: {error:?}"))
    }
}

impl Drop for LspIntegration {
    fn drop(&mut self) {
        if let Some(transport) = self.stdio.take() {
            transport.shutdown_bounded(Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
#[path = "lsp/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "lsp/tests_full_loop.rs"]
mod tests_full_loop;
