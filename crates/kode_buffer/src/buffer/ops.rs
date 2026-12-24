// @author kongweiguang
#![deny(unsafe_code)]

//! Edit validation, inverse-edit normalization, and bounded source snapshot helpers.

use super::{BufferIoResult, TextBuffer, ValidatedEdits};
use crate::{BufferError, ByteOffset, Edit};
use std::path::Path;

impl TextBuffer {
    /// Validates transaction ranges and captures removed text before candidate edits begin.
    pub(super) fn validate_edits(&self, source: &[Edit]) -> BufferIoResult<ValidatedEdits> {
        let mut edits = source.to_vec();
        edits.sort_by_key(Edit::start);
        let mut previous: Option<&Edit> = None;
        let mut removed = Vec::with_capacity(edits.len());
        for edit in &edits {
            if edit.start().0 > edit.end().0 || edit.end().0 > self.len() {
                return Err(BufferError::SelectionOutOfBounds {
                    offset: edit.end(),
                    doc_len: ByteOffset(self.len()),
                });
            }
            if let Some(prior) = previous {
                // Equal starts stay rejected even for insertions: after sorting, their caller
                // order is ambiguous, while normalized inverse edits never share a start.
                if edit.start().0 < prior.end().0 || edit.start() == prior.start() {
                    return Err(BufferError::ExternalConflict);
                }
            }
            for offset in [edit.start(), edit.end()] {
                if !self.table.is_boundary(offset)? {
                    return Err(BufferError::InvalidUtf8Boundary { offset });
                }
            }
            removed.push(
                self.table
                    .read_range(edit.start(), edit.end())
                    .and_then(|bytes| {
                        String::from_utf8(bytes).map_err(|_| BufferError::InvalidText)
                    })?,
            );
            previous = Some(edit);
        }
        let inserted = edits
            .iter()
            .map(|edit| edit.replacement().to_owned())
            .collect();
        Ok(ValidatedEdits {
            edits,
            removed,
            inserted,
        })
    }
}

/// Builds normalized inverse edits in post-edit coordinates.
///
/// Adjacent pure deletions collapse into one insertion at their shared post-edit offset. The
/// merged replacement preserves original source order, so applying it restores the exact text.
pub(super) fn inverse_edits(validated: &ValidatedEdits) -> BufferIoResult<Vec<Edit>> {
    let mut inverse = Vec::with_capacity(validated.edits.len());
    let mut displacement = 0_i128;
    for ((edit, deleted), inserted) in validated
        .edits
        .iter()
        .zip(&validated.removed)
        .zip(&validated.inserted)
    {
        let start = i128::from(edit.start().0) + displacement;
        let start = u64::try_from(start).map_err(|_| BufferError::OffsetOverflow)?;
        let end = start
            .checked_add(inserted.len() as u64)
            .ok_or(BufferError::OffsetOverflow)?;
        inverse.push(Edit::new(
            ByteOffset(start),
            ByteOffset(end),
            deleted.clone(),
        ));
        displacement +=
            i128::from(inserted.len() as u64) - i128::from(edit.end().0 - edit.start().0);
    }
    Ok(normalize_inverse_edits(inverse))
}

/// Merges inverse edits that share one post-edit offset in deterministic source order.
fn normalize_inverse_edits(edits: Vec<Edit>) -> Vec<Edit> {
    let mut normalized: Vec<Edit> = Vec::with_capacity(edits.len());
    for edit in edits {
        if let Some(previous) = normalized.last_mut()
            && previous.start() == edit.start()
        {
            // Earlier edits in such a group are zero-width; only the last can cover a non-empty
            // post-edit range. Concatenating in source order therefore reproduces the exact text.
            let start = previous.start();
            let end = edit.end();
            let mut replacement =
                String::with_capacity(previous.replacement().len() + edit.replacement().len());
            replacement.push_str(previous.replacement());
            replacement.push_str(edit.replacement());
            *previous = Edit::new(start, end, replacement);
        } else {
            normalized.push(edit);
        }
    }
    normalized
}

/// Copies a changing source through a bounded scratch buffer into a create-new sibling.
pub(super) fn copy_live_source(source: &Path, destination: &Path) -> BufferIoResult<()> {
    use std::io::{Read, Write};

    let mut input = std::fs::File::open(source).map_err(|_| BufferError::IoFailure)?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|_| BufferError::IoFailure)?;
    let mut chunk = vec![0_u8; 256 * 1024];
    loop {
        let count = input.read(&mut chunk).map_err(|_| BufferError::IoFailure)?;
        if count == 0 {
            break;
        }
        output
            .write_all(&chunk[..count])
            .map_err(|_| BufferError::IoFailure)?;
    }
    output.sync_all().map_err(|_| BufferError::IoFailure)
}
