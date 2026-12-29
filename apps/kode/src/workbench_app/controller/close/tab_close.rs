// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "Tab-close negotiation API is exercised by unit tests and called from the guard path."
)]

//! E0-002: canonical per-tab close negotiation.
//!
//! A dirty tab must never be closed silently. Every user-initiated tab close (the tab `x`, the
//! active-tab shortcut, the tab context menu, and quick-open) funnels through
//! [`KodeWorkbench::request_close_view`], which raises the same unsaved-change blocker used for a
//! window close and keeps the document alive until the user explicitly saves or discards.

use kode_core::services::{
    CloseBlocker, CloseBlockerCategory, CloseNegotiationReport, DocumentEntry, DocumentId, ViewId,
};

use super::super::KodeWorkbench;
use super::super::split_groups::EditorGroupId;
use super::{dirty_document_display_name, save_phase_pending};

impl KodeWorkbench {
    /// Returns the dirty tab currently awaiting an explicit save/discard decision, if any.
    pub(crate) fn pending_close_tab(&self) -> Option<ViewId> {
        self.w8.pending_close_tab
    }

    /// Raises the canonical unsaved-change blocker for a dirty last view, otherwise closes it.
    ///
    /// Returns `true` when a prompt was raised (the view stays open) and `false` when the view was
    /// actually closed (either it was clean or another view still owns the document).
    pub(crate) fn request_close_view(&mut self, view_id: ViewId) -> Result<bool, String> {
        let Some(entry) = self
            .registry
            .view(view_id)
            .and_then(|view| self.registry.document(view.document_id()))
        else {
            // Unknown view: fall back to the ordinary close path which surfaces the real error.
            self.cancel_pending_close();
            self.close_view(view_id)?;
            return Ok(false);
        };
        let doc_id = entry.document_id();
        // Closing one of several views never discards the document, so it can close immediately.
        if self.registry.views_for_document(doc_id).len() > 1 {
            self.cancel_pending_close();
            self.close_view_in_split_group(self.group_or_primary(view_id), view_id)?;
            return Ok(false);
        }
        let report = self.evaluate_close_for_document(doc_id);
        if report.is_clean() {
            self.cancel_pending_close();
            self.close_view(view_id)?;
            self.sync_split_layout();
            return Ok(false);
        }
        self.w8.pending_close_tab = Some(view_id);
        self.pending_close_report = Some(report);
        Ok(true)
    }

    /// Closes a view found in a specific split group, raising the blocker for a dirty last view.
    pub(crate) fn request_close_view_in_group(
        &mut self,
        group: EditorGroupId,
        view_id: ViewId,
    ) -> Result<bool, String> {
        let last = self
            .registry
            .view(view_id)
            .map(|view| view.document_id())
            .is_some_and(|doc_id| self.registry.views_for_document(doc_id).len() <= 1);
        if last {
            return self.request_close_view(view_id);
        }
        self.cancel_pending_close();
        self.close_view_in_split_group(group, view_id)?;
        Ok(false)
    }

    /// Closes the active tab through the canonical blocker.
    pub(crate) fn request_close_active_tab(&mut self) -> bool {
        let Some(view_id) = self.active_view_id() else {
            return false;
        };
        let _ = self.request_close_view(view_id);
        true
    }

    /// Saves the pending dirty tab and closes it only when it is genuinely clean afterwards.
    ///
    /// Returns `Ok(true)` on close, `Ok(false)` when the document still carries unsaved work (so
    /// the blocker stays up), and `Err` when the save itself failed.
    pub(crate) fn save_pending_close_tab(&mut self) -> Result<bool, String> {
        let Some(view_id) = self.w8.pending_close_tab else {
            return Ok(false);
        };
        let Some(doc_id) = self.registry.view(view_id).map(|view| view.document_id()) else {
            self.cancel_pending_close();
            return Ok(true);
        };
        let target = self.registry.document(doc_id).map(|entry| {
            (
                entry.resource_id(),
                entry.buffer().is_dirty(),
                entry.buffer().metadata().path().is_some(),
            )
        });
        let Some((resource_id, dirty, file_backed)) = target else {
            self.cancel_pending_close();
            return Ok(true);
        };
        if dirty && !file_backed {
            // Untitled/Welcome cannot be saved automatically; keep the blocker for explicit discard.
            self.pending_close_report = Some(self.evaluate_close_for_document(doc_id));
            return Ok(false);
        }
        if dirty && self.save_document_atomic_if_encoded(doc_id)?.is_none() {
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
            if let Some(path) = self.registry.document(doc_id).and_then(|tab| {
                tab.buffer()
                    .metadata()
                    .path()
                    .map(std::path::Path::to_path_buf)
            }) {
                self.record_document_disk_stamp(doc_id, &path);
            }
            if let Some(entry) = self.undo_history.get_mut(&doc_id) {
                entry.mark_saved();
            }
        }
        let refreshed = self.evaluate_close_for_document(doc_id);
        if !refreshed.is_clean() {
            self.pending_close_report = Some(refreshed);
            return Ok(false);
        }
        self.cancel_pending_close();
        self.close_view(view_id)?;
        self.sync_split_layout();
        Ok(true)
    }

    /// Scopes unsavability to `pending_close_tab` during single-tab close so unrelated dirty
    /// Untitled or Welcome tabs never disable Save & Close on a file-backed tab.
    pub(crate) fn has_unsavable_dirty_for_close(&self) -> bool {
        if let Some(view_id) = self.w8.pending_close_tab {
            return self
                .registry
                .view(view_id)
                .and_then(|view| self.registry.document(view.document_id()))
                .is_some_and(|entry| {
                    entry.buffer().is_dirty() && entry.buffer().metadata().path().is_none()
                });
        }
        self.has_unsavable_dirty_documents()
    }

    /// Discards the pending dirty tab: persists a recovery barrier, clears drafts, then closes it.
    pub(crate) fn discard_pending_close_tab(&mut self) -> Result<bool, String> {
        let Some(view_id) = self.w8.pending_close_tab else {
            return Ok(false);
        };
        let Some(doc_id) = self.registry.view(view_id).map(|view| view.document_id()) else {
            self.cancel_pending_close();
            return Ok(true);
        };
        if let Some(entry) = self.registry.document_mut(doc_id)
            && let Err(error) = entry.buffer_mut().discard_recovery()
        {
            self.pending_close_report = Some(self.evaluate_close_for_document(doc_id));
            return Err(format!("recovery discard barrier failed: {error}"));
        }
        self.w8.discarded_recovery.insert(doc_id);
        if let Some(dir) = super::super::session_host::default_sessions_dir() {
            self.purge_discarded_recovery(&dir, &[doc_id]);
        }
        self.save_issues.remove(&doc_id);
        #[cfg(test)]
        self.forced_pending_wal.remove(&doc_id);
        self.cancel_pending_close();
        self.close_view(view_id)?;
        self.sync_split_layout();
        Ok(true)
    }

    /// Builds the unsaved-change report scoped to exactly one document for a single-tab close.
    pub(crate) fn evaluate_close_for_document(
        &self,
        document_id: DocumentId,
    ) -> CloseNegotiationReport {
        let Some(entry) = self.registry.document(document_id) else {
            return CloseNegotiationReport::new(Vec::new(), Vec::new(), Vec::new(), Vec::new());
        };
        let (dirty, publication, wal) = self.document_blockers(entry);
        CloseNegotiationReport::new(
            dirty.into_iter().collect(),
            publication.into_iter().collect(),
            Vec::new(),
            wal.into_iter().collect(),
        )
    }

    /// Produces the three per-document close blockers shared with the window-close path.
    pub(super) fn document_blockers(
        &self,
        entry: &DocumentEntry,
    ) -> (
        Option<CloseBlocker>,
        Option<CloseBlocker>,
        Option<CloseBlocker>,
    ) {
        let document_id = entry.document_id();
        let resource_id = entry.resource_id();
        let buffer = entry.buffer();
        let dirty = buffer.is_dirty().then(|| {
            let name = dirty_document_display_name(entry);
            CloseBlocker::new(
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
            )
        });
        let publication = (self.save_issues.contains_key(&document_id)
            || save_phase_pending(buffer.save_phase()))
        .then(|| {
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
            CloseBlocker::new(
                CloseBlockerCategory::PendingPublication,
                Some(document_id),
                Some(resource_id),
                detail,
            )
        });
        #[cfg(test)]
        let forced_wal = self.forced_pending_wal.contains(&document_id);
        #[cfg(not(test))]
        let forced_wal = false;
        let wal_pending = forced_wal
            || buffer.queued_revision().raw() > buffer.durable_revision().raw()
            || buffer.checkpoint_degraded();
        let wal = wal_pending.then(|| {
            CloseBlocker::new(
                CloseBlockerCategory::PendingWalWrite,
                Some(document_id),
                Some(resource_id),
                crate::workbench_app::i18n::tr_args(
                    "common-close-wal-lag",
                    &[
                        (
                            "old",
                            kode_core::i18n::ArgValue::Int(buffer.durable_revision().raw() as i64),
                        ),
                        (
                            "new",
                            kode_core::i18n::ArgValue::Int(buffer.queued_revision().raw() as i64),
                        ),
                    ],
                ),
            )
        });
        (dirty, publication, wal)
    }

    /// Resolves the split group owning `view_id`, falling back to the active/primary group.
    fn group_or_primary(&self, view_id: ViewId) -> EditorGroupId {
        self.split_layout()
            .group_for_view(view_id)
            .unwrap_or(EditorGroupId::Primary)
    }
}
