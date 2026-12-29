// @author kongweiguang
#![deny(unsafe_code)]

//! Concurrent multi-language LSP session pool keyed by `(server_name, project_root)`.
//!
//! Keeps multiple language servers alive simultaneously across tab switches (for example
//! `rust-analyzer` alongside `typescript-language-server` or `vscode-json-language-server`)
//! so switching between `.rs`, `.ts`, and `.json` tabs never restarts an already-ready server.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::LspIntegration;

impl LspIntegration {
    /// Returns the negotiated completion trigger characters from the initialized server.
    #[allow(dead_code, reason = "Gate 3 wiring: sync server triggers to LspBridge")]
    #[must_use]
    pub(crate) fn completion_triggers(&self) -> Vec<char> {
        self.session.completion_triggers()
    }

    /// Returns the negotiated signature-help trigger characters from the initialized server.
    #[allow(dead_code, reason = "Gate 3 wiring: sync server triggers to LspBridge")]
    #[must_use]
    pub(crate) fn signature_triggers(&self) -> Vec<char> {
        self.session.signature_triggers()
    }

    /// Returns whether the initialized server supports `workspace/executeCommand`.
    #[allow(dead_code, reason = "Gate 3 wiring: guard executeCommand dispatch")]
    #[must_use]
    pub(crate) fn supports_execute_command(&self) -> bool {
        self.session.supports_execute_command()
    }

    /// Returns command IDs declared in `executeCommandProvider.commands`.
    #[allow(dead_code, reason = "Gate 3 wiring: validate executeCommand ids")]
    #[must_use]
    pub(crate) fn execute_commands(&self) -> Vec<String> {
        self.session.execute_commands()
    }

    /// Returns the negotiated `textDocumentSync` kind.
    #[allow(dead_code, reason = "Gate 3 wiring: inspect server sync mode")]
    #[must_use]
    pub(crate) fn sync_kind(&self) -> kode_lsp::TextDocumentSyncKind {
        self.session.sync_kind()
    }

    /// Returns exact active diagnostics covering `(line_0based, col_byte)`.
    #[allow(dead_code, reason = "Gate 3 wiring: pass active diagnostics to codeAction/hover")]
    #[must_use]
    pub(crate) fn active_diagnostics_at(
        &self,
        line_0based: usize,
        col_byte: usize,
    ) -> Vec<kode_lsp::Diagnostic> {
        let Some(stamp) = self.active_stamp else {
            return Vec::new();
        };
        let Some((_, diagnostics, _)) = self.diagnostics.snapshot(stamp.document_id, stamp) else {
            return Vec::new();
        };
        kode_lsp::diagnostics_at_position(&diagnostics, line_0based, col_byte)
            .into_iter()
            .cloned()
            .collect()
    }

    /// Stacks active diagnostics with optional LSP hover results into a unified hover card model.
    #[allow(dead_code, reason = "Gate 3 wiring: stacked diagnostic hover card")]
    #[must_use]
    pub(crate) fn format_hover_card_at(
        &self,
        hover: Option<&kode_lsp::HoverResult>,
        line_0based: usize,
        col_byte: usize,
    ) -> Option<kode_lsp::HoverCardModel> {
        let diags = self.active_diagnostics_at(line_0based, col_byte);
        let refs: Vec<&kode_lsp::Diagnostic> = diags.iter().collect();
        kode_lsp::format_hover_card(hover, &refs)
    }

    /// Returns all active diagnostics for the current document stamp.
    #[allow(dead_code, reason = "Gate 3 wiring: exact diagnostic squiggle source")]
    #[must_use]
    pub(crate) fn active_diagnostics(&self) -> Vec<kode_lsp::Diagnostic> {
        let Some(stamp) = self.active_stamp else {
            return Vec::new();
        };
        self.diagnostics
            .snapshot(stamp.document_id, stamp)
            .map_or_else(Vec::new, |(_, list, _)| list)
    }
}

/// Pooling key identifying one live language server process inside a monorepo or workspace.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct LspPoolKey {
    /// Logical server identifier (for example `"rust-analyzer"` or `"typescript-language-server"`).
    pub(crate) server_name: String,
    /// Normalized project root where this server was initialized.
    pub(crate) project_root: PathBuf,
}

impl LspPoolKey {
    /// Creates a normalized pool key so equivalent paths share one server instance.
    #[must_use]
    pub(crate) fn new(server_name: impl Into<String>, project_root: &Path) -> Self {
        let canonical = normalize_pool_root(project_root);
        Self {
            server_name: server_name.into(),
            project_root: canonical,
        }
    }
}

/// Concurrent pool of parked [`LspIntegration`] sessions keyed by `(server_name, project_root)`.
#[derive(Debug, Default)]
pub(crate) struct LspHubPool {
    sessions: BTreeMap<LspPoolKey, LspIntegration>,
    active_key: Option<LspPoolKey>,
}

impl LspHubPool {
    /// Creates an empty pool with no active server.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns the key of the server currently checked out into the workbench slot, if any.
    #[must_use]
    pub(crate) const fn active_key(&self) -> Option<&LspPoolKey> {
        self.active_key.as_ref()
    }

    /// Sets the key representing the server currently checked out into the workbench slot.
    pub(crate) fn set_active_key(&mut self, key: Option<LspPoolKey>) {
        self.active_key = key;
    }

    /// Returns whether a live running session is parked under `key`.
    #[must_use]
    pub(crate) fn has_running(&self, key: &LspPoolKey) -> bool {
        self.sessions
            .get(key)
            .is_some_and(LspIntegration::is_external_running)
    }

    /// Parks `current` under `current_key` and checks out a running session for `target_key`.
    ///
    /// Returns `Some(target_session)` on a zero-restart cache hit, leaving `current` alive and
    /// parked inside the pool. Returns `None` if `target_key` is not currently parked or ready.
    pub(crate) fn swap_to_parked(
        &mut self,
        target_key: &LspPoolKey,
        current: LspIntegration,
    ) -> Option<LspIntegration> {
        if !self.has_running(target_key) {
            self.park_if_running(current);
            return None;
        }
        let target = self.sessions.remove(target_key)?;
        self.park_if_running(current);
        self.active_key = Some(target_key.clone());
        Some(target)
    }

    /// Parks `integration` under the current `active_key` without stopping its process.
    pub(crate) fn park_if_running(&mut self, integration: LspIntegration) {
        if let Some(key) = self.active_key.take() {
            if integration.is_external_running() {
                // Keep the previously active server alive so switching back is instant.
                self.sessions.insert(key, integration);
            } else {
                drop(integration);
            }
        } else {
            drop(integration);
        }
    }

    /// Parks an arbitrary newly initialized session under `key` (or replaces a dead entry).
    pub(crate) fn insert_parked(&mut self, key: LspPoolKey, integration: LspIntegration) {
        if let Some(mut old) = self.sessions.insert(key, integration) {
            old.stop_external_server();
        }
    }

    /// Removes and returns a parked session matching `key`, if present.
    pub(crate) fn take_parked(&mut self, key: &LspPoolKey) -> Option<LspIntegration> {
        self.sessions.remove(key)
    }

    /// Polls diagnostics on all parked servers so background errors stay up to date.
    pub(crate) fn poll_parked_diagnostics(&mut self) -> usize {
        let mut total = 0_usize;
        for session in self.sessions.values_mut() {
            total = total.saturating_add(session.poll_diagnostics());
        }
        total
    }

    /// Observes unexpected exits and shuts down idle parked servers cleanly.
    pub(crate) fn maintain_parked(&mut self, now: Instant) -> Vec<LspPoolKey> {
        let mut removed = Vec::new();
        let keys: Vec<LspPoolKey> = self.sessions.keys().cloned().collect();
        for key in keys {
            let dead_or_idle = self.sessions.get_mut(&key).is_some_and(|session| {
                if session.observe_session() {
                    return true;
                }
                session.poll_idle_shutdown(now)
            });
            if dead_or_idle {
                if let Some(mut session) = self.sessions.remove(&key) {
                    session.stop_external_server();
                }
                removed.push(key);
            }
        }
        removed
    }

    /// Gracefully stops and removes all parked servers (used on disable or workspace switch).
    pub(crate) fn stop_all(&mut self) {
        let sessions = std::mem::take(&mut self.sessions);
        for (_, mut session) in sessions {
            session.stop_external_server();
        }
        self.active_key = None;
    }

    /// Returns the number of currently parked server instances (excluding the active slot).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn parked_len(&self) -> usize {
        self.sessions.len()
    }
}

impl Drop for LspHubPool {
    /// Ensures parked child server processes shut down cleanly with the workbench.
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// Normalizes a project root path (canonicalizing when accessible and stripping Windows `\\?\`).
#[must_use]
pub(crate) fn normalize_pool_root(root: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let text = resolved.to_string_lossy().replace('\\', "/");
    let stripped = text
        .strip_prefix("//?/")
        .or_else(|| text.strip_prefix("//./"))
        .unwrap_or(&text);
    let normalized = stripped.trim_end_matches('/');
    if cfg!(windows) {
        PathBuf::from(normalized.to_ascii_lowercase())
    } else {
        PathBuf::from(normalized)
    }
}
