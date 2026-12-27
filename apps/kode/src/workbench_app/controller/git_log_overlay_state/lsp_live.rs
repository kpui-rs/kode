// @author kongweiguang
#![deny(unsafe_code)]

//! Thin controller facade delegating live LSP feature queries to `lsp::real_ops`.

use kode_lsp::{InlayHintItem, LspDocumentSymbol, TextEdit};

use super::super::KodeWorkbench;
use crate::workbench_app::lsp::real_ops::PendingRenamePlan;

impl KodeWorkbench {
    /// Returns true when an external stdio language server is initialized and running.
    #[must_use]
    pub(crate) fn lsp_is_running(&self) -> bool {
        self.lsp.is_external_running()
    }

    /// Re-synchronizes the active open tab onto a freshly attached external LSP server.
    pub(crate) fn sync_active_doc_to_lsp(&mut self) {
        let Some(document_id) = self.registry.active_document_id() else {
            return;
        };
        let Some(tab) = self.registry.document(document_id) else {
            return;
        };
        let grammar_gen = self.editor.grammar_generation();
        let _ = self.lsp.refresh_stamp(tab.buffer(), grammar_gen);
    }

    /// Drains any background inlay-hint and document-symbol batch without blocking the UI.
    pub(crate) fn poll_lsp_intel(
        &mut self,
    ) -> Option<(u64, Vec<InlayHintItem>, Vec<LspDocumentSymbol>)> {
        let batch = self.lsp.poll_intel_batch()?;
        Some((batch.rev, batch.hints, batch.symbols))
    }

    /// Applies an explicitly confirmed multi-file rename plan through `UndoTree` / disk write.
    pub(crate) fn lsp_apply_pending_rename(
        &mut self,
        plan: &PendingRenamePlan,
    ) -> Result<usize, String> {
        let mut applied_files = 0_usize;
        let active_path = self.active_display_path().unwrap_or_default();
        let active_norm = active_path.replace('\\', "/");
        for (path, edits) in &plan.files {
            if edits.is_empty() {
                continue;
            }
            let norm = path.replace('\\', "/");
            if norm.eq_ignore_ascii_case(&active_norm) {
                let Some((_, rev)) = self.active_document_snapshot() else {
                    continue;
                };
                self.apply_lsp_text_edits(rev, edits)?;
                applied_files = applied_files.saturating_add(1);
            } else {
                let source = std::fs::read_to_string(path)
                    .map_err(|e| format!("failed to read {path}: {e}"))?;
                let updated = apply_edits_to_string(&source, edits)?;
                write_file_atomic(std::path::Path::new(path), &updated)?;
                applied_files = applied_files.saturating_add(1);
            }
        }
        Ok(applied_files)
    }

    /// Extracts the identifier word currently under the active editor cursor.
    pub(crate) fn active_word_at_cursor(&self) -> Option<String> {
        let (source, _) = self.active_document_snapshot()?;
        let (_, line, col) = self.active_nav_location()?;
        let line_text = source.lines().nth(line.saturating_sub(1) as usize)?;
        let byte = line_text
            .char_indices()
            .nth(col.saturating_sub(1) as usize)
            .map_or(line_text.len(), |(i, _)| i);
        let is_ident = |c: char| c.is_alphanumeric() || c == '_';
        let start = line_text[..byte]
            .rfind(|c: char| !is_ident(c))
            .map_or(0, |i| i + line_text[i..].chars().next().map_or(1, char::len_utf8));
        let end = line_text[byte..]
            .find(|c: char| !is_ident(c))
            .map_or(line_text.len(), |rel| byte + rel);
        let word = line_text[start..end].trim();
        (!word.is_empty()).then(|| word.to_owned())
    }
}

fn write_file_atomic(path: &std::path::Path, content: &str) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let tmp = parent.join(format!(
        ".kode-rename-tmp-{}",
        std::process::id()
    ));
    std::fs::write(&tmp, content)
        .map_err(|e| format!("failed to stage {}: {e}", path.display()))?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("failed to replace {}: {err}", path.display()));
    }
    Ok(())
}

fn apply_edits_to_string(source: &str, edits: &[TextEdit]) -> Result<String, String> {
    let mut resolved = Vec::with_capacity(edits.len());
    for edit in edits {
        let s = super::utf8_pos_to_byte_offset(source, edit.range().start())?;
        let e = super::utf8_pos_to_byte_offset(source, edit.range().end())?;
        if s > e {
            return Err("invalid rename edit range".to_owned());
        }
        resolved.push((s, e, edit.new_text()));
    }
    resolved.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out = source.to_owned();
    for (s, e, text) in resolved {
        out.replace_range(s..e, text);
    }
    Ok(out)
}
