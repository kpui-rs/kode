// @author kongweiguang

//! Trust-gated LSP, diagnostics, and formatter services shared by the workbench.

use std::sync::Arc;
use std::time::Duration;

use kode_buffer::TextBuffer;
use kode_core::services::WorkspaceTrust;
use kode_lsp::{
    AnalysisStamp, ChannelPeer, ChannelTransport, DiagnosticsStore, ExternalFormatterDescriptor,
    FormatterPipeline, LspFeatureClient, LspSession,
};

/// Owns one language-server session and keeps analysis results tied to exact document stamps.
#[derive(Debug)]
pub(crate) struct LspIntegration {
    session: Arc<LspSession>,
    _peer: ChannelPeer,
    client: LspFeatureClient,
    diagnostics: DiagnosticsStore,
    formatter: FormatterPipeline,
    active_stamp: Option<AnalysisStamp>,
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
            _peer: peer,
            client,
            diagnostics: DiagnosticsStore::default(),
            formatter,
            active_stamp: None,
        })
    }

    /// Publishes the active document revision and grammar generation as one freshness identity.
    pub(crate) fn refresh_stamp(
        &mut self,
        buffer: &TextBuffer,
        grammar_generation: u64,
    ) -> Result<AnalysisStamp, String> {
        let document_id = kode_lsp::DocumentId::new(buffer.id().raw());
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
        Ok(stamp)
    }

    /// Rebuilds formatter authorization after a trust action from the workbench host.
    #[allow(
        dead_code,
        reason = "WP-31 routes explicit workspace trust changes through this LSP boundary."
    )]
    pub(crate) fn update_trust(&mut self, trust: WorkspaceTrust) {
        self.formatter = FormatterPipeline::new(
            LspFeatureClient::new(Arc::clone(&self.session), Duration::from_secs(2)),
            trust,
        )
        .with_external_formatter(ExternalFormatterDescriptor::new("rustfmt", Vec::new()));
    }

    /// Returns the active document stamp for the interactive language-service host.
    #[allow(
        dead_code,
        reason = "WP-31 binds language-service requests and UI diagnostics to this stamp."
    )]
    pub(crate) const fn active_stamp(&self) -> Option<AnalysisStamp> {
        self.active_stamp
    }

    /// Clears the active projection when no registry view remains open.
    pub(crate) fn clear_stamp(&mut self) {
        self.active_stamp = None;
    }

    /// Rejects stale results before the interactive language-service host publishes them.
    #[allow(
        dead_code,
        reason = "WP-31 checks every host response against the current analysis generation."
    )]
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
            .filter(|diagnostic| diagnostic.severity() == Some(1))
            .count();
        let warnings = diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity() == Some(2))
            .count();
        (errors, warnings)
    }

    /// Returns whether the configured formatter passes the interactive trust gate.
    #[allow(
        dead_code,
        reason = "WP-31 requests formatter authorization from the workbench host."
    )]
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
