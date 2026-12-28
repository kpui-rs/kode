// @author kongweiguang
#![deny(unsafe_code)]

//! Pre/post-mutation edit delta capture and inverse composition for the editor projection.

use kode_buffer::{ByteOffset, Edit, TextBuffer};

use super::EditDelta;

/// Pre-mutation half of an edit delta captured while the buffer still has old coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditDeltaStart {
    old_start_line: u64,
    old_end_line: u64,
    old_start_byte: u64,
    old_end_byte: u64,
}

impl EditDelta {
    /// Captures old line/byte bounds before the buffer is mutated.
    pub(crate) fn capture_before(
        buffer: &TextBuffer,
        start: ByteOffset,
        end: ByteOffset,
    ) -> Result<EditDeltaStart, String> {
        let old_start_line = buffer
            .offset_to_line_col(start)
            .map_err(|error| format!("edit start line lookup failed: {error}"))?
            .line;
        // The replaced region always owns the physical line containing `end` as well; this
        // keeps deletes ending at a line start or EOF consistent with `FoldingMap::apply_edit`.
        let old_end_line = buffer
            .offset_to_line_col(end)
            .map_err(|error| format!("edit end line lookup failed: {error}"))?
            .line
            .saturating_add(1);
        Ok(EditDeltaStart {
            old_start_line,
            old_end_line,
            old_start_byte: start.0,
            old_end_byte: end.0,
        })
    }

    /// Completes the delta after mutation using the actual post-edit line table.
    pub(crate) fn finish(
        before: EditDeltaStart,
        buffer: &TextBuffer,
        new_end_byte: u64,
    ) -> Result<Self, String> {
        let new_total_lines = buffer.line_count();
        let new_end_line = buffer
            .offset_to_line_col(ByteOffset(new_end_byte))
            .map_err(|error| format!("edit new end line lookup failed: {error}"))?
            .line;
        let inserted_lines = new_end_line
            .saturating_sub(before.old_start_line)
            .saturating_add(1);
        Ok(Self {
            old_start_line: before.old_start_line,
            old_end_line: before.old_end_line,
            inserted_lines,
            new_total_lines,
            old_start_byte: before.old_start_byte,
            old_end_byte: before.old_end_byte,
            new_end_byte,
        })
    }

    /// Builds a delta for an edit already described in sequential state coordinates.
    pub(crate) const fn from_parts(
        old_start_line: u64,
        old_end_line: u64,
        inserted_lines: u64,
        new_total_lines: u64,
        old_start_byte: u64,
        old_end_byte: u64,
        new_end_byte: u64,
    ) -> Self {
        Self {
            old_start_line,
            old_end_line,
            inserted_lines,
            new_total_lines,
            old_start_byte,
            old_end_byte,
            new_end_byte,
        }
    }

    /// Returns the inverse transformation valid immediately after this delta was applied.
    pub(crate) const fn inverted(&self) -> Self {
        let removed = self.old_end_line.saturating_sub(self.old_start_line);
        let removed_bytes = self.old_end_byte.saturating_sub(self.old_start_byte);
        Self {
            old_start_line: self.old_start_line,
            old_end_line: self.old_start_line.saturating_add(self.inserted_lines),
            inserted_lines: removed,
            new_total_lines: self
                .new_total_lines
                .saturating_add(removed)
                .saturating_sub(self.inserted_lines),
            old_start_byte: self.old_start_byte,
            old_end_byte: self.new_end_byte,
            new_end_byte: self.old_start_byte.saturating_add(removed_bytes),
        }
    }
}

/// Builds sequential deltas matching descending transaction application order.
pub(crate) fn deltas_for_edits(buffer: &TextBuffer, edits: &[Edit]) -> Vec<EditDelta> {
    let mut ordered = edits.to_vec();
    ordered.sort_by_key(|edit| std::cmp::Reverse(edit.start().0));
    let mut running_total = buffer.line_count();
    let mut deltas = Vec::with_capacity(ordered.len());
    for edit in &ordered {
        let old_start_line = buffer
            .offset_to_line_col(edit.start())
            .map_or(0, |position| position.line);
        let old_end_line = buffer
            .offset_to_line_col(edit.end())
            .map_or(0, |position| position.line)
            .saturating_add(1);
        let inserted_lines = (edit.replacement().matches('\n').count() as u64).saturating_add(1);
        let removed = old_end_line.saturating_sub(old_start_line);
        running_total = running_total
            .saturating_add(inserted_lines)
            .saturating_sub(removed);
        deltas.push(EditDelta::from_parts(
            old_start_line,
            old_end_line,
            inserted_lines,
            running_total,
            edit.start().0,
            edit.end().0,
            edit.start()
                .0
                .saturating_add(edit.replacement().len() as u64),
        ));
    }
    deltas
}
