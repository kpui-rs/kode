// @author kongweiguang
#![deny(unsafe_code)]

//! Incremental `textDocument/didChange` diff computation and sync-kind dispatch.

use kode_lsp::{
    AnalysisStamp, DidChangeIncrementalParams, DidChangeParams, LspPosition, LspRange, LspSession,
    TextDocumentContentChangeEvent, TextDocumentSyncKind,
};

/// Computes one minimal UTF-16 ranged change between `old_text` and `new_text`.
///
/// Returns `None` when the two snapshots are byte-identical so no redundant notification is sent.
#[must_use]
pub(crate) fn compute_incremental_change(
    old_text: &str,
    new_text: &str,
) -> Option<TextDocumentContentChangeEvent> {
    if old_text == new_text {
        return None;
    }
    let old_bytes = old_text.as_bytes();
    let new_bytes = new_text.as_bytes();
    let min_len = old_bytes.len().min(new_bytes.len());

    let mut prefix = 0_usize;
    while prefix < min_len && old_bytes[prefix] == new_bytes[prefix] {
        prefix += 1;
    }
    while prefix > 0
        && (!old_text.is_char_boundary(prefix) || !new_text.is_char_boundary(prefix))
    {
        prefix -= 1;
    }

    let mut old_end = old_bytes.len();
    let mut new_end = new_bytes.len();
    while old_end > prefix
        && new_end > prefix
        && old_bytes[old_end - 1] == new_bytes[new_end - 1]
    {
        old_end -= 1;
        new_end -= 1;
    }
    while old_end < old_bytes.len() && !old_text.is_char_boundary(old_end) {
        old_end += 1;
    }
    while new_end < new_bytes.len() && !new_text.is_char_boundary(new_end) {
        new_end += 1;
    }
    if old_end < prefix {
        old_end = prefix;
    }
    if new_end < prefix {
        new_end = prefix;
    }

    let start_pos = utf16_position_at(old_text, prefix);
    let end_pos = utf16_position_at(old_text, old_end);
    let replacement = new_text.get(prefix..new_end)?;
    Some(TextDocumentContentChangeEvent {
        range: Some(LspRange {
            start: start_pos,
            end: end_pos,
        }),
        range_length: None,
        text: replacement.to_owned(),
    })
}

/// Dispatches either incremental or full `didChange` depending on negotiated server `sync_kind`.
pub(crate) fn send_did_change_for_sync_kind(
    session: &LspSession,
    stamp: AnalysisStamp,
    uri: String,
    version: u64,
    previous_text: Option<&str>,
    new_text: &str,
) -> bool {
    match session.sync_kind() {
        TextDocumentSyncKind::None => false,
        TextDocumentSyncKind::Incremental => {
            if let Some(old_text) = previous_text.filter(|old| !old.is_empty()) {
                let Some(change) = compute_incremental_change(old_text, new_text) else {
                    return true;
                };
                let params = DidChangeIncrementalParams {
                    uri,
                    version,
                    changes: vec![change],
                };
                session
                    .did_change_incremental(stamp, params, new_text)
                    .is_ok()
            } else {
                let params = DidChangeParams {
                    uri,
                    version,
                    text: new_text.to_owned(),
                };
                session.did_change(stamp, params).is_ok()
            }
        }
        TextDocumentSyncKind::Full => {
            let params = DidChangeParams {
                uri,
                version,
                text: new_text.to_owned(),
            };
            session.did_change(stamp, params).is_ok()
        }
    }
}

/// Converts a UTF-8 byte offset inside `text` into a 0-based UTF-16 `LspPosition`.
fn utf16_position_at(text: &str, byte_offset: usize) -> LspPosition {
    let clamped = byte_offset.min(text.len());
    let prefix = &text[..clamped];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() as u64;
    let line_start = prefix.rfind('\n').map_or(0, |idx| idx + 1);
    let col_utf16 = text[line_start..clamped]
        .chars()
        .map(|ch| ch.len_utf16() as u64)
        .sum();
    LspPosition {
        line,
        character: col_utf16,
    }
}
