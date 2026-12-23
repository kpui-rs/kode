// @author kongweiguang

//! Edit validation and bounded source snapshot helpers.

use super::{BufferIoResult, TextBuffer, ValidatedEdits};
use crate::{BufferError, ByteOffset, Edit, LineEnding};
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
            if let Some(prior) = previous
                && (edit.start().0 < prior.end().0 || edit.start() == prior.start())
            {
                return Err(BufferError::ExternalConflict);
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
            .map(|edit| normalize_line_endings(edit.replacement(), self.metadata.line_ending))
            .collect();
        Ok(ValidatedEdits {
            edits,
            removed,
            inserted,
        })
    }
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

/// Normalizes inserted line endings to the document's preferred convention.
pub(super) fn normalize_line_endings(text: &str, line_ending: LineEnding) -> String {
    let mut output = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            output.push_str(line_ending.as_str());
        } else if character == '\n' {
            output.push_str(line_ending.as_str());
        } else {
            output.push(character);
        }
    }
    output
}
