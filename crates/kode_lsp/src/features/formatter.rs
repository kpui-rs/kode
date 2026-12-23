// @author kongweiguang
#![deny(unsafe_code)]

//! LSP and optional external formatter pipeline with trust and stale-result gates.

use std::fmt;

use kode_core::services::{CancellationToken, WorkspaceTrust};

use crate::error::LspError;
use crate::stamp::AnalysisStamp;
use crate::workspace_sync::LspDocumentSnapshot;

use super::client::LspFeatureClient;
use super::position::apply_text_edits;
use super::request::LspFeatureRequest;
use super::types::{StampedFeatureResult, TextEdit, Utf8Range};

/// Declarative external formatter launch description without shell-string joining.
pub struct ExternalFormatterDescriptor {
    executable: String,
    arguments: Vec<String>,
}

/// Formatting request facade that checks trust before external process use.
pub struct FormatterPipeline {
    client: LspFeatureClient,
    trust: WorkspaceTrust,
    external: Option<ExternalFormatterDescriptor>,
}

impl ExternalFormatterDescriptor {
    /// Creates an argument-vector descriptor for a host-managed external formatter.
    #[must_use]
    pub fn new(executable: impl Into<String>, arguments: Vec<String>) -> Self {
        Self {
            executable: executable.into(),
            arguments,
        }
    }

    /// Returns the executable name or path as configured by the workspace.
    #[must_use]
    pub fn executable(&self) -> &str {
        &self.executable
    }

    /// Returns the argument vector without shell interpolation.
    #[must_use]
    pub fn arguments(&self) -> &[String] {
        &self.arguments
    }
}

impl FormatterPipeline {
    /// Creates the pipeline with the current workspace trust decision.
    #[must_use]
    pub fn new(client: LspFeatureClient, trust: WorkspaceTrust) -> Self {
        Self {
            client,
            trust,
            external: None,
        }
    }

    /// Attaches an optional external formatter descriptor for host process supervision.
    #[must_use]
    pub fn with_external_formatter(mut self, descriptor: ExternalFormatterDescriptor) -> Self {
        self.external = Some(descriptor);
        self
    }

    /// Returns the configured external formatter only when workspace trust permits execution.
    pub fn authorize_external_formatter(
        &self,
    ) -> Result<Option<&ExternalFormatterDescriptor>, LspError> {
        if self.external.is_some() && self.trust == WorkspaceTrust::Untrusted {
            return Err(LspError::WorkspaceTrustRequired);
        }
        Ok(self.external.as_ref())
    }

    /// Starts the language server's whole-document formatting request.
    pub fn formatting(
        &self,
        document: &LspDocumentSnapshot,
        tab_size: u32,
        insert_spaces: bool,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<TextEdit>>, LspError> {
        self.client
            .formatting(document, tab_size, insert_spaces, cancellation)
    }

    /// Starts the language server's range-formatting request.
    pub fn range_formatting(
        &self,
        document: &LspDocumentSnapshot,
        range: Utf8Range,
        tab_size: u32,
        insert_spaces: bool,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<TextEdit>>, LspError> {
        self.client
            .range_formatting(document, range, tab_size, insert_spaces, cancellation)
    }

    /// Applies formatting edits only when the result stamp still equals the active stamp.
    pub fn apply_if_current(
        &self,
        result: &StampedFeatureResult<Vec<TextEdit>>,
        active_stamp: AnalysisStamp,
        current_text: &str,
    ) -> Result<String, LspError> {
        self.client
            .validate_active_stamp(active_stamp)
            .map_err(|_| LspError::StaleResponseDropped)?;
        let edits = result.value_for(active_stamp)?;
        apply_text_edits(current_text, edits)
    }
}

impl fmt::Debug for ExternalFormatterDescriptor {
    /// Reports formatter identity and argument count without dumping arguments.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExternalFormatterDescriptor")
            .field("executable", &self.executable)
            .field("argument_count", &self.arguments.len())
            .finish()
    }
}

impl fmt::Debug for FormatterPipeline {
    /// Reports trust, descriptor presence, and client facade.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FormatterPipeline")
            .field("client", &self.client)
            .field("trust", &self.trust)
            .field("has_external_formatter", &self.external.is_some())
            .finish()
    }
}
