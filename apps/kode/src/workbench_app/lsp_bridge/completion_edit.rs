// @author kongweiguang
#![deny(unsafe_code)]

//! Completion edit coalescing and keyboard selection helpers for [`super::LspBridge`].

use kode_lsp::{CompletionTransaction, TextEdit, Utf8Position, Utf8Range};

use super::LspBridge;

/// Merges a multi-edit completion transaction into one contiguous source replacement.
///
/// The shared editor path applies one `TextEdit` per undo history entry, so collapsing the
/// primary and additional edits into one span guarantees a single undo step.
pub(crate) fn merge_transaction_edits(
    source: &str,
    tx: CompletionTransaction,
) -> CompletionTransaction {
    if tx.edits.len() <= 1 {
        return tx;
    }
    let Some(first) = tx.edits.first() else {
        return tx;
    };
    let Some(last) = tx.edits.last() else {
        return tx;
    };
    let start = *first.range().start();
    let end = *last.range().end();
    let (Some(start_byte), Some(end_byte), Ok(range)) = (
        position_to_byte(source, start),
        position_to_byte(source, end),
        Utf8Range::new(start, end),
    ) else {
        return tx;
    };
    if start_byte > end_byte || tx.result_text.len() < source.len() {
        return tx;
    }
    let delta = tx.result_text.len() - source.len();
    let Some(new_end) = end_byte.checked_add(delta) else {
        return tx;
    };
    if new_end > tx.result_text.len() || !tx.result_text.is_char_boundary(start_byte) {
        return tx;
    }
    let Some(new_end_clamped) = tx.result_text.get(..new_end).map(str::len) else {
        return tx;
    };
    if !tx.result_text.is_char_boundary(new_end_clamped) {
        return tx;
    }
    let merged_text = &tx.result_text[start_byte..new_end_clamped];
    let edits = vec![TextEdit::new(range, merged_text)];
    CompletionTransaction {
        document_version: tx.document_version,
        edits,
        result_text: tx.result_text,
        snippet_caret_offset: tx.snippet_caret_offset,
        snippet_tabstops: tx.snippet_tabstops,
    }
}

/// Converts a validated UTF-8 byte-column position into a source byte offset.
fn position_to_byte(source: &str, pos: Utf8Position) -> Option<usize> {
    let mut offset = 0_usize;
    for _ in 0..pos.line() {
        let next = source[offset..].find('\n')?;
        offset += next + 1;
    }
    let line_end = source[offset..]
        .find('\n')
        .map_or(source.len(), |rel| offset + rel);
    let target = offset.saturating_add(pos.character());
    (target <= line_end && source.is_char_boundary(target)).then_some(target)
}

impl LspBridge {
    /// Moves keyboard completion selection to the next ranked row.
    pub(crate) fn select_completion_next(&mut self) {
        self.completion.select_next();
    }

    /// Moves keyboard completion selection to the previous ranked row.
    pub(crate) fn select_completion_prev(&mut self) {
        self.completion.select_prev();
    }

    /// Returns the currently selected completion row index.
    pub(crate) fn selected_completion_index(&self) -> usize {
        self.completion.selected_index()
    }

    /// Returns whether the completion popup owns keyboard selection.
    pub(crate) fn completion_is_open(&self) -> bool {
        self.completion.is_open()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_lsp::{CompletionEditItem, CompletionEditMode, CompletionPopupState};

    /// Builds one completion item with primary and additional edits.
    fn item() -> CompletionEditItem {
        let primary = Utf8Range::new(Utf8Position::new(1, 4), Utf8Position::new(1, 5))
            .unwrap_or_else(|err| panic!("range: {err:?}"));
        let import = Utf8Range::new(Utf8Position::new(0, 0), Utf8Position::new(0, 0))
            .unwrap_or_else(|err| panic!("range: {err:?}"));
        CompletionEditItem::with_primary_edit("add", TextEdit::new(primary, "add(1, 2)"))
            .with_additional_edits(vec![TextEdit::new(import, "use math::add;\n")])
    }

    /// Accepting a completion with additional edits produces one merged replacement span.
    #[test]
    fn completion_accept_merges_additional_edits_into_one_edit() {
        let source = "fn main() {\n    a\n}\n";
        let mut popup = CompletionPopupState::new();
        popup
            .open(3, vec![item()], false)
            .unwrap_or_else(|err| panic!("open: {err:?}"));
        let tx = popup
            .accept_selected(source, 3, false, CompletionEditMode::Insert)
            .unwrap_or_else(|err| panic!("accept: {err:?}"));
        assert_eq!(tx.edits.len(), 2);
        let merged = merge_transaction_edits(source, tx);
        assert_eq!(merged.edits.len(), 1);
        assert_eq!(merged.edits[0].range().start().line(), 0);
        assert_eq!(merged.edits[0].range().end().line(), 1);
        assert!(merged.edits[0].new_text().contains("use math::add;"));
        assert!(merged.result_text.contains("add(1, 2)"));
    }
}
