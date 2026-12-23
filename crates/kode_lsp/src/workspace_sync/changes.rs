// @author kongweiguang
#![deny(unsafe_code)]

//! Sequential incremental change encoding over a validated source snapshot.

use crate::error::LspError;
use crate::features::TextEdit;
use crate::features::position::{encode_range, encoded_length, position_to_offset};
use crate::position::{PositionCodec, PositionEncodingKind};
use crate::protocol::TextDocumentContentChangeEvent;

/// Builds a new source and equivalent descending ranged LSP changes from UTF-8 edits.
pub(super) fn apply_incremental_changes(
    original: &str,
    edits: &[TextEdit],
    encoding: PositionEncodingKind,
) -> Result<(String, Vec<TextDocumentContentChangeEvent>), LspError> {
    let mut ranges = edits
        .iter()
        .map(|edit| {
            let start = position_to_offset(original, edit.range().start())?;
            let end = position_to_offset(original, edit.range().end())?;
            if start > end {
                return Err(LspError::Protocol("text edit range is reversed".into()));
            }
            Ok((start, end, edit))
        })
        .collect::<Result<Vec<_>, LspError>>()?;
    ranges.sort_by_key(|(start, end, _)| (*start, *end));
    for pair in ranges.windows(2) {
        let (previous_start, previous_end, _) = pair[0];
        let (next_start, _, _) = pair[1];
        if next_start < previous_end || (next_start == previous_start && next_start == previous_end)
        {
            return Err(LspError::OverlappingEdits("active document".into()));
        }
    }
    ranges.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));
    let codec = PositionCodec::new(encoding);
    let mut updated = original.to_owned();
    let mut changes = Vec::with_capacity(ranges.len());
    for (start, end, edit) in ranges {
        let replaced = updated.get(start..end).ok_or_else(|| {
            LspError::Protocol("incremental edit offsets no longer match the source".into())
        })?;
        let range_length = encoded_length(replaced, encoding)?;
        let range = encode_range(edit.range(), &updated, codec)?;
        changes.push(TextDocumentContentChangeEvent {
            range: Some(range),
            range_length: Some(range_length),
            text: edit.new_text().to_owned(),
        });
        updated.replace_range(start..end, edit.new_text());
    }
    Ok((updated, changes))
}
