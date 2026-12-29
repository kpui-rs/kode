// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 9 controller accessors supporting LSP atomic completion edits and nav history.

mod lsp_live;
mod lsp_navigation;

use kode_buffer::ByteOffset;

use super::KodeWorkbench;
use crate::workbench_app::i18n::tr;

const MAX_LSP_SNAPSHOT_BYTES: u64 = 2 * 1024 * 1024;

impl KodeWorkbench {
    /// Returns the active document full text and revision for atomic LSP edit validation.
    pub(crate) fn active_document_snapshot(&self) -> Option<(String, u64)> {
        let tab = self.active_tab()?;
        let len = tab.buffer().len();
        if len > MAX_LSP_SNAPSHOT_BYTES {
            return None;
        }
        let rev = tab.buffer().revision().raw();
        let bytes = tab
            .buffer()
            .read_range(ByteOffset(0), ByteOffset(len))
            .ok()?;
        let text = String::from_utf8(bytes).ok()?;
        Some((text, rev))
    }

    /// Returns the active tab's display path without reading document bytes.
    pub(crate) fn active_display_path(&self) -> Option<String> {
        self.display_path_for_view(self.registry.active_view()?)
    }

    /// Returns the active tab's path and 1-based `(line, col)` cursor position for navigation.
    pub(crate) fn active_nav_location(&self) -> Option<(String, u64, u64)> {
        let view_id = self.registry.active_view()?;
        let path = self.display_path_for_view(view_id)?;
        let tab = self.active_tab()?;
        let cursor = self.active_view_state().offset.min(tab.buffer().len());
        let prefix = tab
            .buffer()
            .read_range(ByteOffset(0), ByteOffset(cursor))
            .ok()?;
        let line = prefix.iter().filter(|&&b| b == b'\n').count() as u64 + 1;
        let line_start = prefix
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        let col = String::from_utf8_lossy(&prefix[line_start..])
            .chars()
            .count() as u64
            + 1;
        Some((path, line, col))
    }

    /// Applies validated LSP text edits atomically in reverse offset order against `expected_rev`.
    pub(crate) fn apply_lsp_text_edits(
        &mut self,
        expected_rev: u64,
        edits: &[kode_lsp::TextEdit],
    ) -> Result<(), String> {
        if edits.is_empty() {
            return Ok(());
        }
        let Some((source, rev)) = self.active_document_snapshot() else {
            return Err("there is no active document".to_owned());
        };
        if rev != expected_rev {
            return Err(tr("dialog-lsp-edit-stale"));
        }
        let mut resolved: Vec<(usize, usize, &str)> = Vec::with_capacity(edits.len());
        for edit in edits {
            let start = utf8_pos_to_byte_offset(&source, edit.range().start())?;
            let end = utf8_pos_to_byte_offset(&source, edit.range().end())?;
            if start > end {
                return Err(tr("dialog-lsp-edit-range"));
            }
            resolved.push((start, end, edit.new_text()));
        }
        resolved.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        // Reject overlapping edit spans up front so no partial edit is applied.
        for pair in resolved.windows(2) {
            if pair[1].1 > pair[0].0 {
                return Err(tr("dialog-lsp-edit-overlap"));
            }
        }
        for (start, end, text) in resolved {
            self.apply_tracked_edit(ByteOffset(start as u64), ByteOffset(end as u64), text, true)?;
        }
        Ok(())
    }

    /// Applies a provisional edit transaction and rolls back cleanly if saving fails.
    pub(crate) fn apply_provisional_format_edits(
        &mut self,
        expected_rev: u64,
        edits: &[kode_lsp::TextEdit],
    ) -> Result<(), String> {
        let Some(doc_id) = self
            .registry
            .active_view()
            .and_then(|v| self.registry.view(v).map(|entry| entry.document_id()))
        else {
            return Err("there is no active document".to_owned());
        };
        self.undo_history.entry(doc_id).or_default().begin_provisional();
        let res = self.apply_lsp_text_edits(expected_rev, edits);
        if res.is_err() {
            if let Some(entry) = self.registry.document_mut(doc_id)
                && let Some(undo_state) = self.undo_history.get_mut(&doc_id)
            {
                let _ = undo_state.rollback_provisional(entry.buffer_mut());
            }
            let _ = self.refresh_active_document();
        } else if let Some(undo_state) = self.undo_history.get_mut(&doc_id) {
            undo_state.commit_provisional();
        }
        res
    }

    /// Applies a primary completion edit and folds `additional` edits (e.g. auto-imports) into
    /// the same undo step via `UndoTree::amend_last_transaction`.
    pub(crate) fn apply_lsp_completion_plan(
        &mut self,
        expected_rev: u64,
        primary: Option<&kode_lsp::TextEdit>,
        additional: &[kode_lsp::TextEdit],
        fallback_edits: &[kode_lsp::TextEdit],
    ) -> Result<(), String> {
        if additional.is_empty() || primary.is_none() {
            return self.apply_lsp_text_edits(expected_rev, fallback_edits);
        }
        let Some(primary_edit) = primary else {
            return Ok(());
        };
        let Some((source, rev)) = self.active_document_snapshot() else {
            return Err("there is no active document".to_owned());
        };
        if rev != expected_rev {
            return Err(tr("dialog-lsp-edit-stale"));
        }
        let p_start = utf8_pos_to_byte_offset(&source, primary_edit.range().start())?;
        let p_end = utf8_pos_to_byte_offset(&source, primary_edit.range().end())?;
        if p_start > p_end {
            return Err(tr("dialog-lsp-edit-range"));
        }
        let p_delta = primary_edit.new_text().len() as isize - (p_end - p_start) as isize;
        let mut extras: Vec<(usize, usize, String)> = Vec::with_capacity(additional.len());
        for edit in additional {
            let s = utf8_pos_to_byte_offset(&source, edit.range().start())?;
            let e = utf8_pos_to_byte_offset(&source, edit.range().end())?;
            if s > e {
                return Err(tr("dialog-lsp-edit-range"));
            }
            if s < p_end && e > p_start {
                return Err(tr("dialog-lsp-edit-overlap"));
            }
            let (ms, me) = if s >= p_end {
                ((s as isize + p_delta).max(0) as usize, (e as isize + p_delta).max(0) as usize)
            } else {
                (s, e)
            };
            extras.push((ms, me, edit.new_text().to_owned()));
        }
        extras.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        for pair in extras.windows(2) {
            if pair[1].1 > pair[0].0 {
                return Err(tr("dialog-lsp-edit-overlap"));
            }
        }
        let Some(view_id) = self.registry.active_view() else {
            return Err("there is no active view".to_owned());
        };
        let Some(doc_id) = self.registry.view(view_id).map(|v| v.document_id()) else {
            return Err("there is no active document".to_owned());
        };
        let entry = self
            .registry
            .document_mut(doc_id)
            .ok_or_else(|| "there is no active document".to_owned())?;
        let buffer = entry.buffer_mut();
        let primary_tx = kode_buffer::EditTransaction::single(
            buffer.revision(),
            ByteOffset(p_start as u64),
            ByteOffset(p_end as u64),
            primary_edit.new_text(),
        );
        let extra_txs = extras
            .into_iter()
            .map(|(s, e, text)| vec![kode_buffer::Edit::new(ByteOffset(s as u64), ByteOffset(e as u64), text)])
            .collect();
        let undo_state = self.undo_history.entry(doc_id).or_default();
        let _ = undo_state.apply_and_amend_transaction(buffer, primary_tx, extra_txs)?;
        let _ = self.refresh_active_document();
        Ok(())
    }

    /// Applies one non-coalescing single-range edit through `UndoTree` (e.g. inline conflict fix).
    pub(crate) fn apply_active_atomic_undo_edit(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        replacement: &str,
    ) -> Result<(), String> {
        self.apply_tracked_edit_non_coalescing(start, end, replacement, None)
    }
}

/// Converts a 0-based `(line, utf8_byte_col)` LSP position into a validated byte offset.
fn utf8_pos_to_byte_offset(source: &str, pos: &kode_lsp::Utf8Position) -> Result<usize, String> {
    let mut line_start = 0_usize;
    let mut current_line = 0_usize;
    while current_line < pos.line() {
        let Some(rel_nl) = source[line_start..].find('\n') else {
            return Err(tr("dialog-lsp-edit-line-oob"));
        };
        line_start += rel_nl + 1;
        current_line += 1;
    }
    let line_end = source[line_start..]
        .find('\n')
        .map_or(source.len(), |rel| line_start + rel);
    let target = line_start.saturating_add(pos.character()).min(line_end);
    if !source.is_char_boundary(target) {
        return Err(tr("dialog-lsp-edit-utf8"));
    }
    Ok(target)
}
