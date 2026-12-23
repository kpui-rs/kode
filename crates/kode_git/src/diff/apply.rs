// @author kongweiguang

//! Dual-revision, context-checked hunk patch transactions.

use super::model::{DiffHunk, DiffRow};
use crate::{DiffError, HunkId, RepositoryRevision};
use kode_buffer::DocumentRevision;

/// Applies the working-tree side of a hunk to an index or base text snapshot.
pub fn stage_hunk(
    hunk: &DiffHunk,
    current_index_text: &str,
    expected_repo: RepositoryRevision,
    actual_repo: RepositoryRevision,
    expected_doc: DocumentRevision,
    actual_doc: DocumentRevision,
    binary_file: bool,
) -> Result<String, DiffError> {
    apply_hunk(
        hunk,
        current_index_text,
        ApplyRevisions {
            expected_repo,
            actual_repo,
            expected_doc,
            actual_doc,
        },
        binary_file,
        ApplyDirection::Stage,
    )
}

/// Restores the base or index side of a hunk in the working-tree text.
pub fn revert_hunk(
    hunk: &DiffHunk,
    current_working_text: &str,
    expected_repo: RepositoryRevision,
    actual_repo: RepositoryRevision,
    expected_doc: DocumentRevision,
    actual_doc: DocumentRevision,
    binary_file: bool,
) -> Result<String, DiffError> {
    apply_hunk(
        hunk,
        current_working_text,
        ApplyRevisions {
            expected_repo,
            actual_repo,
            expected_doc,
            actual_doc,
        },
        binary_file,
        ApplyDirection::Revert,
    )
}

#[derive(Clone, Copy)]
enum ApplyDirection {
    Stage,
    Revert,
}

#[derive(Clone, Copy)]
struct ApplyRevisions {
    expected_repo: RepositoryRevision,
    actual_repo: RepositoryRevision,
    expected_doc: DocumentRevision,
    actual_doc: DocumentRevision,
}

/// Validates both revisions and exact hunk context before constructing replacement text.
fn apply_hunk(
    hunk: &DiffHunk,
    current_text: &str,
    revisions: ApplyRevisions,
    binary_file: bool,
    direction: ApplyDirection,
) -> Result<String, DiffError> {
    hunk.header.validate_hunk_apply(
        revisions.expected_repo,
        revisions.actual_repo,
        revisions.expected_doc,
        revisions.actual_doc,
    )?;
    if binary_file || current_text.as_bytes().contains(&0) {
        return Err(DiffError::BinaryFile);
    }
    let (start_line, expected_lines, replacement_lines) =
        hunk_sides(hunk, direction, current_text)?;
    let current_lines = source_lines(current_text);
    let end_line = start_line
        .checked_add(expected_lines.len())
        .ok_or_else(|| conflict(hunk.header.id()))?;
    let current_slice = current_lines
        .get(start_line..end_line)
        .ok_or_else(|| conflict(hunk.header.id()))?;
    if !current_slice
        .iter()
        .zip(&expected_lines)
        .all(|(actual, expected)| *actual == expected.as_str())
    {
        return Err(conflict(hunk.header.id()));
    }
    let line_ending = if current_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut output = Vec::with_capacity(
        current_lines
            .len()
            .saturating_sub(expected_lines.len())
            .saturating_add(replacement_lines.len()),
    );
    output.extend_from_slice(&current_lines[..start_line]);
    output.extend(replacement_lines.iter().map(String::as_str));
    output.extend_from_slice(&current_lines[end_line..]);
    let mut result = output.join(line_ending);
    if current_text.ends_with('\n') && !result.is_empty() {
        result.push_str(line_ending);
    }
    Ok(result)
}

/// Selects the expected side, replacement side, and line origin for one transaction direction.
fn hunk_sides(
    hunk: &DiffHunk,
    direction: ApplyDirection,
    current_text: &str,
) -> Result<(usize, Vec<String>, Vec<String>), DiffError> {
    let (start, expected_count, replacement_count) = match direction {
        ApplyDirection::Stage => (
            hunk.header.old_start(),
            hunk.header.old_lines(),
            hunk.header.new_lines(),
        ),
        ApplyDirection::Revert => (
            hunk.header.new_start(),
            hunk.header.new_lines(),
            hunk.header.old_lines(),
        ),
    };
    let mut expected = Vec::new();
    let mut replacement = Vec::new();
    for row in &hunk.rows {
        match (direction, row) {
            (ApplyDirection::Stage, DiffRow::Equal(line)) => {
                expected.push(line.text().to_owned());
                replacement.push(line.text().to_owned());
            }
            (ApplyDirection::Stage, DiffRow::Removed(line)) => {
                expected.push(line.text().to_owned());
            }
            (ApplyDirection::Stage, DiffRow::Added(line)) => {
                replacement.push(line.text().to_owned());
            }
            (ApplyDirection::Stage, DiffRow::Modified { old, new, .. }) => {
                expected.push(old.text().to_owned());
                replacement.push(new.text().to_owned());
            }
            (ApplyDirection::Revert, DiffRow::Equal(line)) => {
                expected.push(line.text().to_owned());
                replacement.push(line.text().to_owned());
            }
            (ApplyDirection::Revert, DiffRow::Added(line)) => {
                expected.push(line.text().to_owned());
            }
            (ApplyDirection::Revert, DiffRow::Removed(line)) => {
                replacement.push(line.text().to_owned());
            }
            (ApplyDirection::Revert, DiffRow::Modified { old, new, .. }) => {
                expected.push(new.text().to_owned());
                replacement.push(old.text().to_owned());
            }
            (_, DiffRow::Gap) => {}
        }
    }
    if expected.len() as u64 != expected_count || replacement.len() as u64 != replacement_count {
        return Err(conflict(hunk.header.id()));
    }
    let zero_based = if expected_count == 0 {
        start
    } else {
        start.saturating_sub(1)
    };
    let start_line = usize::try_from(zero_based).map_err(|_| conflict(hunk.header.id()))?;
    if start_line > source_lines(current_text).len() {
        return Err(conflict(hunk.header.id()));
    }
    Ok((start_line, expected, replacement))
}

/// Splits logical lines while retaining empty interior rows and ignoring CR in CRLF endings.
fn source_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<_> = text.split('\n').collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    lines
        .into_iter()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// Creates a structured conflict tied to the selected hunk.
fn conflict(id: HunkId) -> DiffError {
    DiffError::Conflict { hunk: id }
}
