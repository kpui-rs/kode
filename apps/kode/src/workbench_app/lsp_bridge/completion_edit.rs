// @author kongweiguang
#![deny(unsafe_code)]

//! Completion edit coalescing, origin-based client filtering, snippet expansion, and windowing.

use std::ops::Range;
use std::time::Instant;

use kode_lsp::{
    CompletionEditMode, CompletionSuppressed, CompletionTransaction, HoverContent,
    SnippetTabstop, TextEdit, Utf8Position, Utf8Range, plan_completion_transaction_with_cursor,
};

use super::LspBridge;
use super::types::{COMPLETION_DEBOUNCE, CompletionOrigin};

/// Default number of completion rows shown inside the scrollable sliding window.
pub(crate) const COMPLETION_VISIBLE_ROWS: usize = 10;

/// Result of accepting a completion item with separate primary and auto-import edits.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Gate 3 wiring: apply primary + amend auto-imports + snippet caret")
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CompletionAcceptPlan {
    /// Combined edit list for single-call callers.
    pub(crate) transaction: CompletionTransaction,
    /// Primary identifier/snippet insertion edit applied as the main undo step.
    pub(crate) primary_edit: Option<TextEdit>,
    /// Follow-up edits (for example auto-imports) meant for `UndoTree::amend_last_transaction`.
    pub(crate) additional_edits: Vec<TextEdit>,
    /// Relative UTF-8 byte caret position inside the expanded primary snippet text.
    pub(crate) snippet_caret_offset: Option<usize>,
    /// Ordered snippet tabstops relative to the expanded primary text.
    pub(crate) snippet_tabstops: Vec<SnippetTabstop>,
}

/// Computes a scrollable sliding window keeping `selected` comfortably visible.
#[must_use]
pub(crate) fn sliding_window(total: usize, selected: usize, max_visible: usize) -> Range<usize> {
    if total == 0 || max_visible == 0 {
        return 0..0;
    }
    if total <= max_visible {
        return 0..total;
    }
    let clamped = selected.min(total - 1);
    let start = if clamped >= max_visible {
        clamped - max_visible + 1
    } else {
        0
    };
    let end = (start + max_visible).min(total);
    start..end
}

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
    /// Installs negotiated server completion and signature trigger characters.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Gate 3 wiring: sync server caps triggers into LspBridge")
    )]
    pub(crate) fn set_server_triggers(
        &mut self,
        completion_triggers: Vec<char>,
        signature_triggers: Vec<char>,
    ) {
        self.completion_rt.trigger_chars = completion_triggers;
        self.signature_help.trigger_chars = signature_triggers;
    }

    /// Returns whether `ch` is an immediate completion trigger (server caps or `.`/`:`).
    #[must_use]
    pub(crate) fn is_completion_trigger_char(&self, ch: char) -> bool {
        ch == '.' || ch == ':' || self.completion_rt.trigger_chars.contains(&ch)
    }

    /// Opens completion capturing `origin` so continued typing filters client-side cleanly.
    pub(crate) fn open_completion_with_origin(
        &mut self,
        doc_version: u64,
        prefix_start_col: usize,
        items: Vec<kode_lsp::CompletionEditItem>,
        prefix: &str,
        trigger_char: Option<char>,
        ime_composing: bool,
    ) -> Result<(), CompletionSuppressed> {
        let res = super::intelligence::open_ranked_completion(
            &mut self.completion,
            doc_version,
            items,
            prefix,
            ime_composing,
        );
        if res.is_ok() {
            self.completion_requests_sent = self.completion_requests_sent.saturating_add(1);
            self.completion_rt.origin = Some(CompletionOrigin {
                doc_version,
                prefix_start_col,
                extra_typed_chars: 0,
                trigger_char,
            });
            self.completion_rt.scroll_offset = 0;
            self.completion_rt.resolved_docs.clear();
            self.completion_rt.pending_resolve_index = None;
            self.completion_rt.due = None;
        }
        res
    }

    /// Handles a typed character for auto-completion trigger or client-side filtering.
    ///
    /// Returns `Some(Some(trigger_char))` when an immediate server query should fire,
    /// `Some(None)` when a debounced query was scheduled, or `None` when filtered locally.
    pub(crate) fn on_completion_char_typed(
        &mut self,
        ch: char,
        current_prefix: &str,
        now: Instant,
    ) -> Option<Option<char>> {
        if self.completion.is_open() {
            if ch.is_alphanumeric() || ch == '_' {
                if let Some(origin) = self.completion_rt.origin.as_mut() {
                    origin.extra_typed_chars = origin.extra_typed_chars.saturating_add(1);
                }
                self.completion.set_filter(current_prefix.to_owned());
                self.completion_rt.scroll_offset = 0;
                return None;
            }
            if !self.is_completion_trigger_char(ch) {
                self.close_completion_with_origin();
                return None;
            }
        }
        if self.is_completion_trigger_char(ch) {
            self.completion_rt.due = None;
            return Some(Some(ch));
        }
        if ch.is_alphanumeric() || ch == '_' {
            self.completion_rt.due = Some((now + COMPLETION_DEBOUNCE, None));
            return Some(None);
        }
        None
    }

    /// Updates client-side completion filtering on Backspace without triggering `VersionMismatch`.
    pub(crate) fn on_completion_backspace(&mut self, current_prefix: &str, col_byte: usize) {
        if !self.completion.is_open() {
            return;
        }
        let close = self
            .completion_rt
            .origin
            .as_ref()
            .is_some_and(|origin| col_byte < origin.prefix_start_col);
        if close {
            self.close_completion_with_origin();
            return;
        }
        if let Some(origin) = self.completion_rt.origin.as_mut() {
            origin.extra_typed_chars = origin.extra_typed_chars.saturating_sub(1);
        }
        self.completion.set_filter(current_prefix.to_owned());
        self.completion_rt.scroll_offset = 0;
    }

    /// Fires once when the `120 ms` identifier completion debounce expires.
    pub(crate) fn poll_completion_due(&mut self, now: Instant) -> Option<Option<char>> {
        let (due, trigger) = self.completion_rt.due?;
        if now >= due {
            self.completion_rt.due = None;
            Some(trigger)
        } else {
            None
        }
    }

    /// Accepts the selected item using `origin` + `cursor` so typing never causes `VersionMismatch`.
    ///
    /// Snippet items expand through `kode_lsp::expand_snippet` (zero raw `$1` written into the
    /// buffer), and `additional_edits` (auto-imports) are returned separately so callers can fold
    /// them into the same undo entry via `kode_buffer::UndoTree::amend_last_transaction`.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Gate 3 wiring: apply primary + amend auto-imports + snippet caret")
    )]
    pub(crate) fn accept_completion_at_cursor(
        &mut self,
        source: &str,
        actual_version: u64,
        cursor: Utf8Position,
        ime_composing: bool,
        mode: CompletionEditMode,
    ) -> Result<CompletionAcceptPlan, CompletionSuppressed> {
        if ime_composing {
            return Err(CompletionSuppressed::ImeComposing);
        }
        let item = self
            .completion
            .selected_item()
            .cloned()
            .ok_or(CompletionSuppressed::EmptySelection)?;
        let expected_version = self
            .completion_rt
            .origin
            .as_ref()
            .map_or(self.completion.document_version(), |o| {
                // Allow client-side filtering across revisions when the origin tracks typing.
                if actual_version >= o.doc_version {
                    actual_version
                } else {
                    o.doc_version
                }
            });
        // Adjust primary edit / InsertReplaceEdit when the user kept typing after opening the list.
        // Per LSP spec, `textEdit` overrides `insertText`, so preserve its `new_text` verbatim.
        let mut adjusted = item;
        if let Some(extra) = self
            .completion_rt
            .origin
            .as_ref()
            .map(|o| o.extra_typed_chars)
            && extra > 0
            && (adjusted.primary_edit.is_some() || adjusted.insert_replace.is_some())
            && let Ok(word_range) = kode_lsp::word_prefix_range(source, cursor)
        {
            if let Some(edit) = adjusted.primary_edit.take() {
                adjusted.insert_text = Some(edit.new_text().to_owned());
            } else if let Some((_ins, _rep, new_text)) = adjusted.insert_replace.take() {
                adjusted.insert_text = Some(new_text);
            }
            adjusted.fallback_range = Some(word_range);
        }
        let raw_additional = adjusted.additional_edits.clone();
        let tx = plan_completion_transaction_with_cursor(
            source,
            expected_version,
            actual_version,
            ime_composing,
            &adjusted,
            mode,
            cursor,
        )?;
        let primary_edit = tx
            .edits
            .iter()
            .find(|e| !raw_additional.contains(e))
            .cloned();
        let additional_edits: Vec<TextEdit> = tx
            .edits
            .iter()
            .filter(|e| raw_additional.contains(e))
            .cloned()
            .collect();
        let snippet_caret_offset = tx.snippet_caret_offset;
        let snippet_tabstops = tx.snippet_tabstops.clone();
        let merged = merge_transaction_edits(source, tx);
        self.close_completion_with_origin();
        Ok(CompletionAcceptPlan {
            transaction: merged,
            primary_edit,
            additional_edits,
            snippet_caret_offset,
            snippet_tabstops,
        })
    }

    /// Caches lazily resolved documentation returned by `completionItem/resolve`.
    pub(crate) fn store_resolved_completion_doc(&mut self, index: usize, doc: HoverContent) {
        self.completion_rt.resolved_docs.insert(index, doc);
        if self.completion_rt.pending_resolve_index == Some(index) {
            self.completion_rt.pending_resolve_index = None;
        }
    }

    /// Returns cached lazy documentation for the given completion row index.
    #[must_use]
    pub(crate) fn resolved_completion_doc(&self, index: usize) -> Option<&HoverContent> {
        self.completion_rt.resolved_docs.get(&index)
    }

    /// Returns the currently highlighted completion item's documentation (resolved or inline).
    #[must_use]
    pub(crate) fn selected_completion_doc(&self) -> Option<&HoverContent> {
        let idx = self.completion.selected_index();
        self.resolved_completion_doc(idx)
            .or_else(|| self.completion.selected_item()?.documentation.as_ref())
    }

    /// Closes the completion popup and clears its origin, debounce, and resolve cache.
    pub(crate) fn close_completion_with_origin(&mut self) {
        self.completion.close();
        self.completion_rt.origin = None;
        self.completion_rt.due = None;
        self.completion_rt.scroll_offset = 0;
        self.completion_rt.resolved_docs.clear();
        self.completion_rt.pending_resolve_index = None;
    }

    /// Moves keyboard completion selection to the next ranked row and updates the scroll window.
    pub(crate) fn select_completion_next(&mut self) {
        self.completion.select_next();
        self.sync_completion_scroll();
    }

    /// Moves keyboard completion selection to the previous ranked row and updates the scroll window.
    pub(crate) fn select_completion_prev(&mut self) {
        self.completion.select_prev();
        self.sync_completion_scroll();
    }

    /// Keeps `scroll_offset` aligned with the currently selected completion row.
    pub(crate) fn sync_completion_scroll(&mut self) {
        let total = self.completion.visible_items().len();
        let win = sliding_window(total, self.completion.selected_index(), COMPLETION_VISIBLE_ROWS);
        self.completion_rt.scroll_offset = win.start;
    }

    /// Returns the currently selected completion row index.
    pub(crate) fn selected_completion_index(&self) -> usize {
        self.completion.selected_index()
    }

    /// Returns whether the completion popup owns keyboard selection.
    pub(crate) fn completion_is_open(&self) -> bool {
        self.completion.is_open()
    }

    /// Returns the active completion origin snapshot, if open.
    #[cfg(test)]
    pub(crate) const fn completion_origin(&self) -> Option<&CompletionOrigin> {
        self.completion_rt.origin.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_lsp::{CompletionEditItem, CompletionPopupState};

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

    #[test]
    fn insert_replace_edit_with_extra_typed_chars_does_not_duplicate_prefix() {
        let mut bridge = LspBridge::new();
        let ins = Utf8Range::new(Utf8Position::new(0, 4), Utf8Position::new(0, 5))
            .unwrap_or_else(|err| panic!("ins range: {err:?}"));
        let rep = Utf8Range::new(Utf8Position::new(0, 4), Utf8Position::new(0, 5))
            .unwrap_or_else(|err| panic!("rep range: {err:?}"));
        let mut item = CompletionEditItem {
            label: "println!".to_owned(),
            insert_text: Some("stale_insert".to_owned()),
            insert_text_format: Some(2),
            ..CompletionEditItem::default()
        };
        item = item.with_insert_replace(ins, rep, "println!(\"$1\")");

        bridge
            .open_completion_with_origin(1, 4, vec![item], "p", None, false)
            .unwrap_or_else(|err| panic!("open: {err:?}"));
        let now = Instant::now();
        assert_eq!(bridge.on_completion_char_typed('r', "pr", now), None);
        assert_eq!(bridge.on_completion_char_typed('i', "pri", now), None);

        let live_source = "    pri\n";
        let outcome = bridge
            .accept_completion_at_cursor(
                live_source,
                3,
                Utf8Position::new(0, 7),
                false,
                CompletionEditMode::Replace,
            )
            .unwrap_or_else(|err| panic!("accept failed: {err:?}"));
        assert_eq!(outcome.transaction.result_text, "    println!(\"\")\n");
        assert!(!outcome.transaction.result_text.contains("stale_insert"));
        assert!(!outcome.transaction.result_text.contains("$1"));
    }
}
