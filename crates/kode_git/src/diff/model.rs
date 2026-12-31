// @author kongweiguang

//! Immutable diff snapshots, aligned rows, and bounded summary states.

use super::algorithm::diff_ops;
use super::build::{build_aligned_rows, build_hunks};
use crate::{DiffError, DiffHunkHeader, HunkId, RepositoryRevision};
use kode_buffer::DocumentRevision;

/// Maximum source size admitted to detailed line comparison.
pub(super) const MAX_DIFF_TEXT_BYTES: usize = 16 * 1024 * 1024;
/// Maximum encoded byte length admitted for an individual logical line.
pub(super) const MAX_DIFF_LINE_BYTES: usize = 1024 * 1024;

/// Which side of a two-pane diff is absent at an alignment gap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffSide {
    /// The base or index pane.
    Left,
    /// The working-tree pane.
    Right,
}

/// A source line with its one-based logical line number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    line_number: u64,
    paired_line_number: Option<u64>,
    text: String,
    line_ending: String,
}

impl DiffLine {
    /// Creates a display line from one exact source line, retaining its original terminator for patching.
    pub(super) fn new(line_number: u64, raw_line: &str) -> Self {
        let (text, line_ending) = split_terminator(raw_line);
        Self {
            line_number,
            paired_line_number: None,
            text: text.to_owned(),
            line_ending: line_ending.to_owned(),
        }
    }

    /// Creates an equal display line preserving independent old-side and new-side line numbers.
    pub(super) fn with_paired_line(old_line: u64, new_line: u64, raw_line: &str) -> Self {
        let (text, line_ending) = split_terminator(raw_line);
        Self {
            line_number: old_line,
            paired_line_number: (new_line != old_line).then_some(new_line),
            text: text.to_owned(),
            line_ending: line_ending.to_owned(),
        }
    }

    /// Returns the one-based source line number (left-side line number for equal rows).
    #[must_use]
    pub const fn line_number(&self) -> u64 {
        self.line_number
    }

    /// Returns the right-side one-based line number for equal rows, falling back to `line_number`.
    #[must_use]
    pub const fn new_line_number(&self) -> u64 {
        match self.paired_line_number {
            Some(line) => line,
            None => self.line_number,
        }
    }

    /// Returns line text without its line terminator.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the exact line terminator retained from the source snapshot.
    pub(super) fn line_ending(&self) -> &str {
        &self.line_ending
    }
}

/// Splits LF and CRLF terminators without changing the source line bytes.
fn split_terminator(raw_line: &str) -> (&str, &str) {
    if let Some(content) = raw_line.strip_suffix("\r\n") {
        (content, "\r\n")
    } else if let Some(content) = raw_line.strip_suffix('\n') {
        (content, "\n")
    } else {
        (raw_line, "")
    }
}

/// Changed character slices in the old and new line, expressed as UTF-8 byte ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntralineChange {
    /// Changed slice in the removed or original line.
    pub old: std::ops::Range<usize>,
    /// Changed slice in the added or replacement line.
    pub new: std::ops::Range<usize>,
}

/// One aligned row in a virtualized diff hunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffRow {
    /// Identical line rendered in both panes.
    Equal(DiffLine),
    /// Line present only in the working-tree pane; the left pane renders a gap.
    Added(DiffLine),
    /// Line present only in the base or index pane; the right pane renders a gap.
    Removed(DiffLine),
    /// Paired replacement with character-level changed slices.
    Modified {
        /// Original-side line.
        old: DiffLine,
        /// Replacement-side line.
        new: DiffLine,
        /// Changed UTF-8 byte slices.
        changes: Vec<IntralineChange>,
    },
    /// Explicit blank alignment row reserved for folded or elided content.
    Gap,
}

/// A hunk header paired with its aligned display rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    pub(super) header: DiffHunkHeader,
    pub(super) rows: Vec<DiffRow>,
}

impl DiffHunk {
    /// Returns the revision-bound line range header.
    #[must_use]
    pub const fn header(&self) -> &DiffHunkHeader {
        &self.header
    }

    /// Returns aligned rows, including context and changed lines.
    #[must_use]
    pub fn rows(&self) -> &[DiffRow] {
        &self.rows
    }
}

/// Reason detailed line rows were replaced by a bounded summary card.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffSummaryReason {
    /// Either input contains a NUL byte and is treated as binary.
    BinaryContent,
    /// A logical line exceeds the bounded intraline comparison size.
    HugeSingleLine,
    /// The bounded Myers trace budget was exceeded.
    ComparisonBudgetExceeded,
    /// The total text exceeded the detailed comparison budget.
    TextBudgetExceeded,
}

/// Lightweight summary used instead of retaining dangerous or very large detail rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffSummary {
    /// Why detailed rows were omitted.
    pub reason: DiffSummaryReason,
    /// Base-side source byte count.
    pub old_bytes: usize,
    /// Working-side source byte count.
    pub new_bytes: usize,
}

/// Snapshot binding repository and document revisions to unique hunk identities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffSnapshot {
    repository_revision: RepositoryRevision,
    document_revision: DocumentRevision,
    hunks: Vec<DiffHunk>,
    aligned_rows: Vec<DiffRow>,
    summary: Option<DiffSummary>,
}

impl DiffSnapshot {
    /// Computes a pure-Rust line diff or returns a safe summary when detailed work is over budget.
    pub fn compute(
        old_text: &str,
        new_text: &str,
        repository_revision: RepositoryRevision,
        document_revision: DocumentRevision,
    ) -> Result<Self, DiffError> {
        let summary_reason = classify_input(old_text, new_text);
        if let Some(reason) = summary_reason {
            return Ok(Self::from_summary(
                repository_revision,
                document_revision,
                reason,
                old_text.len(),
                new_text.len(),
            ));
        }
        let old_lines = split_raw_lines(old_text);
        let new_lines = split_raw_lines(new_text);
        let Some(ops) = diff_ops(&old_lines, &new_lines) else {
            return Ok(Self::from_summary(
                repository_revision,
                document_revision,
                DiffSummaryReason::ComparisonBudgetExceeded,
                old_text.len(),
                new_text.len(),
            ));
        };
        let hunks = build_hunks(&ops, &old_lines, &new_lines);
        let aligned_rows = build_aligned_rows(&ops, &old_lines, &new_lines);
        Ok(Self {
            repository_revision,
            document_revision,
            hunks,
            aligned_rows,
            summary: None,
        })
    }

    /// Creates a revision-bound empty snapshot for a file with no text changes.
    #[must_use]
    pub const fn empty(
        repository_revision: RepositoryRevision,
        document_revision: DocumentRevision,
    ) -> Self {
        Self {
            repository_revision,
            document_revision,
            hunks: Vec::new(),
            aligned_rows: Vec::new(),
            summary: None,
        }
    }

    /// Returns the repository revision captured by this snapshot.
    #[must_use]
    pub const fn repository_revision(&self) -> RepositoryRevision {
        self.repository_revision
    }

    /// Returns the document revision captured by this snapshot.
    #[must_use]
    pub const fn document_revision(&self) -> DocumentRevision {
        self.document_revision
    }

    /// Returns snapshot-unique hunk records.
    #[must_use]
    pub fn hunks(&self) -> &[DiffHunk] {
        &self.hunks
    }

    /// Returns all aligned rows used by the full side-by-side virtual stream.
    #[must_use]
    pub fn aligned_rows(&self) -> &[DiffRow] {
        &self.aligned_rows
    }

    /// Returns the summary card when detailed comparison was refused by a safety budget.
    #[must_use]
    pub const fn summary(&self) -> Option<DiffSummary> {
        self.summary
    }

    /// Finds one hunk by its stable snapshot-scoped identifier.
    #[must_use]
    pub fn hunk(&self, id: HunkId) -> Option<&DiffHunk> {
        self.hunks.iter().find(|hunk| hunk.header.id() == id)
    }

    /// Creates a revision-bound summary-only snapshot without allocating or reading payload bytes.
    #[must_use]
    pub const fn summary_only(
        repository_revision: RepositoryRevision,
        document_revision: DocumentRevision,
        reason: DiffSummaryReason,
        old_bytes: usize,
        new_bytes: usize,
    ) -> Self {
        Self::from_summary(repository_revision, document_revision, reason, old_bytes, new_bytes)
    }

    const fn from_summary(
        repository_revision: RepositoryRevision,
        document_revision: DocumentRevision,
        reason: DiffSummaryReason,
        old_bytes: usize,
        new_bytes: usize,
    ) -> Self {
        Self {
            repository_revision,
            document_revision,
            hunks: Vec::new(),
            aligned_rows: Vec::new(),
            summary: Some(DiffSummary {
                reason,
                old_bytes,
                new_bytes,
            }),
        }
    }
}

/// Performs cheap binary and size checks before allocating line tables.
fn classify_input(old_text: &str, new_text: &str) -> Option<DiffSummaryReason> {
    if old_text.as_bytes().contains(&0) || new_text.as_bytes().contains(&0) {
        return Some(DiffSummaryReason::BinaryContent);
    }
    if old_text
        .len()
        .checked_add(new_text.len())
        .is_none_or(|bytes| bytes > MAX_DIFF_TEXT_BYTES)
    {
        return Some(DiffSummaryReason::TextBudgetExceeded);
    }
    let line_count = raw_line_count(old_text).checked_add(raw_line_count(new_text));
    if line_count.is_none_or(|count| count > super::algorithm::MAX_DIFF_OPERATIONS) {
        return Some(DiffSummaryReason::ComparisonBudgetExceeded);
    }
    if contains_oversized_line(old_text) || contains_oversized_line(new_text) {
        return Some(DiffSummaryReason::HugeSingleLine);
    }
    None
}

/// Checks the per-line byte budget without allocating a source line table.
fn contains_oversized_line(text: &str) -> bool {
    text.split_inclusive('\n')
        .any(|line| line.len() > MAX_DIFF_LINE_BYTES)
}

/// Splits UTF-8 text into byte-exact lines, including each LF or CRLF terminator.
fn split_raw_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (index, _) in text.match_indices('\n') {
        let end = index + 1;
        lines.push(&text[start..end]);
        start = end;
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// Counts logical lines without allocating the line table used by detailed comparison.
fn raw_line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.bytes().filter(|byte| *byte == b'\n').count() + usize::from(!text.ends_with('\n'))
    }
}
