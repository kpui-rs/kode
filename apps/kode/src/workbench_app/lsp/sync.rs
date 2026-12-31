// @author kongweiguang
#![deny(unsafe_code)]

//! Six-way diagnostics fan-out, `100ms` `didChange` coalescer, and bounded `Format on Save` helper.

mod flush;
pub(crate) mod hover_query;
pub(crate) mod incremental;
pub(crate) mod json_diag;

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use kode_buffer::TextBuffer;
use kode_core::i18n::ArgValue;
use kode_lsp::{DiagnosticsStore, DocumentId as LspDocId};

use super::{LspIntegration, ProblemItemView, TrackedDocument};
use crate::workbench_app::editor::read_buffer_text;
use crate::workbench_app::i18n::tr_args;

/// Coalescing window batching rapid `didChange` notifications.
pub(crate) const DID_CHANGE_COALESCE: Duration = Duration::from_millis(100);
/// Hard ceiling for `Format on Save` so a stalled LSP server never blocks file save.
pub(crate) const FORMAT_ON_SAVE_TIMEOUT: Duration = Duration::from_millis(2_000);
/// Threshold beyond which incremental change batches fall back to a single `Full` sync.
pub(crate) const FULL_SYNC_EDIT_THRESHOLD: usize = 500;
/// Bounded capacity for guarded format-on-save result channels.
const FORMAT_ON_SAVE_CHANNEL_CAP: usize = 64;

/// Normalized diagnostic severity used consistently across all 6 workbench consumers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum DiagnosticSeverityKind {
    Hint = 0,
    Info = 1,
    Warning = 2,
    Error = 3,
}

impl DiagnosticSeverityKind {
    /// Converts LSP 1-based severity integer (`1=Error, 2=Warning, 3=Info, 4=Hint`).
    #[must_use]
    pub(crate) const fn from_lsp(severity: Option<u32>) -> Self {
        match severity {
            Some(1) => Self::Error,
            Some(2) => Self::Warning,
            Some(3) => Self::Info,
            _ => Self::Hint,
        }
    }
}

/// One editor squiggle range derived from the unified `DiagnosticsStore` snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DiagnosticSquiggle {
    pub(crate) line: u64,
    pub(crate) start_col: u64,
    pub(crate) end_col: u64,
    pub(crate) severity: DiagnosticSeverityKind,
}

/// Complete 6-way diagnostics fan-out derived atomically from one `DiagnosticsStore` revision:
/// (1) editor squiggles, (2) gutter dots, (3) overview ruler mark lane,
/// (4) explorer file/dir badges, (5) statusbar counts, (6) problems panel rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiagnosticsFanoutSnapshot {
    pub(crate) editor_squiggles: Vec<DiagnosticSquiggle>,
    pub(crate) gutter_dots: BTreeMap<u64, DiagnosticSeverityKind>,
    pub(crate) quick_fix_lines: BTreeSet<u64>,
    pub(crate) ruler_marks: Vec<(u64, DiagnosticSeverityKind)>,
    pub(crate) explorer_badges: BTreeMap<String, DiagnosticSeverityKind>,
    pub(crate) statusbar_errors: usize,
    pub(crate) statusbar_warnings: usize,
    pub(crate) problem_items: Vec<ProblemItemView>,
}

impl DiagnosticsFanoutSnapshot {
    /// Aggregates ancestor directory severities in `explorer_badges` from file entries.
    pub(crate) fn propagate_explorer_dirs(&mut self) {
        let entries: Vec<(String, DiagnosticSeverityKind)> = self
            .explorer_badges
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        for (path, sev) in entries {
            let mut cur = path.as_str();
            while let Some((parent, _)) = cur.rsplit_once('/') {
                if parent.is_empty() {
                    break;
                }
                let entry = self.explorer_badges.entry(parent.to_owned()).or_insert(sev);
                if sev > *entry {
                    *entry = sev;
                }
                cur = parent;
            }
        }
    }
}

/// Time-windowed `didChange` coalescer falling back to `Full` sync past `500` scattered edits.
#[derive(Clone, Debug, Default)]
pub(crate) struct DidChangeCoalescer {
    pending_edits: usize,
    first_dirty_at: Option<Instant>,
}

impl DidChangeCoalescer {
    /// Records one edit burst at `now`.
    pub(crate) fn record_edit(&mut self, now: Instant) {
        if self.first_dirty_at.is_none() {
            self.first_dirty_at = Some(now);
        }
        self.pending_edits = self.pending_edits.saturating_add(1);
    }

    /// Returns `Some(use_full_sync)` when the `100ms` coalesce window expires.
    #[must_use]
    pub(crate) fn poll_flush(&mut self, now: Instant) -> Option<bool> {
        let started = self.first_dirty_at?;
        if now.saturating_duration_since(started) >= DID_CHANGE_COALESCE {
            let use_full = self.pending_edits > FULL_SYNC_EDIT_THRESHOLD;
            self.pending_edits = 0;
            self.first_dirty_at = None;
            Some(use_full)
        } else {
            None
        }
    }

    /// Clears pending edits (e.g., on `didSave` or `didClose`).
    pub(crate) fn clear(&mut self) {
        self.pending_edits = 0;
        self.first_dirty_at = None;
    }
}

/// Runs a formatting closure bounded to `timeout`; timeout/error returns `Ok(None)` so save succeeds.
pub(crate) fn run_format_on_save_guarded<F>(
    timeout: Duration,
    op: F,
) -> Result<Option<String>, String>
where
    F: FnOnce() -> Result<Option<String>, String> + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::sync_channel(FORMAT_ON_SAVE_CHANNEL_CAP);
    let _ = std::thread::Builder::new()
        .name("kode-format-save".to_owned())
        .spawn(move || {
            let _ = tx.try_send(op());
        });
    match rx.recv_timeout(timeout) {
        Ok(Ok(edited)) => Ok(edited),
        Ok(Err(_)) | Err(_) => {
            // Never block or fail file save when formatting fails or times out.
            Ok(None)
        }
    }
}

/// Builds one atomic 6-way diagnostics fan-out snapshot across all workbench consumers.
pub(super) fn build_diagnostics_fanout(
    store: &DiagnosticsStore,
    tracked: &BTreeMap<LspDocId, TrackedDocument>,
    active_id: Option<LspDocId>,
    external_lsp_running: bool,
) -> DiagnosticsFanoutSnapshot {
    let mut out = DiagnosticsFanoutSnapshot::default();
    for (doc_id, doc) in tracked {
        let Some((_, diags, _)) = store.snapshot(*doc_id, doc.stamp) else {
            continue;
        };
        let is_active = Some(*doc_id) == active_id;
        for diag in diags {
            let sev = DiagnosticSeverityKind::from_lsp(diag.severity());
            match sev {
                DiagnosticSeverityKind::Error => {
                    out.statusbar_errors = out.statusbar_errors.saturating_add(1);
                }
                DiagnosticSeverityKind::Warning => {
                    out.statusbar_warnings = out.statusbar_warnings.saturating_add(1);
                }
                DiagnosticSeverityKind::Info | DiagnosticSeverityKind::Hint => {}
            }
            let entry = out.explorer_badges.entry(doc.path.clone()).or_insert(sev);
            if sev > *entry {
                *entry = sev;
            }
            let line = diag.range().start().line() as u64 + 1;
            if is_active {
                out.editor_squiggles.push(DiagnosticSquiggle {
                    line,
                    start_col: diag.range().start().character() as u64,
                    end_col: diag.range().end().character() as u64,
                    severity: sev,
                });
                let dot = out.gutter_dots.entry(line).or_insert(sev);
                if sev > *dot {
                    *dot = sev;
                }
                if external_lsp_running {
                    out.quick_fix_lines.insert(line);
                } else if let Some(flavor) = json_diag::json_flavor_for_path(&doc.path) {
                    let start_col = diag.range().start().character() as u64;
                    let end_col = if diag.range().end().line() == diag.range().start().line() {
                        (diag.range().end().character() as u64).max(start_col.saturating_add(1))
                    } else {
                        u64::MAX
                    };
                    let info = hover_query::DiagnosticHoverInfo {
                        line,
                        start_col,
                        end_col,
                        severity: sev,
                        source: diag.source().map(str::to_owned),
                        code: diag.code().map(str::to_owned),
                        message: diag.message().to_owned(),
                    };
                    if json_diag::quick_fix::plan_for_diagnostic(&doc.source, flavor, &info).is_some()
                    {
                        out.quick_fix_lines.insert(line);
                    }
                }
                out.ruler_marks.push((line, sev));
            }
            if out.problem_items.len() < 128 {
                out.problem_items.push(ProblemItemView {
                    path: doc.path.clone(),
                    line,
                    column: diag.range().start().character() as u64 + 1,
                    is_error: sev == DiagnosticSeverityKind::Error,
                    severity: sev,
                    message: diag.message().to_string(),
                    source: diag.source().map(str::to_owned),
                    code: diag.code().map(str::to_owned),
                });
            }
        }
    }
    out.propagate_explorer_dirs();
    out
}

/// Returns `(errors, warnings)` for the active document stamp.
pub(super) fn diagnostic_counts(
    store: &DiagnosticsStore,
    active_stamp: Option<kode_lsp::AnalysisStamp>,
) -> (usize, usize) {
    let Some(stamp) = active_stamp else {
        return (0, 0);
    };
    let Some((_, diagnostics, _)) = store.snapshot(stamp.document_id, stamp) else {
        return (0, 0);
    };
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity() == Some(1))
        .count();
    let warnings = diagnostics
        .iter()
        .filter(|d| d.severity() == Some(2))
        .count();
    (errors, warnings)
}

/// Returns total `(errors, warnings)` across all tracked documents.
pub(super) fn project_diagnostic_counts(
    store: &DiagnosticsStore,
    tracked: &BTreeMap<LspDocId, TrackedDocument>,
) -> (usize, usize) {
    let mut errors = 0_usize;
    let mut warnings = 0_usize;
    for doc in tracked.values() {
        if let Some((_, diagnostics, _)) = store.snapshot(doc.stamp.document_id, doc.stamp) {
            errors = errors.saturating_add(
                diagnostics
                    .iter()
                    .filter(|d| d.severity() == Some(1))
                    .count(),
            );
            warnings = warnings.saturating_add(
                diagnostics
                    .iter()
                    .filter(|d| d.severity() == Some(2))
                    .count(),
            );
        }
    }
    (errors, warnings)
}

/// Projects bounded problem rows for either the active file or entire workspace.
pub(super) fn problem_items(
    store: &DiagnosticsStore,
    tracked: &BTreeMap<LspDocId, TrackedDocument>,
    active_id: Option<LspDocId>,
    project_scope: bool,
) -> Vec<ProblemItemView> {
    let mut items = Vec::new();
    for (doc_id, doc) in tracked {
        if !project_scope && Some(*doc_id) != active_id {
            continue;
        }
        let Some((_, diagnostics, _)) = store.snapshot(*doc_id, doc.stamp) else {
            continue;
        };
        for diag in diagnostics.into_iter().take(64) {
            let severity = DiagnosticSeverityKind::from_lsp(diag.severity());
            items.push(ProblemItemView {
                path: doc.path.clone(),
                line: diag.range().start().line() as u64 + 1,
                column: diag.range().start().character() as u64 + 1,
                is_error: severity == DiagnosticSeverityKind::Error,
                severity,
                message: diag.message().to_string(),
                source: diag.source().map(str::to_owned),
                code: diag.code().map(str::to_owned),
            });
            if items.len() >= 128 {
                return items;
            }
        }
    }
    items
}

/// Converts a filesystem path (including Windows `\\?\` verbatim paths) to a canonical `file:///` URI.
pub(super) fn canonical_file_uri(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let stripped = normalized
        .strip_prefix("//?/")
        .or_else(|| normalized.strip_prefix("//./"))
        .unwrap_or(&normalized);
    kode_lsp::path_to_canonical_uri(std::path::Path::new(stripped))
}

/// Infers an LSP `languageId` from a document path using `kode_editor`'s shared table.
pub(super) fn infer_language_id(path: &str) -> &'static str {
    kode_editor::Language::from_path(path).map_or("plaintext", kode_editor::Language::id)
}

impl LspIntegration {
    /// Advances the document/session stamp without materializing buffer text.
    ///
    /// The tracked document keeps its existing incremental source shadow and marks a coalesced
    /// `didChange` as pending so rapid keystrokes never trigger one full sync per key.
    pub(crate) fn advance_stamp(
        &mut self,
        buffer: &TextBuffer,
        grammar_generation: u64,
    ) -> Result<kode_lsp::AnalysisStamp, String> {
        let document_id = LspDocId::new(buffer.id().raw());
        let stamp = self.session.analysis_stamp(
            document_id,
            buffer.revision().raw(),
            buffer.source_generation().raw(),
            grammar_generation,
            grammar_generation,
        );
        self.session.set_current_stamp(stamp).map_err(|error| {
            let detail = format!("{error:?}");
            tr_args(
                "settings-lsp-stamp-failed",
                &[("detail", ArgValue::Str(&detail))],
            )
        })?;
        self.active_stamp = Some(stamp);
        if let Some(path) = buffer.metadata().path() {
            let display = kode_core::format_display_path(path).replace('\\', "/");
            let uri = canonical_file_uri(&display);
            if let Some(doc) = self.tracked.get_mut(&document_id) {
                doc.stamp = stamp;
                doc.version = buffer.revision().raw();
                doc.uri = uri;
                doc.path = display;
            } else {
                self.tracked.insert(
                    document_id,
                    TrackedDocument {
                        stamp,
                        uri,
                        path: display,
                        version: buffer.revision().raw(),
                        source: String::new(),
                        last_synced_source: String::new(),
                        opened_on_server: false,
                    },
                );
            }
            self.pending_sync = Some(document_id);
            self.sync_coalescer.record_edit(Instant::now());
            self.refresh_builtin_json_diagnostics(document_id, buffer.len());
        }
        Ok(stamp)
    }

    /// Sends the current buffer text to the LSP server as a full `didOpen`/`didChange` sync.
    ///
    /// This is the explicit flush boundary used on open, save, multi-delta history steps, and
    /// before any LSP request that needs the server to observe the latest revision.
    pub(crate) fn sync_document_text(&mut self, buffer: &TextBuffer) -> Result<(), String> {
        let document_id = LspDocId::new(buffer.id().raw());
        let Some(stamp) = self.active_stamp.filter(|stamp| {
            stamp.document_id == document_id && stamp.revision == buffer.revision().raw()
        }) else {
            return Err("LSP stamp is not current for document sync".to_string());
        };
        let Some(path) = buffer.metadata().path() else {
            self.pending_sync = None;
            self.sync_coalescer.clear();
            return Ok(());
        };
        let display = kode_core::format_display_path(path).replace('\\', "/");
        let uri = canonical_file_uri(&display);
        let source = if buffer.len() <= 256 * 1024 {
            read_buffer_text(buffer).unwrap_or_default()
        } else {
            String::new()
        };
        let was_open = self
            .tracked
            .get(&document_id)
            .is_some_and(|doc| doc.opened_on_server);
        let prev_synced = self
            .tracked
            .get(&document_id)
            .map(|doc| doc.last_synced_source.clone());
        let mut opened_on_server = was_open;
        let mut last_synced_source = prev_synced.clone().unwrap_or_default();
        if self.initialized
            && !source.is_empty()
            && self.session.sync_kind() != kode_lsp::TextDocumentSyncKind::None
        {
            if !was_open {
                let params = kode_lsp::DidOpenParams {
                    uri: uri.clone(),
                    language_id: infer_language_id(&display).to_owned(),
                    version: buffer.revision().raw(),
                    text: source.clone(),
                };
                if self.session.did_open(stamp, params).is_ok() {
                    opened_on_server = true;
                    last_synced_source.clone_from(&source);
                }
            } else if incremental::send_did_change_for_sync_kind(
                &self.session,
                stamp,
                uri.clone(),
                buffer.revision().raw(),
                prev_synced.as_deref(),
                &source,
            ) {
                last_synced_source.clone_from(&source);
            }
        }
        self.tracked.insert(
            document_id,
            TrackedDocument {
                stamp,
                uri,
                path: display,
                version: buffer.revision().raw(),
                source,
                last_synced_source,
                opened_on_server,
            },
        );
        self.pending_sync = None;
        self.sync_coalescer.clear();
        self.refresh_builtin_json_diagnostics(document_id, buffer.len());
        if self.is_external_running() && opened_on_server {
            self.schedule_intel_fetch();
        }
        Ok(())
    }

    /// Compatibility entry point combining stamp advancement with an immediate text sync.
    pub(crate) fn refresh_stamp(
        &mut self,
        buffer: &TextBuffer,
        grammar_generation: u64,
    ) -> Result<kode_lsp::AnalysisStamp, String> {
        let stamp = self.advance_stamp(buffer, grammar_generation)?;
        self.sync_document_text(buffer)?;
        Ok(stamp)
    }
}
