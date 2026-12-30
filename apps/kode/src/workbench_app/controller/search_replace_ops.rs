// @author kongweiguang
#![deny(unsafe_code)]

//! Guarded global replace action helpers, single-hit CAS replacement, and untitled in-memory replace.

use kode_core::search::ReplaceReloadAction;

use super::KodeWorkbench;
use super::super::search_replace::{ReplacementTemplate, find_buffer_match_spans, hit_byte_span};

impl KodeWorkbench {
    /// Executes verified global replace using a literal replacement string.
    #[cfg(test)]
    pub(crate) fn execute_confirmed_global_replace_actions(
        &mut self,
        snapshots: &[crate::search_panel::replace::ReplaceSnapshot],
        replacement: &str,
    ) -> (
        crate::search_panel::replace::GlobalReplaceReport,
        Vec<ReplaceReloadAction>,
    ) {
        let template = ReplacementTemplate::literal(replacement);
        self.execute_confirmed_global_replace_actions_with_template(snapshots, &template)
    }

    /// Executes verified global replace with `template`, routing open dirty buffers through
    /// undo-safe edits and reloading clean open buffers atomically from disk.
    pub(crate) fn execute_confirmed_global_replace_actions_with_template(
        &mut self,
        snapshots: &[crate::search_panel::replace::ReplaceSnapshot],
        template: &ReplacementTemplate,
    ) -> (
        crate::search_panel::replace::GlobalReplaceReport,
        Vec<ReplaceReloadAction>,
    ) {
        let mut actions = Vec::new();
        let (report, reloaded_paths) =
            self.execute_confirmed_global_replace_with_template(snapshots, template);
        for rel in &report.reload_required_paths {
            let was_reloaded = reloaded_paths
                .iter()
                .any(|p| std::fs::canonicalize(self.root.join(rel)).ok().as_ref() == Some(p));
            if was_reloaded {
                actions.push(ReplaceReloadAction::ReloadedClean(rel.clone()));
            } else {
                actions.push(ReplaceReloadAction::ConflictDirtyBuffer {
                    path: rel.clone(),
                    disk_updated: true,
                });
            }
        }
        for skipped in &report.skipped {
            if skipped.reason
                == Some(crate::search_panel::replace::ReplaceSkipReason::StaleRevision)
            {
                actions.push(ReplaceReloadAction::ConflictDirtyBuffer {
                    path: skipped.relative_path.clone(),
                    disk_updated: false,
                });
            } else {
                actions.push(ReplaceReloadAction::SkippedExternalModified(
                    skipped.relative_path.clone(),
                ));
            }
        }
        for failed in &report.failed {
            actions.push(ReplaceReloadAction::Failed {
                path: failed.relative_path.clone(),
                reason: failed.message.clone(),
            });
        }
        (report, actions)
    }

    /// Replaces one individual search hit with literal replacement text.
    #[cfg(test)]
    pub(crate) fn replace_single_hit(
        &mut self,
        rel_path: &str,
        line: u64,
        column: u64,
        replacement: &str,
    ) -> Result<ReplaceReloadAction, String> {
        let template = ReplacementTemplate::literal(replacement);
        self.replace_single_hit_with_template(rel_path, line, column, &template)
    }

    /// Replaces one individual search hit using `template` with undo-safe open-buffer or disk CAS checks.
    pub(crate) fn replace_single_hit_with_template(
        &mut self,
        rel_path: &str,
        line: u64,
        column: u64,
        template: &ReplacementTemplate,
    ) -> Result<ReplaceReloadAction, String> {
        let Some(hit) = self
            .search
            .hits()
            .iter()
            .find(|h| h.path == rel_path && h.line == line && h.column == column)
            .cloned()
        else {
            return Ok(ReplaceReloadAction::SkippedExternalModified(
                rel_path.to_owned(),
            ));
        };
        if let Some(untitled_doc_id) = self.find_untitled_doc_for_hit(&hit.path) {
            return self.replace_single_untitled_hit(untitled_doc_id, &hit, template);
        }
        let full = self.root.join(&hit.path);
        let text = std::fs::canonicalize(&full)
            .ok()
            .and_then(|canon| {
                let key = kode_core::services::ResourceKey::File(canon);
                self.registry
                    .document_for_key(&key)
                    .filter(|doc| doc.buffer().is_dirty())
                    .and_then(|doc| doc.buffer().read_text().ok())
            })
            .or_else(|| std::fs::read_to_string(&full).ok())
            .ok_or_else(|| format!("unable to read target file: {}", hit.path))?;
        let Some((col_start, end)) = hit_byte_span(&text, &hit) else {
            return Ok(ReplaceReloadAction::SkippedExternalModified(hit.path));
        };
        let span = crate::search_panel::replace::ReplaceMatchSpan {
            start_byte: col_start,
            end_byte: end,
            expected_text: hit.matched_text,
        };
        let (snapshots, issues) = self.capture_global_replace_snapshots(
            self.w8.workspace_gen,
            vec![(hit.path.clone(), vec![span])],
        );
        if let Some(issue) = issues.into_iter().next() {
            return Ok(ReplaceReloadAction::SkippedExternalModified(
                issue.relative_path,
            ));
        }
        let (report, _) = self.execute_confirmed_global_replace_with_template(&snapshots, template);
        if report.replaced_matches > 0 {
            Ok(ReplaceReloadAction::ReloadedClean(hit.path))
        } else if let Some(failed) = report.failed.into_iter().next() {
            Ok(ReplaceReloadAction::Failed {
                path: failed.relative_path,
                reason: failed.message,
            })
        } else {
            Ok(ReplaceReloadAction::SkippedExternalModified(hit.path))
        }
    }

    /// Matches an open `Untitled` document by display label or case-insensitive `untitled-<id>`.
    pub(in crate::workbench_app::controller) fn find_untitled_doc_for_hit(&self, path: &str) -> Option<kode_core::services::DocumentId> {
        let lower = path.to_ascii_lowercase();
        let parsed_id = lower.strip_prefix("untitled-").and_then(|s| s.parse::<u64>().ok());
        self.registry
            .documents()
            .find(|doc| {
                matches!(doc.resource_key(), kode_core::services::ResourceKey::Untitled(_))
                    && (doc.display_path() == path
                        || parsed_id == Some(doc.document_id().raw()))
            })
            .map(|doc| doc.document_id())
    }

    /// Replaces one matched span inside an open `Untitled` buffer as a single undo step.
    fn replace_single_untitled_hit(
        &mut self,
        doc_id: kode_core::services::DocumentId,
        hit: &kode_core::search::SearchHit,
        template: &ReplacementTemplate,
    ) -> Result<ReplaceReloadAction, String> {
        let Some(doc) = self.registry.document(doc_id) else {
            return Ok(ReplaceReloadAction::SkippedExternalModified(hit.path.clone()));
        };
        if !matches!(doc.resource_key(), kode_core::services::ResourceKey::Untitled(_)) {
            return Ok(ReplaceReloadAction::SkippedExternalModified(hit.path.clone()));
        }
        let Ok(text) = doc.buffer().read_text() else {
            return Ok(ReplaceReloadAction::SkippedExternalModified(hit.path.clone()));
        };
        let Some((start, end)) = hit_byte_span(&text, hit) else {
            return Ok(ReplaceReloadAction::SkippedExternalModified(hit.path.clone()));
        };
        let resolved = template.resolve(&text[start..end]);
        match self.apply_untitled_span_tx(doc_id, &[(start, end, resolved)]) {
            Ok(()) => {
                self.clamp_doc_views_utf8(doc_id);
                self.request_analysis(doc_id);
                Ok(ReplaceReloadAction::ReloadedClean(hit.path.clone()))
            }
            Err(reason) => Ok(ReplaceReloadAction::Failed {
                path: hit.path.clone(),
                reason,
            }),
        }
    }

    /// Applies descending byte-span edits with per-span resolved text as one undo step.
    pub(in crate::workbench_app::controller) fn apply_untitled_span_tx(
        &mut self,
        doc_id: kode_core::services::DocumentId,
        spans: &[(usize, usize, String)],
    ) -> Result<(), String> {
        let Some(doc) = self.registry.document(doc_id) else {
            return Err("untitled document unavailable".to_owned());
        };
        let edits: Vec<kode_buffer::Edit> = spans
            .iter()
            .rev()
            .map(|(s, e, resolved)| {
                kode_buffer::Edit::new(
                    kode_buffer::ByteOffset(*s as u64),
                    kode_buffer::ByteOffset(*e as u64),
                    resolved.as_str(),
                )
            })
            .collect();
        let tx = kode_buffer::EditTransaction::new(doc.buffer().revision(), edits, None, None);
        let deltas = crate::workbench_app::editor::deltas_for_edits(doc.buffer(), tx.edits());
        let is_active = self.registry.active_document_id() == Some(doc_id);
        let Some(doc_mut) = self.registry.document_mut(doc_id) else {
            return Err("untitled document unavailable".to_owned());
        };
        self.undo_history
            .entry(doc_id)
            .or_default()
            .apply_external_transaction(doc_mut.buffer_mut(), tx)?;
        let buffer = doc_mut.buffer();
        self.editor.apply_edit_deltas(
            doc_id,
            &deltas,
            buffer.revision().raw(),
            buffer.source_generation().raw(),
            buffer.line_count(),
        );
        if is_active {
            let _ = self.lsp.refresh_stamp(buffer, self.editor.grammar_generation());
        } else {
            self.lsp.invalidate_document_diagnostics(buffer.id().raw());
        }
        Ok(())
    }

    /// Replaces literal matches across open `Untitled` buffers strictly in memory as one undo step.
    #[cfg(test)]
    pub(crate) fn replace_open_untitled_buffers(
        &mut self,
        needle: &str,
        replacement: &str,
        case_sensitive: bool,
    ) -> (usize, usize) {
        let template = ReplacementTemplate::new(
            needle,
            replacement,
            crate::search_panel::replace::preview::ReplacePreviewOptions {
                case_sensitive,
                is_regex: false,
                preserve_case: false,
            },
        );
        self.replace_open_untitled_buffers_with_template(&template)
    }

    /// Replaces matches across open `Untitled` buffers using `template` as one undo step per buffer.
    pub(crate) fn replace_open_untitled_buffers_with_template(
        &mut self,
        template: &ReplacementTemplate,
    ) -> (usize, usize) {
        if template.pattern.is_empty() {
            return (0, 0);
        }
        let untitled_ids: Vec<kode_core::services::DocumentId> = self
            .registry
            .documents()
            .filter(|doc| {
                matches!(
                    doc.resource_key(),
                    kode_core::services::ResourceKey::Untitled(_)
                )
            })
            .map(|doc| doc.document_id())
            .collect();
        let mut docs_touched = 0_usize;
        let mut total_matches = 0_usize;
        let mut touched_docs = Vec::new();
        for doc_id in untitled_ids {
            let Some(doc) = self.registry.document(doc_id) else {
                continue;
            };
            let Ok(text) = doc.buffer().read_text() else {
                continue;
            };
            let raw_spans = find_buffer_match_spans(doc.buffer(), &text, template);
            if raw_spans.is_empty() {
                continue;
            }
            let spans: Vec<(usize, usize, String)> = raw_spans
                .into_iter()
                .map(|(s, e)| (s, e, template.resolve(&text[s..e])))
                .collect();
            if self.apply_untitled_span_tx(doc_id, &spans).is_ok() {
                docs_touched = docs_touched.saturating_add(1);
                total_matches = total_matches.saturating_add(spans.len());
                touched_docs.push(doc_id);
            }
        }
        for doc_id in touched_docs {
            self.clamp_doc_views_utf8(doc_id);
            self.request_analysis(doc_id);
        }
        (docs_touched, total_matches)
    }

    /// Returns the live UTF-8 text of an open document matching `key`, when mounted.
    #[cfg(test)]
    pub(crate) fn active_doc_text_for_key(
        &self,
        key: &kode_core::services::ResourceKey,
    ) -> Option<String> {
        self.registry
            .document_for_key(key)
            .and_then(|doc| doc.buffer().read_text().ok())
    }

    /// Snapshots all open dirty file buffers and untitled documents into the search overlay.
    pub(crate) fn sync_dirty_search_overlay(&mut self) {
        if let Some(overlay) = self.search.dirty_overlay() {
            overlay.sync_from_registry(&self.registry, &self.root);
        }
    }

    /// Starts a live search, returning `Ok(false)` on invalid regex syntax kept inline.
    pub(crate) fn start_live_search(&mut self, query: kode_core::search::SearchQuery) -> Result<bool, String> {
        if query.pattern.trim().is_empty() {
            return self.search.close_panel().map(|()| true).map_err(|e| format!("workspace search could not close: {e}"));
        }
        let extra = if self.multi_root_folders().len() >= 2 { self.search_multi_root_sync(&query.pattern, query.case_sensitive, 1) } else { Vec::new() };
        self.sync_dirty_search_overlay();
        match self.search.update_query(query) {
            Ok(_) => { self.search.append_extra_hits(extra); Ok(true) }
            Err(error) if error.is_invalid_pattern() => Ok(false),
            Err(error) => Err(format!("workspace search could not start: {error}")),
        }
    }

    /// Authoritative `(regex_error, results_stale, replace_enabled)` from the search controller.
    #[must_use]
    pub(crate) fn search_validation_state(&self) -> (Option<&str>, bool, bool) {
        (
            self.search.regex_error(),
            self.search.results_stale(),
            self.search.replace_enabled(),
        )
    }

    /// Returns the active global search hits slice for modal previews and editor snapshots.
    #[must_use]
    pub(crate) fn all_search_hits(&self) -> &[kode_core::search::SearchHit] {
        self.search.hits()
    }

    /// Opens the active global search results inside an untitled `.kode-search` editor tab.
    pub(crate) fn open_search_results_in_editor_tab(&mut self, query: &str) -> Result<(), String> {
        let (title, body) =
            crate::workbench_app::emit::overlays::find_in_files_dialog::build_search_editor_snapshot(
                query,
                self.search.hits(),
            );
        let untitled_id = self.next_search_untitled_id();
        let full_body = format!("# {title}\n{body}");
        let entry = self
            .registry
            .open_untitled(untitled_id, &full_body)
            .map_err(|e| format!("failed to open search results tab: {e}"))?;
        let doc_id = entry.document_id();
        let view_id = self
            .registry
            .views_for_document(doc_id)
            .into_iter()
            .next()
            .ok_or_else(|| "search results view unavailable".to_string())?;
        self.activate_view(view_id)?;
        Ok(())
    }

    /// Allocates an unused non-zero untitled document id for virtual `.kode-search` snapshots.
    fn next_search_untitled_id(&self) -> u64 {
        let max_id = self
            .registry
            .documents()
            .filter_map(|doc| match doc.resource_key() {
                kode_core::services::ResourceKey::Untitled(id) => Some(*id),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        max_id.saturating_add(1).max(1)
    }

    /// Returns workspace-relative paths of all currently open file-backed tabs.
    #[must_use]
    pub(crate) fn open_file_relative_paths(&self) -> Vec<String> {
        let mut out = Vec::new();
        for doc in self.registry.documents() {
            if let kode_core::services::ResourceKey::File(path) = doc.resource_key()
                && let Ok(rel) = path.strip_prefix(&self.root)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
        out
    }

    /// Opens a global search hit, focusing existing untitled buffers directly by `DocumentId`.
    pub(crate) fn open_search_hit(&mut self, rel_path: &str) -> Result<(), String> {
        if let Some(raw_id) = rel_path
            .strip_prefix("untitled-")
            .and_then(|s| s.parse::<u64>().ok())
        {
            let doc_id = kode_core::services::DocumentId::new(raw_id);
            if let Some(view_id) = self.registry.views_for_document(doc_id).into_iter().next() {
                return self.activate_view(view_id);
            }
        }
        self.open_file(rel_path).map(|_| ())
    }

    /// Loads syntax-highlighted context lines around `target_line`, preferring live dirty buffers.
    #[must_use]
    pub(crate) fn load_search_preview_context(
        &self,
        rel_path: &str,
        target_line: u64,
        radius: u64,
        match_text: &str,
    ) -> Option<crate::search_panel::modal_state::ModalPreviewContext> {
        use crate::search_panel::modal_state::{
            ModalPreviewContext, ModalPreviewLine, tokenize_preview_line,
        };
        let text = self.read_live_or_disk_text(rel_path)?;
        let lines: Vec<&str> = text.lines().collect();
        if lines.is_empty() {
            return None;
        }
        let target_idx = target_line.saturating_sub(1) as usize;
        let clamped_idx = target_idx.min(lines.len() - 1);
        let start = clamped_idx.saturating_sub(radius as usize);
        let end = clamped_idx
            .saturating_add(radius as usize + 1)
            .min(lines.len());
        let mut out = Vec::with_capacity(end - start);
        for (idx, raw) in lines[start..end].iter().enumerate() {
            let line_idx = start + idx;
            let is_target = line_idx == clamped_idx;
            let match_bytes = if is_target && !match_text.is_empty() {
                raw.find(match_text).map(|s| (s, s + match_text.len()))
            } else {
                None
            };
            out.push(ModalPreviewLine {
                line_number: (line_idx as u64) + 1,
                text: (*raw).to_owned(),
                is_target,
                match_bytes,
                tokens: tokenize_preview_line(rel_path, raw),
            });
        }
        Some(ModalPreviewContext {
            path: rel_path.to_owned(),
            target_line: (clamped_idx as u64) + 1,
            lines: out,
        })
    }

    /// Reads live text for an open dirty/untitled document, falling back to a bounded disk read.
    fn read_live_or_disk_text(&self, rel_path: &str) -> Option<String> {
        if let Some(overlay) = self.search.dirty_overlay() {
            if let Some(dirty) = overlay.dirty_snapshot(rel_path) {
                return Some(dirty.content().to_owned());
            }
            if let Some(untitled) = overlay
                .snapshot()
                .untitled_docs()
                .iter()
                .find(|d| d.label == rel_path)
            {
                return Some(untitled.text.to_string());
            }
        }
        let full = self.root.join(rel_path);
        let meta = std::fs::metadata(&full).ok()?;
        if meta.len() > 2 * 1024 * 1024 {
            return None;
        }
        std::fs::read_to_string(full).ok()
    }
}
