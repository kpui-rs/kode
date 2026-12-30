// @author kongweiguang
#![deny(unsafe_code)]

//! Undoable EOL conversion, reopen-with-encoding, and lossy-guarded save-with-encoding helpers.

use kode_buffer::save_reload::{
    EncodingSpec, SaveJobResult, decode_bytes, encode_text, save_atomic,
};
use kode_buffer::{LineEnding, TextEncoding, normalize_line_endings};

use super::super::super::KodeWorkbench;
use super::super::history::CursorHistoryEntry;
use super::read_has_bom;

impl KodeWorkbench {
    /// Converts all line endings in the active buffer to `target` as a single undoable edit.
    ///
    /// Returns `Ok(true)` when bytes or line-ending metadata changed and `Ok(false)` when the
    /// buffer already matched `target`.
    pub(crate) fn convert_active_line_ending_undoable(
        &mut self,
        target: LineEnding,
    ) -> Result<bool, String> {
        let doc_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| crate::workbench_app::i18n::tr("common-no-active-file"))?;
        let before_views = self.capture_views_for_document(doc_id);
        let before_cursor = self
            .registry
            .active_view()
            .and_then(|v| self.view_states.get(&v).map(|s| s.offset))
            .unwrap_or(0);
        let (changed, prev_depth, old_len, new_len) = {
            let tab = self
                .registry
                .document_mut(doc_id)
                .ok_or_else(|| crate::workbench_app::i18n::tr("common-active-doc-unavailable"))?;
            let old_len = tab.buffer().len();
            let history = self.undo_history.entry(doc_id).or_default();
            let prev_depth = history.tree.undo_depth();
            let changed = tab
                .buffer_mut()
                .convert_line_ending_with_undo(&mut history.tree, target)
                .map_err(|e| format!("line ending conversion failed: {e}"))?;
            let new_len = tab.buffer().len();
            (changed, prev_depth, old_len, new_len)
        };
        if changed {
            self.replace_active_document_analysis()?;
            self.sync_cursor_from_active_view();
            let after_views = self.capture_views_for_document(doc_id);
            let after_cursor = self
                .registry
                .active_view()
                .and_then(|v| self.view_states.get(&v).map(|s| s.offset))
                .unwrap_or(0)
                .min(new_len);
            if let Some(history) = self.undo_history.get_mut(&doc_id)
                && history.tree.undo_depth() > prev_depth
            {
                history.record_transition(
                    prev_depth,
                    false,
                    CursorHistoryEntry {
                        before_cursor,
                        after_cursor,
                        edit_start: 0,
                        edit_old_end: old_len,
                        edit_new_end: new_len,
                        deltas: Vec::new(),
                        before_views,
                        after_views,
                        before_mc: None,
                        after_mc: None,
                    },
                );
            }
        }
        Ok(changed)
    }

    /// Returns whether the active document currently carries unsaved edits.
    #[must_use]
    pub(crate) fn is_active_document_dirty(&self) -> bool {
        self.active_tab().is_some_and(|tab| tab.buffer().is_dirty())
    }

    /// Re-decodes the active file-backed document from disk using `encoding`.
    ///
    /// Clears stale undo history because `reopen_with_encoding` advances `history_epoch`, updates
    /// `disk_stamps`, and drops any superseded external conflict for the document.
    pub(crate) fn reopen_active_with_encoding(
        &mut self,
        encoding: TextEncoding,
    ) -> Result<(), String> {
        let doc_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| crate::workbench_app::i18n::tr("common-no-active-file"))?;
        let path = {
            let tab = self
                .registry
                .document_mut(doc_id)
                .ok_or_else(|| crate::workbench_app::i18n::tr("common-active-doc-unavailable"))?;
            let path = tab
                .buffer()
                .metadata()
                .path()
                .ok_or_else(|| "untitled document has no disk path to reopen".to_string())?
                .to_path_buf();
            tab.buffer_mut()
                .reopen_with_encoding(encoding)
                .map_err(|e| format!("reopen with encoding failed: {e}"))?;
            path
        };
        self.undo_history.remove(&doc_id);
        self.record_document_disk_stamp(doc_id, &path);
        self.w8.missing_on_disk.remove(&doc_id);
        self.w8.external_conflicts.remove(&doc_id);
        self.replace_active_document_analysis()?;
        self.sync_cursor_from_active_view();
        Ok(())
    }

    /// Reports whether saving the active buffer using `target` would lose or substitute characters.
    ///
    /// Uses a full `encode_text` + `decode_bytes` round-trip so unmappable codepoints (for example
    /// Simplified Chinese characters or emoji in `Shift-JIS`) are detected without adding crates.
    pub(crate) fn check_encoding_lossy_for_active(
        &self,
        target: TextEncoding,
    ) -> Result<bool, String> {
        let tab = self
            .active_tab()
            .ok_or_else(|| crate::workbench_app::i18n::tr("common-no-active-file"))?;
        let text = tab
            .buffer()
            .read_text()
            .map_err(|e| format!("failed to read active buffer: {e}"))?;
        let line_ending = tab.buffer().metadata().line_ending();
        let has_bom = bom_policy_for_target(
            target,
            tab.buffer().metadata().path().is_some_and(read_has_bom),
        );
        let spec = EncodingSpec {
            encoding: target,
            has_bom,
            line_ending,
        };
        let normalized = normalize_line_endings(&text, line_ending);
        let encoded = match encode_text(&normalized, spec) {
            Ok(bytes) => bytes,
            Err(_) => return Ok(true),
        };
        let decoded = match decode_bytes(&encoded, Some((target, has_bom))) {
            Ok((text, _)) => text,
            Err(_) => return Ok(true),
        };
        Ok(decoded != normalized)
    }

    /// Saves the active file-backed document atomically using `encoding` and refreshes stamps.
    pub(crate) fn save_active_with_encoding(
        &mut self,
        encoding: TextEncoding,
    ) -> Result<SaveJobResult, String> {
        let (doc_id, path, text, spec) = {
            let tab = self
                .active_tab()
                .ok_or_else(|| crate::workbench_app::i18n::tr("common-no-active-file"))?;
            let doc_id = self
                .registry
                .active_document_id()
                .ok_or_else(|| crate::workbench_app::i18n::tr("common-active-doc-unavailable"))?;
            let path = tab
                .buffer()
                .metadata()
                .path()
                .ok_or_else(|| "untitled document has no target path".to_string())?
                .to_path_buf();
            let text = tab
                .buffer()
                .read_text()
                .map_err(|e| format!("failed to read buffer for encoding save: {e}"))?;
            let has_bom = bom_policy_for_target(encoding, read_has_bom(&path));
            let spec = EncodingSpec {
                encoding,
                has_bom,
                line_ending: tab.buffer().metadata().line_ending(),
            };
            (doc_id, path, text, spec)
        };
        let result =
            save_atomic(&path, &text, spec).map_err(|e| format!("save with encoding failed: {e}"))?;
        if let Some(tab) = self.registry.document_mut(doc_id) {
            tab.buffer_mut().set_encoding(spec.encoding);
            tab.buffer_mut().set_line_ending(spec.line_ending);
            let _ = tab.buffer_mut().mark_saved_current();
            let _ = tab.buffer_mut().adopt_external_write_baseline(&path);
        }
        if let Some(entry) = self.undo_history.get_mut(&doc_id) {
            entry.mark_saved();
        }
        self.w8.disk_stamps.insert(doc_id, result.stamp);
        self.w8.missing_on_disk.remove(&doc_id);
        self.w8.external_conflicts.remove(&doc_id);
        self.git_refresh_dirty = true;
        let _ = self.replace_active_document_analysis();
        Ok(result)
    }
}

/// Preserves BOM only for UTF encodings; legacy CJK encodings never emit a UTF BOM prefix.
const fn bom_policy_for_target(target: TextEncoding, current_has_bom: bool) -> bool {
    match target {
        TextEncoding::Utf8 | TextEncoding::Utf16Le | TextEncoding::Utf16Be => current_has_bom,
        TextEncoding::Gbk | TextEncoding::Gb18030 | TextEncoding::ShiftJis => false,
    }
}
