// @author kongweiguang

//! Authoritative B05 workspace replace-all planning, types, and guarded execution.

mod executor;

pub use executor::{RegistryReplaceGuard, ReplaceAllExecutor, ReplaceOwnerGuard};

use std::ops::Range;
use std::path::{Path, PathBuf};

use kode_buffer::buffer::mmap_paged::FileFingerprint;
use kode_buffer::{LineEnding, TextEncoding};

use crate::services::document::ResourceId;
use crate::services::identity::DocumentId;

/// Identifies whether a replace target is an open editor buffer or a closed disk file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    /// The authoritative owner is an open document in the registry.
    OpenDocument,
    /// The authoritative owner is the on-disk file.
    ClosedFile,
}

/// Encoding and line-ending metadata captured during replace planning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncodingMeta {
    /// Detected text encoding.
    pub encoding: TextEncoding,
    /// Whether the source had a byte-order mark.
    pub has_bom: bool,
    /// Dominant line ending.
    pub line_ending: LineEnding,
}

/// Physical file identity captured during replace planning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskFingerprint {
    /// Volume serial number on Windows, or device ID on Unix.
    pub volume_serial: u64,
    /// Stable file index on Windows, or inode number on Unix.
    pub file_index: u64,
    /// Captured file byte size.
    pub file_size: u64,
    /// Content-strengthened mutation stamp mixing the modified timestamp with an FNV-1a digest.
    pub last_write_time: u64,
}

impl DiskFingerprint {
    /// Captures physical identity, modified time, size, and content digest through one source handle.
    ///
    /// Reusing the buffer's verified source capture keeps planning and execution fingerprints
    /// comparable even when a replacement has the same byte length and timestamp.
    pub fn capture(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let (_, fingerprint) = kode_buffer::buffer::mmap_paged::open_source(path.as_ref())?;
        Ok(Self::from(fingerprint))
    }
}

impl From<FileFingerprint> for DiskFingerprint {
    /// Converts the shared buffer fingerprint without discarding any identity or digest bits.
    fn from(fingerprint: FileFingerprint) -> Self {
        Self {
            volume_serial: fingerprint.volume_serial,
            file_index: fingerprint.file_index,
            file_size: fingerprint.file_size,
            last_write_time: fingerprint.last_write_time,
        }
    }
}

/// One planned replacement bound to the authoritative owner state at preview time.
#[derive(Clone, Debug)]
pub struct ReplacePlanItem {
    /// Workspace generation when the plan was captured.
    pub workspace_generation: u64,
    /// Stable registered resource identity.
    pub resource_id: ResourceId,
    /// Whether the owner was an open document or closed file at plan time.
    pub source_kind: SourceKind,
    /// Open document identity, when the source was open.
    pub document_id: Option<DocumentId>,
    /// Document revision at plan time, when open.
    pub document_revision: Option<u64>,
    /// Source generation at plan time, when open.
    pub source_generation: Option<u64>,
    /// Disk fingerprint at plan time, when closed.
    pub disk_fingerprint: Option<DiskFingerprint>,
    /// Encoding metadata for faithful re-encoding.
    pub encoding_meta: EncodingMeta,
    /// Canonical UTF-8 byte range within the logical document.
    pub utf8_range: Range<u64>,
    /// Expected UTF-8 text at the range, verified before replacement.
    pub expected_text: String,
    /// Replacement UTF-8 text.
    pub replacement_text: String,
    /// Native path for closed-file targets.
    pub path: PathBuf,
    /// Workspace-relative display path.
    pub relative_path: String,
}

/// Reason a planned replacement item was invalidated before execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StaleReason {
    /// The document transitioned from closed to open and dirty.
    ClosedToOpenDirty,
    /// The document transitioned from dirty to closed and discarded.
    DirtyToClosedDiscarded,
    /// The document revision changed since planning.
    RevisionMismatch,
    /// The disk fingerprint changed since planning.
    FingerprintMismatch,
    /// The expected text no longer matches at the planned range.
    ExpectedTextMismatch,
    /// The workspace generation advanced since planning.
    WorkspaceGenerationMismatch,
    /// The resource owner could not be re-resolved.
    OwnerUnresolved,
}

impl std::fmt::Display for StaleReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ClosedToOpenDirty => f.write_str("closed file opened with dirty edits"),
            Self::DirtyToClosedDiscarded => f.write_str("dirty document closed and discarded"),
            Self::RevisionMismatch => f.write_str("document revision changed since planning"),
            Self::FingerprintMismatch => f.write_str("disk fingerprint changed since planning"),
            Self::ExpectedTextMismatch => {
                f.write_str("expected text no longer matches at planned range")
            }
            Self::WorkspaceGenerationMismatch => {
                f.write_str("workspace generation advanced since planning")
            }
            Self::OwnerUnresolved => f.write_str("authoritative owner could not be re-resolved"),
        }
    }
}

/// Per-item outcome from replace-all execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplaceItemOutcome {
    /// The replacement was applied successfully.
    Replaced,
    /// The item was invalidated and must be re-previewed.
    Stale {
        /// Typed reason the item became stale.
        reason: StaleReason,
    },
    /// The item was intentionally skipped.
    Skipped {
        /// Human-readable skip reason.
        reason: String,
    },
    /// The replacement failed with an error.
    Failed {
        /// Human-readable error message.
        error: String,
    },
    /// Some replacements in a multi-match document succeeded before a failure.
    Partial {
        /// Number of replacements applied before the failure.
        applied: usize,
        /// Human-readable error message.
        error: String,
    },
}

/// Aggregate report from one replace-all execution.
#[derive(Clone, Debug, Default)]
pub struct ReplaceAllReport {
    /// Per-resource outcomes in plan order.
    pub outcomes: Vec<(ResourceId, ReplaceItemOutcome)>,
}

impl ReplaceAllReport {
    /// Returns the number of successfully replaced items.
    #[must_use]
    pub fn replaced_count(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|(_, outcome)| matches!(outcome, ReplaceItemOutcome::Replaced))
            .count()
    }

    /// Returns the number of stale items requiring re-preview.
    #[must_use]
    pub fn stale_count(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|(_, outcome)| matches!(outcome, ReplaceItemOutcome::Stale { .. }))
            .count()
    }

    /// Returns the number of failed items.
    #[must_use]
    pub fn failed_count(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|(_, outcome)| {
                matches!(
                    outcome,
                    ReplaceItemOutcome::Failed { .. } | ReplaceItemOutcome::Partial { .. }
                )
            })
            .count()
    }
}
