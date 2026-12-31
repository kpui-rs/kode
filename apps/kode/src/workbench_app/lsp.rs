// @author kongweiguang
#![deny(unsafe_code)]

//! LSP lifecycle with real JSON-RPC handshake, document sync, and 6-way diagnostics.

pub(crate) mod hub_bridge;
pub(crate) mod intel_worker;
pub(crate) mod lifecycle;
pub(crate) mod real_ops;
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Coalescer and guarded format helpers wired on save/edit hooks"
    )
)]
pub(crate) mod sync;

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

use crate::workbench_app::i18n::tr_args;
#[cfg(test)]
use kode_buffer::TextBuffer;
use kode_core::i18n::ArgValue;
#[cfg(test)]
use kode_lsp::StampedDiagnostics;
use kode_lsp::{
    AnalysisStamp, CancellationToken, ChannelPeer, ChannelTransport, DiagnosticsStore,
    DidCloseParams, DidSaveParams, DocumentId as LspDocId, ExternalFormatterDescriptor,
    FormatterPipeline, LspFeatureClient, LspLifecycleState, LspSession, LspTransport,
    StdioTransport,
};

pub(crate) use self::sync::DiagnosticsFanoutSnapshot;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_millis(8_000);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(3_000);

/// Bounded lifecycle status surfaced in Settings and the Problems panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LspServerStatus {
    Idle,
    Disabled,
    Running(String),
    Failed(String),
}

impl LspServerStatus {
    /// Returns a concise localized UI label for Settings and status display.
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Idle => crate::workbench_app::i18n::tr("settings-lsp-idle"),
            Self::Disabled => crate::workbench_app::i18n::tr("settings-lsp-disabled"),
            Self::Running(name) => {
                tr_args("settings-lsp-running", &[("name", ArgValue::Str(name))])
            }
            Self::Failed(reason) => {
                tr_args("settings-lsp-failed", &[("reason", ArgValue::Str(reason))])
            }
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
    pub(crate) severity: sync::DiagnosticSeverityKind,
    pub(crate) message: String,
    pub(crate) source: Option<String>,
    pub(crate) code: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct TrackedDocument {
    pub(super) stamp: AnalysisStamp,
    pub(super) uri: String,
    pub(super) path: String,
    pub(super) version: u64,
    pub(super) source: String,
    pub(super) last_synced_source: String,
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
    pending_sync: Option<LspDocId>,
    sync_coalescer: sync::DidChangeCoalescer,
    #[cfg(test)]
    test_transport_running: bool,
    enabled: bool,
    initialized: bool,
    lifecycle: LspLifecycleState,
    language: Option<String>,
    idle_since: Option<Instant>,
    pub(super) status: LspServerStatus,
    wake: Option<crate::fixture::host::AsyncWakeHandle>,
    pending_intel: Option<std::sync::mpsc::Receiver<intel_worker::IntelBatch>>,
    intel_requested_for: Option<(u64, u64)>,
    diagnostics_gen: u64,
}

impl LspIntegration {
    /// Starts a bounded in-process transport so the feature client is usable before a server starts.
    pub(crate) fn new() -> Result<Self, String> {
        let (transport, peer) = ChannelTransport::pair();
        let session = Arc::new(LspSession::new(Arc::new(transport)).map_err(|error| {
            let detail = format!("{error:?}");
            tr_args(
                "settings-lsp-startup-failed",
                &[("detail", ArgValue::Str(&detail))],
            )
        })?);
        let client = LspFeatureClient::new(Arc::clone(&session), Duration::from_secs(2));
        let formatter = FormatterPipeline::new(LspFeatureClient::new(
            Arc::clone(&session),
            Duration::from_secs(2),
        ))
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
            pending_sync: None,
            sync_coalescer: sync::DidChangeCoalescer::default(),
            #[cfg(test)]
            test_transport_running: false,
            enabled: true,
            initialized: false,
            lifecycle: LspLifecycleState::Stopped,
            language: None,
            idle_since: None,
            status: LspServerStatus::Idle,
            wake: None,
            pending_intel: None,
            intel_requested_for: None,
            diagnostics_gen: 1,
        })
    }

    /// Installs the coalesced wake handle signaled on LSP state changes and accepted diagnostics.
    pub(crate) fn set_wake_handle(&mut self, wake: crate::fixture::host::AsyncWakeHandle) {
        self.wake = Some(wake);
    }

    /// Marks an in-process mock transport as externally running for request-dispatch tests.
    #[cfg(test)]
    pub(crate) fn mark_test_transport_running(&mut self) {
        self.test_transport_running = true;
    }

    fn notify_wake(&self) {
        if let Some(wake) = self.wake.as_ref() {
            wake.notify();
        }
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
            let message = tr_args(
                "settings-lsp-restart-failed",
                &[("detail", ArgValue::Str(&detail))],
            );
            self.status = LspServerStatus::Failed(message.clone());
            self.lifecycle = LspLifecycleState::Crashed { attempt: 1 };
            return Err(message);
        }
        self.lifecycle = LspLifecycleState::Starting;
        let mut req = self
            .session
            .initialize_workspace(root_uri, HANDSHAKE_TIMEOUT, CancellationToken::default())
            .map_err(|e| {
                let detail = format!("{e:?}");
                let msg = tr_args(
                    "settings-lsp-init-req-failed",
                    &[("detail", ArgValue::Str(&detail))],
                );
                self.status = LspServerStatus::Failed(msg.clone());
                msg
            })?;
        let resp = req.recv_timeout(HANDSHAKE_TIMEOUT).map_err(|e| {
            let detail = format!("{e:?}");
            let msg = tr_args(
                "settings-lsp-init-handshake-failed",
                &[("detail", ArgValue::Str(&detail))],
            );
            self.status = LspServerStatus::Failed(msg.clone());
            msg
        })?;
        self.session
            .accept_initialize_response(&resp.response)
            .map_err(|e| {
                let detail = format!("{e:?}");
                let msg = tr_args(
                    "settings-lsp-init-caps-rejected",
                    &[("detail", ArgValue::Str(&detail))],
                );
                self.status = LspServerStatus::Failed(msg.clone());
                msg
            })?;
        self.client = LspFeatureClient::new(Arc::clone(&self.session), Duration::from_secs(2));
        self.formatter = FormatterPipeline::new(LspFeatureClient::new(
            Arc::clone(&self.session),
            Duration::from_secs(2),
        ))
        .with_external_formatter(ExternalFormatterDescriptor::new("rustfmt", Vec::new()));
        self.initialized = true;
        self.lifecycle = LspLifecycleState::Ready;
        self.tracked.clear();
        self.active_stamp = None;
        self.pending_sync = None;
        self.sync_coalescer.clear();
        self.pending_intel = None;
        self.intel_requested_for = None;
        self.status = LspServerStatus::Running(server_name.to_string());
        self.diagnostics_gen = self.diagnostics_gen.saturating_add(1);
        Ok(())
    }

    /// Gracefully sends `shutdown -> exit` when initialized and restores the safe fallback transport.
    pub(crate) fn stop_external_server(&mut self) {
        if self.initialized {
            self.lifecycle = LspLifecycleState::Shutdown;
            // Tell the server each document is closed before asking it to shut down.
            let tracked = std::mem::take(&mut self.tracked);
            for document in tracked.into_values() {
                if document.opened_on_server {
                    let _ = self
                        .session
                        .did_close(document.stamp, DidCloseParams { uri: document.uri });
                }
            }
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
            self.pending_sync = None;
            self.sync_coalescer.clear();
            self.pending_intel = None;
            self.intel_requested_for = None;
        }
        self.idle_since = None;
        self.lifecycle = LspLifecycleState::Stopped;
        self.status = if self.enabled {
            LspServerStatus::Idle
        } else {
            LspServerStatus::Disabled
        };
        self.diagnostics_gen = self.diagnostics_gen.saturating_add(1);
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

    /// Returns whether the initialized server advertised `definitionProvider`.
    #[must_use]
    pub(crate) fn supports_definition(&self) -> bool { self.is_external_running() && self.session.capabilities().supports_definition }
    /// Returns whether the initialized server advertised `documentFormattingProvider`.
    #[must_use]
    pub(crate) fn supports_document_formatting(&self) -> bool { self.is_external_running() && self.session.capabilities().supports_document_formatting }

    /// Emits `textDocument/didSave` when the document is synchronized on an initialized server.
    #[cfg_attr(not(test), allow(dead_code, reason = "Called by host save pipeline"))]
    pub(crate) fn sync_did_save(&mut self, doc_id_raw: u64) -> Result<(), String> {
        self.flush_pending_sync()?;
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
                tr_args(
                    "settings-lsp-did-save-failed",
                    &[("detail", ArgValue::Str(&detail))],
                )
            })
    }

    /// Emits `textDocument/didClose` and clears stale tracked diagnostics for `doc_id_raw`.
    pub(crate) fn invalidate_document_diagnostics(&mut self, doc_id_raw: u64) {
        if let Some(doc) = self.tracked.remove(&LspDocId::new(doc_id_raw)) {
            if self.initialized && doc.opened_on_server {
                let _ = self
                    .session
                    .did_close(doc.stamp, DidCloseParams { uri: doc.uri });
            }
            self.diagnostics_gen = self.diagnostics_gen.saturating_add(1);
        }
    }

    /// Polls bounded freshness-gated diagnostics notifications from the live session.
    pub(crate) fn poll_diagnostics(&mut self) -> usize {
        let _ = self.poll_coalesced_sync(Instant::now());
        let mut accepted = 0_usize;
        while let Ok(Some(notification)) = self.session.try_diagnostics() {
            if let Some(doc) = self.tracked.get(&notification.stamp.document_id)
                && self
                    .diagnostics
                    .publish(&notification, doc.stamp, &doc.uri, doc.version, &doc.source)
                    .unwrap_or(false)
            {
                if accepted > 0 {
            self.diagnostics_gen = self.diagnostics_gen.saturating_add(1);
        }
        accepted = accepted.saturating_add(1);
            }
        }
        if accepted > 0 {
            self.diagnostics_gen = self.diagnostics_gen.saturating_add(1);
        }
        accepted
    }

    /// Builds one atomic 6-way diagnostics fan-out snapshot across all workbench consumers.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "Consumed by editor/ruler/explorer diagnostic fan-out"
        )
    )]
    pub(crate) fn diagnostics_fanout(&self) -> DiagnosticsFanoutSnapshot {
        let active_id = self.active_stamp.map(|s| s.document_id);
        sync::build_diagnostics_fanout(&self.diagnostics, &self.tracked, active_id, self.is_external_running())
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
        self.diagnostics_gen = self.diagnostics_gen.saturating_add(1);
    }

    /// Returns the monotonic generation bumped when diagnostics or LSP status change.
    pub(crate) const fn diagnostics_gen(&self) -> u64 {
        self.diagnostics_gen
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
    pub(crate) fn formatter_available(&self) -> bool {
        self.formatter.external_formatter().is_some()
    }
}

impl Drop for LspIntegration {
    fn drop(&mut self) {
        // Request a graceful shutdown, then bound-kill only the process tree we spawned.
        self.stop_external_server();
        if let Some(transport) = self.stdio.take() {
            transport.shutdown_bounded(Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
#[path = "lsp/a1_tests.rs"]
mod a1_tests;

#[cfg(test)]
#[path = "lsp/lifecycle_tests.rs"]
mod lifecycle_tests;

#[cfg(test)]
#[path = "lsp/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "lsp/tests_full_loop.rs"]
mod tests_full_loop;

#[cfg(test)]
#[path = "lsp/tests_full_loop_extra.rs"]
mod tests_full_loop_extra;

#[cfg(test)]
#[path = "lsp/refactor_tests.rs"]
mod refactor_tests;
