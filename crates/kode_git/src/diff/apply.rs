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
    apply_hunk_content(hunk, current_text, binary_file, direction)
}

/// Applies a stage-side hunk after the Git transaction has checked live repository identity.
pub(crate) fn apply_stage_hunk_exact(
    hunk: &DiffHunk,
    current_index_text: &str,
) -> Result<String, DiffError> {
    apply_hunk_content(hunk, current_index_text, false, ApplyDirection::Stage)
}

/// Applies an unstage-side hunk after the Git transaction has checked live repository identity.
pub(crate) fn apply_unstage_hunk_exact(
    hunk: &DiffHunk,
    current_index_text: &str,
) -> Result<String, DiffError> {
    apply_hunk_content(hunk, current_index_text, false, ApplyDirection::Revert)
}

/// Splices complete source lines so each retained or inserted terminator stays byte-exact.
fn apply_hunk_content(
    hunk: &DiffHunk,
    current_text: &str,
    binary_file: bool,
    direction: ApplyDirection,
) -> Result<String, DiffError> {
    if binary_file || current_text.as_bytes().contains(&0) {
        return Err(DiffError::BinaryFile);
    }
    if hunk.header.old_lines() == 0 && hunk.header.new_lines() == 0 {
        return Err(conflict(hunk.header.id()));
    }
    let (start_line, expected_lines, replacement_lines) = hunk_sides(hunk, direction)?;
    let current_lines = source_lines(current_text);
    let Some(end_line) = start_line.checked_add(expected_lines.len()) else {
        return Err(conflict(hunk.header.id()));
    };
    if end_line > current_lines.len() || start_line > current_lines.len() {
        return Err(conflict(hunk.header.id()));
    }
    if !current_lines[start_line..end_line]
        .iter()
        .zip(&expected_lines)
        .all(|(actual, expected)| {
            actual.content == expected.content && actual.ending == expected.ending
        })
    {
        return Err(conflict(hunk.header.id()));
    }

    let start_offset = current_lines
        .get(start_line)
        .map_or(current_text.len(), |line| line.start);
    let end_offset = current_lines
        .get(end_line)
        .map_or(current_text.len(), |line| line.start);
    let replacement_bytes = replacement_lines
        .iter()
        .try_fold(0_usize, |size, line| {
            size.checked_add(line.content.len())?
                .checked_add(line.ending.len())
        })
        .ok_or_else(|| conflict(hunk.header.id()))?;
    let capacity = current_text
        .len()
        .checked_sub(end_offset.saturating_sub(start_offset))
        .and_then(|size| size.checked_add(replacement_bytes))
        .ok_or_else(|| conflict(hunk.header.id()))?;
    let mut result = Vec::new();
    result
        .try_reserve_exact(capacity)
        .map_err(|_| conflict(hunk.header.id()))?;
    result.extend_from_slice(&current_text.as_bytes()[..start_offset]);
    for line in replacement_lines {
        result.extend_from_slice(line.content.as_bytes());
        result.extend_from_slice(line.ending.as_bytes());
    }
    result.extend_from_slice(&current_text.as_bytes()[end_offset..]);
    String::from_utf8(result).map_err(|_| conflict(hunk.header.id()))
}

#[derive(Clone, Copy)]
struct HunkLine<'a> {
    content: &'a str,
    ending: &'a str,
}

impl<'a> HunkLine<'a> {
    /// Borrows both byte regions retained by a diff line without rebuilding its terminator.
    fn from_diff_line(line: &'a super::model::DiffLine) -> Self {
        Self {
            content: line.text(),
            ending: line.line_ending(),
        }
    }
}

struct SourceLine<'a> {
    start: usize,
    content: &'a str,
    ending: &'a str,
}

/// Selects the expected side, replacement side, and line origin for one transaction direction.
fn hunk_sides(
    hunk: &DiffHunk,
    direction: ApplyDirection,
) -> Result<(usize, Vec<HunkLine<'_>>, Vec<HunkLine<'_>>), DiffError> {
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
            (ApplyDirection::Stage, DiffRow::Equal(line))
            | (ApplyDirection::Revert, DiffRow::Equal(line)) => {
                let line = HunkLine::from_diff_line(line);
                expected.push(line);
                replacement.push(line);
            }
            (ApplyDirection::Stage, DiffRow::Removed(line))
            | (ApplyDirection::Revert, DiffRow::Added(line)) => {
                expected.push(HunkLine::from_diff_line(line));
            }
            (ApplyDirection::Stage, DiffRow::Added(line))
            | (ApplyDirection::Revert, DiffRow::Removed(line)) => {
                replacement.push(HunkLine::from_diff_line(line));
            }
            (ApplyDirection::Stage, DiffRow::Modified { old, new, .. }) => {
                expected.push(HunkLine::from_diff_line(old));
                replacement.push(HunkLine::from_diff_line(new));
            }
            (ApplyDirection::Revert, DiffRow::Modified { old, new, .. }) => {
                expected.push(HunkLine::from_diff_line(new));
                replacement.push(HunkLine::from_diff_line(old));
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
    Ok((start_line, expected, replacement))
}

/// Splits source lines into content and exact terminator spans without normalizing CRLF.
fn source_lines(text: &str) -> Vec<SourceLine<'_>> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (index, _) in text.match_indices('\n') {
        let end = index + 1;
        let raw = &text[start..end];
        let (content, ending) = split_terminator(raw);
        lines.push(SourceLine {
            start,
            content,
            ending,
        });
        start = end;
    }
    if start < text.len() {
        let raw = &text[start..];
        let (content, ending) = split_terminator(raw);
        lines.push(SourceLine {
            start,
            content,
            ending,
        });
    }
    lines
}

/// Separates LF and CRLF bytes from line content without changing either slice.
fn split_terminator(raw_line: &str) -> (&str, &str) {
    if let Some(content) = raw_line.strip_suffix("\r\n") {
        (content, "\r\n")
    } else if let Some(content) = raw_line.strip_suffix('\n') {
        (content, "\n")
    } else {
        (raw_line, "")
    }
}

/// Creates a structured conflict tied to the selected hunk.
fn conflict(id: HunkId) -> DiffError {
    DiffError::Conflict { hunk: id }
}
