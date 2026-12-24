// @author kongweiguang
#![deny(unsafe_code)]

//! Unified, non-destructive close negotiation across every workbench domain.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use kode_buffer::{RecoveryError, RecoveryId, RecoveryStream, SavePhase};
use kode_core::services::{
    CloseBlocker, CloseBlockerCategory, CloseNegotiationReport, DocumentId, DocumentRegistry,
    SaveStatusRecord,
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
        CloseNegotiationReport::new(
            dirty_documents,
            publications.into_values().collect(),
            self.active_terminal_blockers(),
            wal_writes.into_values().collect(),
        )
    }

    /// Collects one blocker per running, starting, or uncertain terminal session.
    ///
    /// Exited and failed sessions never veto close negotiation.
    fn active_terminal_blockers(&self) -> Vec<CloseBlocker> {
        self.terminal
            .running_close_blockers()
            .into_iter()
            .map(|summary| {
                CloseBlocker::new(
                    CloseBlockerCategory::ActiveTerminal,
                    None,
                    None,
                    format!(
                        "Terminal session {} ({:?}) is still active or uncertain.",
                        summary.id().raw(),
                        summary.state()
                    ),
                )
            })
            .collect()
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

    /// Revalidates blockers against the retained report before allowing approved destruction.
    ///
    /// If any new blocker appeared after the user was prompted, refreshes the report and vetoes.
    pub(crate) fn approve_pending_close(&mut self) -> CloseDecision {
        let current = self.evaluate_close();
        if current.is_clean() {
            self.cancel_pending_close();
            return CloseDecision::Allow;
        }
        let Some(retained) = self.pending_close_report().cloned() else {
            self.pending_close_report = Some(current);
            return CloseDecision::Veto;
        };
        if has_new_blockers(&retained, &current) {
            self.pending_close_report = Some(current);
            return CloseDecision::Veto;
        }
        self.cancel_pending_close();
        CloseDecision::Allow
    }

    /// Revalidates blockers, persists discard barriers for every affected recovery stream,
    /// and approves destruction only after every barrier succeeds.
    pub(crate) fn discard_and_approve_close(&mut self) -> Result<CloseDecision, String> {
        let current = self.evaluate_close();
        if current.is_clean() {
            self.cancel_pending_close();
            return Ok(CloseDecision::Allow);
        }
        let Some(retained) = self.pending_close_report().cloned() else {
            self.pending_close_report = Some(current);
            return Ok(CloseDecision::Veto);
        };
        if has_new_blockers(&retained, &current) {
            self.pending_close_report = Some(current);
            return Ok(CloseDecision::Veto);
        }
        let plan = collect_discard_targets(&self.registry, &current)?;
        if plan.is_empty() {
            self.cancel_pending_close();
            return Ok(CloseDecision::Allow);
        }
        // Keep the full registry, untitled/Welcome buffers, split views, and undo history intact
        // until every owned recovery stream has durably recorded its discard barrier.
        let discard_result = persist_discard_barriers(&plan);
        if let Err(error) = discard_result {
            self.pending_close_report = Some(current);
            return Err(error);
        }
        for target in &plan {
            self.save_issues.remove(&target.document_id);
            #[cfg(test)]
            self.forced_pending_wal.remove(&target.document_id);
        }
        self.cancel_pending_close();
        Ok(CloseDecision::Allow)
    }

    /// Saves every dirty file-backed document, reporting unsavable Welcome/Untitled tabs clearly.
    pub(crate) fn save_dirty_file_backed_documents(&mut self) -> Result<usize, String> {
        let targets: Vec<(DocumentId, kode_core::services::ResourceId, bool)> = self
            .registry
            .documents()
            .filter(|entry| entry.buffer().is_dirty())
            .map(|entry| {
                (
                    entry.document_id(),
                    entry.resource_id(),
                    entry.buffer().metadata().path().is_some(),
                )
            })
            .collect();
        let mut saved = 0_usize;
        let mut unsavable = 0_usize;
        for (doc_id, resource_id, file_backed) in targets {
            if !file_backed {
                unsavable = unsavable.saturating_add(1);
                continue;
            }
            let outcome = {
                let tab = self
                    .registry
                    .document_mut(doc_id)
                    .ok_or_else(|| "dirty document state is unavailable".to_string())?;
                tab.buffer_mut()
                    .save()
                    .map_err(|error| format!("document save failed: {error}"))?
            };
            self.record_save_outcome(doc_id, resource_id, &outcome);
            saved = saved.saturating_add(1);
        }
        if unsavable > 0 {
            return Err(format!(
                "{unsavable} untitled or Welcome tab(s) cannot be saved automatically; discard or cancel"
            ));
        }
        Ok(saved)
    }

    /// Returns whether any dirty document lacks a filesystem path (Welcome or Untitled).
    pub(crate) fn has_unsavable_dirty_documents(&self) -> bool {
        self.registry
            .documents()
            .any(|entry| entry.buffer().is_dirty() && entry.buffer().metadata().path().is_none())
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
    pub(crate) const fn document_registry(&self) -> &DocumentRegistry {
        &self.registry
    }

    /// Injects a deterministic WAL blocker for close-negotiation fault acceptance.
    #[cfg(test)]
    pub(crate) fn force_pending_wal_for_test(&mut self, document_id: DocumentId) {
        self.forced_pending_wal.insert(document_id);
    }
}

/// Returns whether `current` introduces any blocker category count not in `retained`.
fn has_new_blockers(retained: &CloseNegotiationReport, current: &CloseNegotiationReport) -> bool {
    current.dirty_documents().len() > retained.dirty_documents().len()
        || current.pending_publications().len() > retained.pending_publications().len()
        || current.active_terminals().len() > retained.active_terminals().len()
        || current.pending_wal_writes().len() > retained.pending_wal_writes().len()
        || current.dirty_documents().iter().any(|blocker| {
            !retained
                .dirty_documents()
                .iter()
                .any(|old| old.document_id() == blocker.document_id())
        })
        || current.pending_publications().iter().any(|blocker| {
            !retained
                .pending_publications()
                .iter()
                .any(|old| old.document_id() == blocker.document_id())
        })
        || current.pending_wal_writes().iter().any(|blocker| {
            !retained
                .pending_wal_writes()
                .iter()
                .any(|old| old.document_id() == blocker.document_id())
        })
        || current.active_terminals().iter().any(|blocker| {
            !retained
                .active_terminals()
                .iter()
                .any(|old| old.detail() == blocker.detail())
        })
}

/// Captured identity of one file-backed recovery stream owned by an approved document.
struct DiscardTarget {
    document_id: DocumentId,
    buffer_id: kode_buffer::DocumentId,
    path: PathBuf,
    recovery_id: RecoveryId,
}

/// Flushes affected documents and captures only exact owned `RecoveryId` values.
///
/// Fails closed if any affected file-backed document cannot prove ownership of its stream.
fn collect_discard_targets(
    registry: &DocumentRegistry,
    report: &CloseNegotiationReport,
) -> Result<Vec<DiscardTarget>, String> {
    let mut affected = BTreeSet::new();
    for blocker in report
        .dirty_documents()
        .iter()
        .chain(report.pending_publications())
        .chain(report.pending_wal_writes())
    {
        if let Some(doc_id) = blocker.document_id() {
            affected.insert(doc_id);
        }
    }
    let mut targets = Vec::new();
    for entry in registry.documents() {
        let Some(path) = entry.buffer().metadata().path().map(Path::to_path_buf) else {
            continue;
        };
        if !affected.contains(&entry.document_id()) && !entry.buffer().is_dirty() {
            continue;
        }
        entry
            .buffer()
            .flush_recovery()
            .map_err(|error| format!("recovery flush before discard failed: {error}"))?;
        let recovery_id = entry
            .buffer()
            .recovery_path()
            .map_err(|error| format!("recovery path lookup failed: {error}"))?
            .and_then(|wal_path| parse_recovery_id_from_wal(&wal_path))
            .ok_or_else(|| {
                format!(
                    "cannot prove recovery stream ownership for document {}; close vetoed",
                    entry.document_id().raw()
                )
            })?;
        targets.push(DiscardTarget {
            document_id: entry.document_id(),
            buffer_id: entry.buffer().id(),
            path,
            recovery_id,
        });
    }
    Ok(targets)
}

/// Extracts the `RecoveryId` prefix from `<recovery_id>.gen-<n>.wal`.
fn parse_recovery_id_from_wal(wal_path: &Path) -> Option<RecoveryId> {
    let name = wal_path.file_name()?.to_str()?;
    let (hex, _) = name.split_once(".gen-")?;
    hex.parse::<RecoveryId>().ok()
}

/// Persists durable discard barriers strictly on the exact `RecoveryId` owned by each document.
///
/// Never runs discovery sweeps so another instance's crashed recovery journal is never erased.
fn persist_discard_barriers(targets: &[DiscardTarget]) -> Result<(), String> {
    for target in targets {
        discard_one_stream(&target.path, target.buffer_id, target.recovery_id)?;
    }
    Ok(())
}

/// Opens one owned recovery stream and writes a durable discard barrier before cleaning its WAL file.
fn discard_one_stream(
    path: &Path,
    buffer_id: kode_buffer::DocumentId,
    recovery_id: RecoveryId,
) -> Result<(), String> {
    match RecoveryStream::open(path, buffer_id, recovery_id) {
        Ok(stream) => stream
            .discard()
            .map(|_| ())
            .map_err(|error| format!("recovery discard barrier failed: {error}")),
        Err(RecoveryError::Discarded) => Ok(()),
        Err(RecoveryError::StreamLocked(_)) => Err(
            "cannot discard recovery stream while the buffer retains its lock; close vetoed to preserve unsaved state"
                .to_string(),
        ),
        Err(error) => Err(format!("recovery stream open for discard failed: {error}")),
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
