// @author kongweiguang

//! Typed host errors and quota labels for the extension RPC boundary.

use std::fmt;

use kode_core::services::{EditError, GrantCapability, GrantError, ProcessError};
use kpui::ext::SpecValidationError;

/// Frozen quota category reported when a request or contribution exceeds its bound.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginQuota {
    /// The encoded request or response exceeds one mebibyte.
    RpcBytes,
    /// The extension already has sixty-four active requests.
    InFlight,
    /// One document read exceeds its byte allowance.
    DocumentReadBytes,
    /// One document contribution exceeds its decoration count.
    DecorationsPerDocument,
    /// One document contribution exceeds its diagnostic count.
    DiagnosticsPerDocument,
    /// The extension already owns eight panel slots.
    PanelsPerExtension,
    /// Retained panel bytes exceed the soft resident memory target.
    SoftMemory,
    /// The restart budget allows no further process restart.
    RestartBudget,
}

/// Failure at the extension host, authorization, protocol, or resource boundary.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginHostError {
    /// A frozen grant check denied or invalidated the operation.
    Grant(GrantError),
    /// A frozen host quota rejected the operation.
    QuotaExceeded(PluginQuota),
    /// The upgraded artifact requests capabilities that need fresh consent.
    ReconsentRequired(Vec<GrantCapability>),
    /// The upgrade changed an extension, install, or workspace identity.
    InvalidUpgradeIdentity,
    /// The extension session is faulted, isolated, or past its heartbeat deadline.
    SessionUnavailable,
    /// The request was canceled before it reached its commit boundary.
    Cancelled,
    /// The transport closed or failed while an RPC was in flight.
    TransportClosed,
    /// The plugin did not respond within the frozen five-second heartbeat deadline.
    HeartbeatTimeout,
    /// The frame, response id, or RPC status violated the frozen protocol.
    ProtocolViolation,
    /// The extension returned a rejected RPC status.
    PluginRejected,
    /// The KPUI panel validator rejected an untrusted frame.
    PanelValidation(SpecValidationError),
    /// The shared edit contract rejected a grouped edit.
    Edit(EditError),
    /// The process supervisor rejected or failed a lifecycle operation.
    Process(ProcessError),
}

impl fmt::Display for PluginHostError {
    /// Formats only structured host metadata; request payloads never enter diagnostics.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{self:?}")
    }
}

impl std::error::Error for PluginHostError {}

impl From<GrantError> for PluginHostError {
    /// Preserves the frozen grant failure without adding provider-controlled text.
    fn from(error: GrantError) -> Self {
        Self::Grant(error)
    }
}

impl From<EditError> for PluginHostError {
    /// Preserves the frozen edit validation result.
    fn from(error: EditError) -> Self {
        Self::Edit(error)
    }
}

impl From<ProcessError> for PluginHostError {
    /// Preserves the process supervisor's typed failure.
    fn from(error: ProcessError) -> Self {
        Self::Process(error)
    }
}
