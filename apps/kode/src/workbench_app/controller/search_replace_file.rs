// @author kongweiguang
#![deny(unsafe_code)]

//! Per-file atomic replace helper reusing the single-source `ReplacementTemplate` engine.

use std::collections::BTreeSet;

use kode_core::i18n::ArgValue;
use kode_core::search::{ReplaceReloadAction, SearchHit};
use kode_core::services::{DocumentId, ResourceKey};

use super::super::KodeWorkbench;
use super::{
    GlobalReplaceReport, ReplaceFileIssue, ReplaceMatchSpan, ReplacementTemplate, hit_byte_span,
};
use crate::search_panel::view_state::normalize_search_path;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::services::notifications::ToastSeverity;

type HitCoord = (String, u64, u64);

/// Result bundle `(report, reload_actions, replaced_hit_keys)` from per-file replace.
pub(crate) type ReplaceFileResult = (
    GlobalReplaceReport,
    Vec<ReplaceReloadAction>,
    Vec<HitCoord>,
);

struct UntitledEditItem {
    start: usize,
    end: usize,
    resolved: String,
    coord: HitCoord,
}

impl KodeWorkbench {
    /// Classifies toast severity and localized summary text for a per-file replace outcome.
    ///
    /// Inspects both `report` and `actions` so external skips or dirty-buffer conflicts never
    /// surface as a misleading `Success` toast reporting zero replaced matches.
    #[must_use]
    pub(crate) fn classify_replace_file_notice(
        report: &GlobalReplaceReport,
        actions: &[ReplaceReloadAction],
    ) -> (ToastSeverity, String) {
        let has_fail = !report.failed.is_empty()
            || actions
                .iter()
                .any(|a| matches!(a, ReplaceReloadAction::Failed { .. }));
        let has_warn = !report.skipped.is_empty()
            || actions.iter().any(|a| {
                matches!(
                    a,
                    ReplaceReloadAction::ConflictDirtyBuffer { .. }
                        | ReplaceReloadAction::SkippedExternalModified(_)
                )
            });
        if has_fail || has_warn {
            let sev = if has_fail {
                ToastSeverity::Error
            } else {
                ToastSeverity::Warning
            };
            let msg = tr_args(
                "search-summary-issues",
                &[
                    ("files", ArgValue::Int(report.replaced_files as i64)),
                    ("hits", ArgValue::Int(report.replaced_matches as i64)),
                    (
                        "skipped",
                        ArgValue::Int(report.skipped.len().max(usize::from(has_warn)) as i64),
                    ),
                    (
                        "failed",
                        ArgValue::Int(report.failed.len().max(usize::from(has_fail)) as i64),
                    ),
                ],
            );
            (sev, msg)
        } else if report.replaced_matches == 0 {
            (ToastSeverity::Info, tr("dialog-replace-no-matches"))
        } else {
            (
                ToastSeverity::Success,
                tr_args(
                    "search-summary-clean",
                    &[
                        ("files", ArgValue::Int(report.replaced_files as i64)),
                        ("hits", ArgValue::Int(report.replaced_matches as i64)),
                    ],
                ),
            )
        }
    }

    /// Replaces all non-dismissed search hits in `rel_path` atomically using `template`.
    ///
    /// Routes closed and clean open files through atomic disk CAS writes (reloading clean open
    /// buffers), dirty open buffers through a single undoable `EditTransaction`, and untitled
    /// documents through one in-memory undo step. Returns replaced `(path, line, column)` keys
    /// alongside the honest report and reload actions so the UI updates only confirmed hits.
    pub(crate) fn replace_file_hits_with_template(
        &mut self,
        rel_path: &str,
        dismissed_hits: &BTreeSet<(String, u64, u64)>,
        template: &ReplacementTemplate,
    ) -> Result<ReplaceFileResult, String> {
        let target_norm = normalize_search_path(rel_path);
        let hits: Vec<SearchHit> = self
            .search
            .hits()
            .iter()
            .filter(|h| {
                let norm = normalize_search_path(&h.path);
                norm == target_norm && !dismissed_hits.contains(&(norm, h.line, h.column))
            })
            .cloned()
            .collect();
        if hits.is_empty() {
            return Ok((GlobalReplaceReport::default(), Vec::new(), Vec::new()));
        }
        if let Some(doc_id) = self.find_untitled_doc_for_hit(rel_path) {
            return self.replace_untitled_file_hits(doc_id, &target_norm, &hits, template);
        }
        let disk_path = self.root.join(&hits[0].path);
        let text = std::fs::canonicalize(&disk_path)
            .ok()
            .and_then(|canon| {
                let key = ResourceKey::File(canon);
                self.registry
                    .document_for_key(&key)
                    .filter(|doc| doc.buffer().is_dirty())
                    .and_then(|doc| doc.buffer().read_text().ok())
            })
            .or_else(|| std::fs::read_to_string(&disk_path).ok())
            .ok_or_else(|| format!("unable to read target file: {}", hits[0].path))?;
        let mut pairs: Vec<(ReplaceMatchSpan, (String, u64, u64))> = Vec::new();
        for hit in &hits {
            if let Some((start, end)) = hit_byte_span(&text, hit) {
                pairs.push((
                    ReplaceMatchSpan {
                        start_byte: start,
                        end_byte: end,
                        expected_text: hit.matched_text.clone(),
                    },
                    (normalize_search_path(&hit.path), hit.line, hit.column),
                ));
            }
        }
        pairs.sort_by_key(|(s, _)| (s.start_byte, s.end_byte));
        pairs.dedup_by_key(|(s, _)| (s.start_byte, s.end_byte));
        if pairs.is_empty() {
            let skipped = vec![ReplaceReloadAction::SkippedExternalModified(
                hits[0].path.clone(),
            )];
            return Ok((GlobalReplaceReport::default(), skipped, Vec::new()));
        }
        let coords: Vec<(String, u64, u64)> = pairs.iter().map(|(_, c)| c.clone()).collect();
        let spans: Vec<ReplaceMatchSpan> = pairs.into_iter().map(|(s, _)| s).collect();
        let (snapshots, issues) = self.capture_global_replace_snapshots(
            self.w8.workspace_gen,
            vec![(hits[0].path.clone(), spans)],
        );
        if !issues.is_empty() || snapshots.is_empty() {
            let skipped = vec![ReplaceReloadAction::SkippedExternalModified(
                hits[0].path.clone(),
            )];
            return Ok((GlobalReplaceReport::default(), skipped, Vec::new()));
        }
        let (report, actions) =
            self.execute_confirmed_global_replace_actions_with_template(&snapshots, template);
        let replaced_coords = if report.replaced_matches > 0 {
            coords
        } else {
            Vec::new()
        };
        Ok((report, actions, replaced_coords))
    }

    /// Replaces all supplied hits inside an open untitled document as one atomic undo step.
    fn replace_untitled_file_hits(
        &mut self,
        doc_id: DocumentId,
        target_norm: &str,
        hits: &[SearchHit],
        template: &ReplacementTemplate,
    ) -> Result<ReplaceFileResult, String> {
        let Some(doc) = self.registry.document(doc_id) else {
            return Ok((GlobalReplaceReport::default(), Vec::new(), Vec::new()));
        };
        let Ok(text) = doc.buffer().read_text() else {
            return Ok((GlobalReplaceReport::default(), Vec::new(), Vec::new()));
        };
        let mut items: Vec<UntitledEditItem> = Vec::new();
        for hit in hits {
            if let Some((s, e)) = hit_byte_span(&text, hit) {
                items.push(UntitledEditItem {
                    start: s,
                    end: e,
                    resolved: template.resolve(&text[s..e]),
                    coord: (target_norm.to_owned(), hit.line, hit.column),
                });
            }
        }
        items.sort_by_key(|item| (item.start, item.end));
        items.dedup_by_key(|item| (item.start, item.end));
        if items.is_empty() {
            return Ok((GlobalReplaceReport::default(), Vec::new(), Vec::new()));
        }
        let coords: Vec<HitCoord> = items.iter().map(|item| item.coord.clone()).collect();
        let edits: Vec<(usize, usize, String)> = items
            .into_iter()
            .map(|item| (item.start, item.end, item.resolved))
            .collect();
        let mut report = GlobalReplaceReport::default();
        match self.apply_untitled_span_tx(doc_id, &edits) {
            Ok(()) => {
                self.clamp_doc_views_utf8(doc_id);
                self.request_analysis(doc_id);
                report.replaced_files = 1;
                report.replaced_matches = coords.len();
                Ok((
                    report,
                    vec![ReplaceReloadAction::ReloadedClean(hits[0].path.clone())],
                    coords,
                ))
            }
            Err(reason) => {
                report.failed.push(ReplaceFileIssue {
                    relative_path: hits[0].path.clone(),
                    reason: None,
                    message: reason.clone(),
                });
                Ok((
                    report,
                    vec![ReplaceReloadAction::Failed {
                        path: hits[0].path.clone(),
                        reason,
                    }],
                    Vec::new(),
                ))
            }
        }
    }
}
