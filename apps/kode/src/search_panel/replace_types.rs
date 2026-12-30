// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "B/E global replace types paired with search_panel/replace.rs."
)]

//! Strongly typed snapshots, host callbacks, skip reasons, and honest reports for global replace.

use std::path::{Path, PathBuf};

use kode_core::search::DiskFingerprint;

/// One exact UTF-8 byte range inside a target file verified before applying a replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReplaceMatchSpan {
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
    pub(crate) expected_text: String,
}

/// Snapshot fingerprint captured for one file at search or preview time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReplaceSnapshot {
    pub(crate) workspace_gen: u64,
    pub(crate) canonical_path: PathBuf,
    pub(crate) relative_path: String,
    pub(crate) disk_fingerprint: Option<DiskFingerprint>,
    pub(crate) content_hash: u64,
    pub(crate) open_dirty: bool,
    pub(crate) document_revision: Option<u64>,
    pub(crate) matches: Vec<ReplaceMatchSpan>,
}

/// Live state of an open editor document queried during snapshot capture and execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OpenBufferState {
    pub(crate) dirty: bool,
    pub(crate) revision: u64,
    pub(crate) content_hash: u64,
}

/// Outcome returned when applying replacements through an open dirty buffer's `UndoTree`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DirtyApplyError {
    /// The buffer revision, dirty flag, or expected text changed since preview.
    Stale(ReplaceSkipReason),
    /// The transaction failed inside the editor buffer or undo stack.
    Failed(String),
}

/// Typed reason a file was skipped without modifying bytes on disk or in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReplaceSkipReason {
    WorkspaceChanged,
    PathOutsideWorkspace,
    MissingFile,
    StaleContent,
    StaleFileIdentity,
    StaleRevision,
    InvalidUtf8,
    BinaryFile,
    DirtyBufferUnavailable,
    NoMatchingSpans,
}

impl ReplaceSkipReason {
    /// Returns a concise English diagnostic label for logs and issue records.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::WorkspaceChanged => "workspace generation changed",
            Self::PathOutsideWorkspace => "path resolves outside active workspace",
            Self::MissingFile => "target file does not exist",
            Self::StaleContent => "file content changed since preview",
            Self::StaleFileIdentity => "physical file identity changed since preview",
            Self::StaleRevision => "open document state or revision changed since preview",
            Self::InvalidUtf8 => "file is not valid UTF-8",
            Self::BinaryFile => "file appears to be binary",
            Self::DirtyBufferUnavailable => "dirty open buffer unavailable for undo-safe edit",
            Self::NoMatchingSpans => "no valid non-overlapping spans remain",
        }
    }
}

/// Honest per-file skip or failure record returned inside [`GlobalReplaceReport`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReplaceFileIssue {
    pub(crate) relative_path: String,
    pub(crate) reason: Option<ReplaceSkipReason>,
    pub(crate) message: String,
}

impl ReplaceFileIssue {
    /// Builds a typed skipped-file issue record.
    pub(crate) fn skipped(
        relative_path: impl Into<String>,
        reason: ReplaceSkipReason,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            relative_path: relative_path.into(),
            reason: Some(reason),
            message: detail.into(),
        }
    }

    /// Builds a failed-file issue record.
    pub(crate) fn failed(relative_path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            relative_path: relative_path.into(),
            reason: None,
            message: message.into(),
        }
    }
}

/// Aggregate result returned after one guarded global replace pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GlobalReplaceReport {
    pub(crate) replaced_files: usize,
    pub(crate) replaced_matches: usize,
    pub(crate) reload_required_paths: Vec<String>,
    pub(crate) skipped: Vec<ReplaceFileIssue>,
    pub(crate) failed: Vec<ReplaceFileIssue>,
}

impl GlobalReplaceReport {
    /// Returns `true` when no file was skipped or failed.
    #[must_use]
    pub(crate) fn is_clean_success(&self) -> bool {
        self.skipped.is_empty() && self.failed.is_empty()
    }

    /// Returns `true` when at least one file was skipped or failed.
    #[must_use]
    pub(crate) fn has_issues(&self) -> bool {
        !self.is_clean_success()
    }

    /// Formats a concise localized summary banner for the search panel UI.
    #[must_use]
    pub(crate) fn summary_label(&self) -> String {
        use kode_core::i18n::{ArgValue, t_args};
        if self.has_issues() {
            t_args(
                "search-summary-issues",
                &[
                    ("files", ArgValue::Int(self.replaced_files as i64)),
                    ("hits", ArgValue::Int(self.replaced_matches as i64)),
                    ("skipped", ArgValue::Int(self.skipped.len() as i64)),
                    ("failed", ArgValue::Int(self.failed.len() as i64)),
                ],
            )
        } else {
            t_args(
                "search-summary-clean",
                &[
                    ("files", ArgValue::Int(self.replaced_files as i64)),
                    ("hits", ArgValue::Int(self.replaced_matches as i64)),
                ],
            )
        }
    }
}

/// Host callbacks decoupling the replace engine from concrete workbench controller state.
pub(crate) trait GlobalReplaceHost {
    /// Returns the canonical root path of the currently active workspace.
    fn workspace_root(&self) -> &Path;

    /// Returns the active workspace generation counter.
    fn workspace_gen(&self) -> u64;

    /// Returns live state if `canonical_path` is currently open in an editor tab.
    fn open_buffer_state(&self, canonical_path: &Path) -> Option<OpenBufferState>;

    /// Applies replacements to an open dirty buffer via one `EditTransaction` / `UndoTree` step.
    fn apply_dirty_buffer(
        &mut self,
        canonical_path: &Path,
        expected_revision: u64,
        edits: &[ReplaceMatchSpan],
        replacement: &str,
    ) -> Result<usize, DirtyApplyError>;

    /// Applies template-expanded replacements to an open dirty buffer as one undo step.
    fn apply_dirty_buffer_with_template(
        &mut self,
        canonical_path: &Path,
        expected_revision: u64,
        edits: &[ReplaceMatchSpan],
        template: &crate::search_panel::replace_regex::ReplacementTemplate,
    ) -> Result<usize, DirtyApplyError> {
        self.apply_dirty_buffer(canonical_path, expected_revision, edits, &template.replacement)
    }

    /// Marks an open clean buffer as needing reload after its backing file was atomically replaced.
    fn mark_clean_buffer_for_reload(&mut self, _canonical_path: &Path) {}
}
