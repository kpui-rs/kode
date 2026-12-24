// @author kongweiguang
#![deny(unsafe_code)]

//! Unified, non-destructive close negotiation across every workbench domain.

use std::collections::{BTreeMap, BTreeSet};

use kode_buffer::SavePhase;
use kode_core::services::{
    CloseBlocker, CloseBlockerCategory, CloseNegotiationReport, DocumentId, SaveStatusRecord,
};
use kpui::CloseDecision;

use super::KodeWorkbench;

impl KodeWorkbench {
    /// Collects all four close blocker categories without dropping buffers or terminals.
    pub(crate) fn evaluate_close(&self) -> CloseNegotiationReport {
        let mut dirty_documents = Vec::new();
        let mut publications = BTreeMap::new();
        let mut wal_writes = BTreeMap::new();
        let publication_ids: BTreeSet<DocumentId> = self
            .pending_save_issues()
            .into_iter()
            .map(SaveStatusRecord::document_id)
            .collect();
        for entry in self.registry.documents() {
            let document_id = entry.document_id();
            let resource_id = entry.resource_id();
            let buffer = entry.buffer();
            if buffer.is_dirty() {
                dirty_documents.push(CloseBlocker::new(
                    CloseBlockerCategory::DirtyDocument,
                    Some(document_id),
                    Some(resource_id),
                    format!(
                        "Dirty document {} has {} owning view(s).",
                        document_id.raw(),
                        entry.view_count()
                    ),
                ));
            }
            if publication_ids.contains(&document_id) || save_phase_pending(buffer.save_phase()) {
                let detail = self.save_issues.get(&document_id).map_or_else(
                    || format!("Save is in {:?} phase.", buffer.save_phase()),
                    |record| record.notice().to_string(),
                );
                publications.insert(
                    document_id,
                    CloseBlocker::new(
                        CloseBlockerCategory::PendingPublication,
                        Some(document_id),
                        Some(resource_id),
                        detail,
                    ),
                );
            }
            #[cfg(test)]
            let forced_wal = self.forced_pending_wal.contains(&document_id);
            #[cfg(not(test))]
            let forced_wal = false;
            let wal_pending = forced_wal
                || buffer.queued_revision().raw() > buffer.durable_revision().raw()
                || buffer.checkpoint_degraded();
            if wal_pending {
                wal_writes.insert(
                    document_id,
                    CloseBlocker::new(
                        CloseBlockerCategory::PendingWalWrite,
                        Some(document_id),
                        Some(resource_id),
                        format!(
                            "WAL revision {} is not durable through revision {}.",
                            buffer.durable_revision().raw(),
                            buffer.queued_revision().raw()
                        ),
                    ),
                );
            }
        }
        let active_terminals = if self.terminal.is_open() {
            vec![CloseBlocker::new(
                CloseBlockerCategory::ActiveTerminal,
                None,
                None,
                "Terminal session is active or its exit state is uncertain.",
            )]
        } else {
            Vec::new()
        };
        CloseNegotiationReport::new(
            dirty_documents,
            publications.into_values().collect(),
            active_terminals,
            wal_writes.into_values().collect(),
        )
    }

    /// Stores every veto report and allows only clean or explicitly approved close.
    pub(crate) fn resolve_close(&mut self, approved: bool) -> CloseDecision {
        let report = self.evaluate_close();
        if report.is_clean() {
            self.cancel_pending_close();
            CloseDecision::Allow
        } else if approved {
            self.pending_close_report = Some(report);
            self.approve_pending_close()
        } else {
            self.pending_close_report = Some(report);
            CloseDecision::Veto
        }
    }

    /// Returns the complete report retained for the native close prompt.
    pub(crate) fn pending_close_report(&self) -> Option<&CloseNegotiationReport> {
        self.pending_close_report.as_ref()
    }

    /// Cancels only the pending prompt, leaving every workbench domain untouched.
    pub(crate) fn cancel_pending_close(&mut self) {
        self.pending_close_report = None;
    }

    /// Consumes an existing veto report before allowing its explicitly approved close.
    pub(crate) fn approve_pending_close(&mut self) -> CloseDecision {
        if self.pending_close_report().is_some() {
            self.cancel_pending_close();
            CloseDecision::Allow
        } else {
            self.resolve_close(false)
        }
    }

    /// Returns the latest fully reconciled save status for status UI and tests.
    pub(crate) fn last_save_status(&self) -> Option<&SaveStatusRecord> {
        self.last_save_status.as_ref()
    }

    /// Returns only unresolved publication records, never settled or aborted notices.
    pub(crate) fn pending_save_issues(&self) -> Vec<&SaveStatusRecord> {
        self.save_issues.values().collect()
    }

    /// Clears an unresolved publication only after explicit reconciliation by the host.
    pub(crate) fn resolve_publication_issue(&mut self, document_id: DocumentId) {
        self.save_issues.remove(&document_id);
    }

    /// Returns whether an edit is waiting for an explicit Git refresh boundary.
    #[cfg(test)]
    pub(crate) const fn git_refresh_dirty(&self) -> bool {
        self.git_refresh_dirty
    }

    /// Returns the latest non-fatal Git refresh notice for acceptance and diagnostics.
    #[cfg(test)]
    pub(crate) fn last_git_warning(&self) -> Option<&str> {
        self.git.last_warning()
    }

    /// Exposes the authoritative registry to headless acceptance checks.
    #[cfg(test)]
    pub(crate) const fn document_registry(&self) -> &kode_core::services::DocumentRegistry {
        &self.registry
    }

    /// Injects a deterministic WAL blocker for close-negotiation fault acceptance.
    #[cfg(test)]
    pub(crate) fn force_pending_wal_for_test(&mut self, document_id: DocumentId) {
        self.forced_pending_wal.insert(document_id);
    }
}

/// Returns whether a buffer save phase still requires publication reconciliation.
fn save_phase_pending(phase: SavePhase) -> bool {
    matches!(
        phase,
        SavePhase::Preparing
            | SavePhase::Writing
            | SavePhase::Validating
            | SavePhase::Conflict
            | SavePhase::Publishing
            | SavePhase::Reconciling
            | SavePhase::Adopting
            | SavePhase::RemapPending
            | SavePhase::RecoveryRequired
    )
}
