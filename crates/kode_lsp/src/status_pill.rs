// @author kongweiguang
#![deny(unsafe_code)]

//! Clickable statusbar LSP status pill state and concise UI label formatting.

use crate::hub::LspLifecycleState;

/// Semantic status category rendered in the workbench statusbar LSP pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LspPillKind {
    /// Server is configured/discovered but not currently running.
    Idle,
    /// Server is running and actively indexing workspace symbols.
    Indexing,
    /// Server is running cleanly with zero errors and warnings.
    Ready,
    /// Server is running and active document/project has diagnostics.
    Issues,
    /// Server failed to launch, crashed, or reported a fatal error.
    Fault,
}

impl LspPillKind {
    /// Maps a unified lifecycle state onto the compact statusbar pill category.
    #[must_use]
    pub const fn from_lifecycle(state: &LspLifecycleState) -> Self {
        match state {
            LspLifecycleState::NotInstalled
            | LspLifecycleState::Stopped
            | LspLifecycleState::Shutdown => Self::Idle,
            LspLifecycleState::Starting | LspLifecycleState::Indexing => Self::Indexing,
            LspLifecycleState::Ready | LspLifecycleState::Busy => Self::Ready,
            LspLifecycleState::Crashed { .. } => Self::Fault,
        }
    }
}

/// Snapshot inputs used to compute the statusbar LSP pill model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LspPillInput<'a> {
    /// Whether an external server process is currently running.
    pub running: bool,
    /// Whether the server is currently indexing workspace crates or symbols.
    pub indexing: bool,
    /// Optional fatal error message when the server failed to start or crashed.
    pub fault: Option<&'a str>,
    /// Optional active server display name (for example `"rust-analyzer"`).
    pub server_name: Option<&'a str>,
    /// Current error diagnostic count.
    pub errors: usize,
    /// Current warning diagnostic count.
    pub warnings: usize,
}

/// Compact clickable statusbar pill model for live LSP status.
///
/// Stores locale-neutral Fluent message keys so callers render in the active UI locale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LspStatusPill {
    /// Semantic visual category driving pill foreground/hover styling.
    pub kind: LspPillKind,
    /// Display name of the active language server (for example `"rust-analyzer"` or `"LSP"`).
    pub server_name: String,
    /// Optional fatal error text when `kind == LspPillKind::Fault`.
    pub fault_reason: Option<String>,
    /// Fluent message key for the concise inline statusbar label.
    pub label_key: &'static str,
    /// Fluent message key for the hover/accessibility tooltip.
    pub tooltip_key: &'static str,
    /// Error count associated with this snapshot.
    pub error_count: usize,
    /// Warning count associated with this snapshot.
    pub warning_count: usize,
}

impl LspStatusPill {
    /// Builds the locale-neutral statusbar pill deterministically from runtime LSP state.
    #[must_use]
    pub fn from_input(input: LspPillInput<'_>) -> Self {
        let server_name = input.server_name.unwrap_or("LSP").to_owned();
        if let Some(reason) = input.fault {
            return Self {
                kind: LspPillKind::Fault,
                server_name,
                fault_reason: Some(reason.to_owned()),
                label_key: "statusbar-lsp-fault",
                tooltip_key: "statusbar-lsp-fault-tip",
                error_count: input.errors,
                warning_count: input.warnings,
            };
        }
        if !input.running {
            return Self {
                kind: LspPillKind::Idle,
                server_name,
                fault_reason: None,
                label_key: "statusbar-lsp-idle",
                tooltip_key: "statusbar-lsp-idle-tip",
                error_count: 0,
                warning_count: 0,
            };
        }
        if input.indexing {
            return Self {
                kind: LspPillKind::Indexing,
                server_name,
                fault_reason: None,
                label_key: "statusbar-lsp-indexing",
                tooltip_key: "statusbar-lsp-indexing-tip",
                error_count: input.errors,
                warning_count: input.warnings,
            };
        }
        if input.errors > 0 || input.warnings > 0 {
            return Self {
                kind: LspPillKind::Issues,
                server_name,
                fault_reason: None,
                label_key: "statusbar-lsp-issues",
                tooltip_key: "statusbar-lsp-issues-tip",
                error_count: input.errors,
                warning_count: input.warnings,
            };
        }
        Self {
            kind: LspPillKind::Ready,
            server_name,
            fault_reason: None,
            label_key: "statusbar-lsp-ready",
            tooltip_key: "statusbar-lsp-ready-tip",
            error_count: 0,
            warning_count: 0,
        }
    }
}
