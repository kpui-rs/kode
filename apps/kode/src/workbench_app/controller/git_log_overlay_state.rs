// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 9 controller accessors supporting LSP atomic completion edits and nav history.

mod lsp_live;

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

    /// Starts an explicitly consented external LSP server rooted at the active workspace.
    pub(crate) fn start_consented_lsp_server(
        &mut self,
        program: &str,
        args: &[String],
    ) -> Result<(), String> {
        self.lsp
            .start_external_server_in_dir(program, args, Some(&self.root))?;
        self.sync_active_doc_to_lsp();
        Ok(())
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
