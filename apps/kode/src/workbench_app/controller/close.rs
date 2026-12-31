// @author kongweiguang
#![deny(unsafe_code)]

//! Unified, non-destructive close negotiation across every workbench domain.

use std::collections::{BTreeMap, BTreeSet};

use kode_buffer::SavePhase;
use kode_core::services::{
    CloseBlocker, CloseBlockerCategory, CloseNegotiationReport, DocumentId, DocumentRegistry,
    SaveStatusRecord,
};
use kpui::CloseDecision;

use super::KodeWorkbench;

impl KodeWorkbench {
    /// Deterministically cancels and joins owned background workers before process exit.
    pub(crate) fn shutdown_for_exit(&mut self) {
        self.stop_workspace_watcher();
        self.w8.quick_open_index.shutdown_for_exit();
        self.w8.sparse_indexer.cancel_all();
        self.explorer.unmount();
        self.editor.shutdown_for_exit();
        self.git.shutdown_for_exit();
        self.search.unmount();
        self.lsp_auto.shutdown_for_exit();
    }

    /// Collects all four close blocker categories without dropping buffers or terminals.
    #[allow(
        clippy::too_many_lines,
        reason = "One pass collects every blocker category from the registry."
    )]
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
                let name = dirty_document_display_name(entry);
                dirty_documents.push(CloseBlocker::new(
                    CloseBlockerCategory::DirtyDocument,
                    Some(document_id),
                    Some(resource_id),
                    crate::workbench_app::i18n::tr_args(
                        "common-close-dirty-views",
                        &[
                            ("name", kode_core::i18n::ArgValue::Str(&name)),
                            (
                                "count",
                                kode_core::i18n::ArgValue::Int(entry.view_count() as i64),
                            ),
                        ],
                    ),
                ));
            }
            if publication_ids.contains(&document_id) || save_phase_pending(buffer.save_phase()) {
                let detail = self.save_issues.get(&document_id).map_or_else(
                    || {
                        let detail = format!("{:?}", buffer.save_phase());
                        crate::workbench_app::i18n::tr_args(
                            "common-close-save-phase",
                            &[("detail", kode_core::i18n::ArgValue::Str(&detail))],
                        )
                    },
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
                        crate::workbench_app::i18n::tr_args(
                            "common-close-wal-lag",
                            &[
                                (
                                    "old",
                                    kode_core::i18n::ArgValue::Int(
                                        buffer.durable_revision().raw() as i64
                                    ),
                                ),
                                (
                                    "new",
                                    kode_core::i18n::ArgValue::Int(
                                        buffer.queued_revision().raw() as i64
                                    ),
                                ),
                            ],
                        ),
                    ),
                );
            }
        }
        let mut publication_blockers: Vec<CloseBlocker> = publications.into_values().collect();
        for detail in self.in_flight_branch_op_blockers() {
            publication_blockers.push(CloseBlocker::new(
                CloseBlockerCategory::PendingPublication,
                None,
                None,
                crate::workbench_app::i18n::tr_args(
                    "git-op-running-bg",
                    &[("op", kode_core::i18n::ArgValue::Str(&detail))],
                ),
            ));
        }
        CloseNegotiationReport::new(
            dirty_documents,
            publication_blockers,
            self.active_terminal_blockers(),
            wal_writes.into_values().collect(),
        )
    }

    /// Collects one blocker per terminal session requiring confirmation under user policy.
    fn active_terminal_blockers(&self) -> Vec<CloseBlocker> {
        self.terminal
            .active_close_blockers()
            .into_iter()
            .map(|summary| {
                CloseBlocker::new(CloseBlockerCategory::ActiveTerminal, None, None, {
                    let id_s = summary.id().raw().to_string();
                    let detail = format!("{:?}", summary.state());
                    crate::workbench_app::i18n::tr_args(
                        "common-close-terminal-active",
                        &[
                            ("id", kode_core::i18n::ArgValue::Str(&id_s)),
                            ("detail", kode_core::i18n::ArgValue::Str(&detail)),
                        ],
                    )
                })
            })
            .collect()
    }

    /// Stores every veto report and allows only clean or explicitly approved close.
    pub(crate) fn resolve_close(&mut self, approved: bool) -> CloseDecision {
        // A window-level close supersedes any single-tab prompt that was open.
        self.w8.pending_close_tab = None;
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
        self.w8.pending_close_tab = None;
    }

    /// Revalidates blockers against the retained report before allowing approved destruction.
    ///
    /// If any new blocker appeared after the user was prompted, refreshes the report and vetoes.
    pub(crate) fn approve_pending_close(&mut self) -> CloseDecision {
        // E0-002: a pending single-tab prompt closes just that tab and never the window.
        if let Some(view_id) = self.w8.pending_close_tab {
            let doc_id = self.registry.view(view_id).map(|view| view.document_id());
            if let Some(doc_id) = doc_id {
                let report = self.evaluate_close_for_document(doc_id);
                if !report.is_clean() {
                    self.pending_close_report = Some(report);
                    return CloseDecision::Veto;
                }
            }
            self.cancel_pending_close();
            let _ = self.close_view(view_id);
            self.sync_split_layout();
            return CloseDecision::Veto;
        }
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

    /// Revalidates blockers, persists discard barriers through each affected buffer's live
    /// recovery stream, and approves destruction only after every barrier succeeds.
    pub(crate) fn discard_and_approve_close(&mut self) -> Result<CloseDecision, String> {
        // E0-002: discard only the pending tab; a Veto here prevents any window-close effect.
        if self.w8.pending_close_tab.is_some() {
            let _ = self.discard_pending_close_tab()?;
            return Ok(CloseDecision::Veto);
        }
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
        let affected_ids = collect_discard_document_ids(&self.registry, &current);
        // Keep the full registry, untitled/Welcome buffers, split views, and undo history intact
        // until every owned recovery stream has durably recorded its discard barrier.
        let mut attempted_ids = Vec::new();
        let mut first_error = None;
        for doc_id in &affected_ids {
            let Some(entry) = self.registry.document_mut(*doc_id) else {
                continue;
            };
            // Track the participant before calling discard so a partial failure (stopped worker,
            // durable discard intent, or failed WAL cleanup) is also rolled back.
            attempted_ids.push(*doc_id);
            if let Err(error) = entry.buffer_mut().discard_recovery() {
                first_error = Some(format!("recovery discard barrier failed: {error}"));
                break;
            }
        }
        if let Some(error) = first_error {
            // Roll back every attempted buffer (including the failed participant) so live
            // recovery, crash recoverability, and ordinary `save()` remain functional.
            let mut restore_errors = Vec::new();
            for doc_id in attempted_ids {
                if let Some(entry) = self.registry.document_mut(doc_id)
                    && let Err(restore_err) =
                        entry.buffer_mut().restore_recovery_after_aborted_discard()
                {
                    restore_errors.push(format!("doc {}: {restore_err}", doc_id.raw()));
                }
            }
            self.pending_close_report = Some(current);
            if restore_errors.is_empty() {
                return Err(error);
            }
            return Err(format!(
                "{error}; recovery restore also failed ({})",
                restore_errors.join(", ")
            ));
        }
        for doc_id in &affected_ids {
            self.save_issues.remove(doc_id);
            #[cfg(test)]
            self.forced_pending_wal.remove(doc_id);
        }
        // E0-017: record every discarded document and drop its hot-exit draft so a later session
        // save cannot resurrect the content the user explicitly chose not to keep.
        for doc_id in &affected_ids {
            self.w8.discarded_recovery.insert(*doc_id);
        }
        if let Some(dir) = super::session_host::default_sessions_dir() {
            self.purge_discarded_recovery(&dir, &affected_ids);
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
            let _ = self.normalize_document_for_save(doc_id)?;
            let (outcome, path) = {
                let tab = self
                    .registry
                    .document_mut(doc_id)
                    .ok_or_else(|| "dirty document state is unavailable".to_string())?;
                let path = tab.buffer().metadata().path().map(std::path::Path::to_path_buf);
                let outcome = tab
                    .buffer_mut()
                    .save()
                    .map_err(|error| format!("document save failed: {error}"))?;
                (outcome, path)
            };
            self.record_save_outcome(doc_id, resource_id, &outcome);
            if matches!(outcome, kode_buffer::SaveOutcome::Committed { .. }) {
                if let Some(entry) = self.undo_history.get_mut(&doc_id) {
                    entry.mark_saved();
                }
                if let Some(path) = path.as_deref() {
                    self.record_document_disk_stamp(doc_id, path);
                }
            }
            saved = saved.saturating_add(1);
        }
        if unsavable > 0 {
            return Err(crate::workbench_app::i18n::tr_args(
                "common-close-unsavable-tabs",
                &[("count", kode_core::i18n::ArgValue::Int(unsavable as i64))],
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

/// Collects document IDs affected by dirty, publication, or WAL close blockers.
fn collect_discard_document_ids(
    registry: &DocumentRegistry,
    report: &CloseNegotiationReport,
) -> Vec<DocumentId> {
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
    for entry in registry.documents() {
        if entry.buffer().is_dirty() {
            affected.insert(entry.document_id());
        }
    }
    affected.into_iter().collect()
}

/// Extracts a concise filename or fallback label for user-facing close confirmation rows.
fn dirty_document_display_name(entry: &kode_core::services::DocumentEntry) -> String {
    let raw = entry.display_path().trim();
    if raw.is_empty() {
        return format!("#{}", entry.document_id().raw());
    }
    raw.rsplit(['/', '\\'])
        .next()
        .filter(|part| !part.is_empty())
        .unwrap_or(raw)
        .to_owned()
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

mod tab_close;
#[cfg(test)]
mod tests;
