// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-UI 64-bit text document kernel with piece storage and guarded paged reads.
//!
//! All document coordinates use [`ByteOffset`]. Large read-only source files use copied windows, and callers never borrow mapped memory.

mod selection;
mod summary;

pub mod buffer;
pub mod cursor;
pub mod editorconfig;
pub mod history;
pub mod save_reload;
pub mod search;
pub mod undo;

use core::fmt;

pub use buffer::index::{
    CoarseBlock, IndexProgress, IndexRequirement, ProgressiveSparseIndex, Resolution, SourceError,
};
pub use buffer::persistence::{
    CheckpointPhase, ContentDigest, DiscardIntent, FillRandom, ParseRecoveryIdError,
    RECOVERY_QUEUE_BUDGET_BYTES, RecoveryCandidate, RecoveryError, RecoveryId, RecoveryManifest,
    RecoveryPaths, RecoveryReport, RecoveryResult, RecoveryStatus, RecoveryStream, RecoveryWorker,
    RecoveryWorkerStatus, SAVE_RETRY_BACKOFF_MS, SaveCompletion, SaveFailureKind, SaveFaultPoint,
    SaveFaults, SaveHooks, SaveIntent, SaveOperationId, SaveSession, StreamLock, WAL_DEBOUNCE_MS,
    WalDebounceGate, WalGeneration, WalRecoverySummary, classify_save_io_error,
    discard_recovery_dir, inspect_recovery_dir, retry_transient_save,
};
pub use buffer::piece_table::PieceTreeSnapshot;
pub use buffer::{
    BINARY_PROBE_BYTES, BufferIoResult, DocumentMetadata, ExternalChange, HistoryStateId,
    LineEnding, MAX_BOUNDED_WINDOW_BYTES, ReadCancellation, ReadClass, SaveOutcome, SavePhase,
    SourceConsistencyPolicy, TextBuffer, TextEncoding, has_binary_nul_in_header,
    normalize_line_endings,
};
pub use editorconfig::{
    EditorConfigCharset, EditorConfigSettings, IndentStyle, apply_editorconfig_str,
    parse_editorconfig_for_path, resolve_editorconfig,
};
pub use history::{
    DEFAULT_MERGE_WINDOW, GroupedHistory, HistoryStep, HistoryTransaction, MAX_UNDO_BYTES,
};
pub use cursor::SelectionSet;
pub use save_reload::{
    BackupDirLock, DiskStamp, EncodingSpec, ExternalReloadKind, SaveJobResult, SaveReloadError,
    check_external_change, decode_bytes, detect_encoding, detect_line_ending, encode_text,
    save_atomic, stamp_file_bytes, stamp_file_streaming, stamp_reader_streaming,
};
pub use search::{CancelToken, SearchDirection, SearchMatch, SearchQuery};
pub use selection::CursorSelection;
pub use summary::PieceSummary;
pub use undo::{Edit, EditTransaction, UndoTree};

/// File byte threshold where storage switches automatically to paged reads (exactly `32 MiB`).
pub const MMAP_STRATEGY_THRESHOLD_BYTES: u64 = 32 * 1024 * 1024;

/// 64-bit document UTF-8 byte offset.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteOffset(pub u64);

impl ByteOffset {
    /// Zero byte offset at the start of a document.
    pub const ZERO: Self = Self(0);

    /// Shifts the byte offset forward with overflow checking.
    #[must_use]
    pub const fn checked_add(self, delta: u64) -> Option<Self> {
        match self.0.checked_add(delta) {
            Some(sum) => Some(Self(sum)),
            None => None,
        }
    }

    /// Shifts the byte offset backward with underflow checking.
    #[must_use]
    pub const fn checked_sub(self, delta: u64) -> Option<Self> {
        match self.0.checked_sub(delta) {
            Some(diff) => Some(Self(diff)),
            None => None,
        }
    }

    /// Computes the unsigned byte distance to another offset.
    #[must_use]
    pub const fn abs_diff(self, other: Self) -> u64 {
        self.0.abs_diff(other.0)
    }
}

impl fmt::Display for ByteOffset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Persistent identifier for an open document instance.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentId(u64);

impl DocumentId {
    /// Constructs a document ID (`0` is reserved as the undefined sentinel).
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }
    /// Returns the underlying document number.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
    /// Returns `true` when this ID is defined.
    #[must_use]
    pub const fn is_defined(self) -> bool {
        self.0 != 0
    }
}

/// Monotonically increasing source replacement generation.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceGeneration(u64);

impl SourceGeneration {
    /// Baseline generation for the initial source.
    pub const INITIAL: Self = Self(0);

    /// Constructs a source generation from a sequence number.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying generation number.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Produces the next generation without wrapping.
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }
}

/// Monotonically increasing sparse-index publication generation.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IndexEpoch(u64);

impl IndexEpoch {
    /// Constructs an index epoch from a sequence number.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying epoch number.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Monotonically increasing 64-bit document revision.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentRevision(u64);

impl DocumentRevision {
    /// Baseline revision when a document is first loaded.
    pub const INITIAL: Self = Self(0);
    /// Constructs a document revision from a sequence number.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }
    /// Returns the underlying revision number.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
    /// Produces the next revision, returning `None` rather than wrapping.
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }
}

/// Underlying document storage strategy.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BufferStrategy {
    /// Files under 32 MiB use immutable source bytes and an append-only piece table.
    InMemoryPieceTable,
    /// Files at or above 32 MiB use copied paged reads and a piece overlay.
    PagedReadOnlyMmap,
}

impl BufferStrategy {
    /// Selects storage at the exact 32 MiB boundary.
    #[must_use]
    pub const fn select_for_file_size(file_bytes: u64) -> Self {
        if file_bytes >= MMAP_STRATEGY_THRESHOLD_BYTES {
            Self::PagedReadOnlyMmap
        } else {
            Self::InMemoryPieceTable
        }
    }
}

/// Error enum for document bounds and invariant failures.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferError {
    /// Selection or edit offset exceeds the document length.
    SelectionOutOfBounds {
        /// Input offset.
        offset: ByteOffset,
        /// Maximum valid offset.
        doc_len: ByteOffset,
    },
    /// Byte offset is inside a multi-byte UTF-8 sequence.
    InvalidUtf8Boundary {
        /// Invalid offset.
        offset: ByteOffset,
    },
    /// Caller revision does not match the current buffer revision.
    StaleRevision {
        /// Revision expected by the caller.
        expected: DocumentRevision,
        /// Current revision.
        actual: DocumentRevision,
    },
    /// 64-bit byte offset arithmetic overflowed.
    OffsetOverflow,
    /// File or recovery storage operation failed.
    IoFailure,
    /// Target file is read-only or access was denied (escalate to Save As or elevation).
    PermissionDenied,
    /// Source bytes cannot be represented as valid UTF-8 text.
    InvalidText,
    /// The selected legacy encoding cannot represent one or more characters.
    UnmappableCharacter,
    /// Binary protection prevents a destructive text operation.
    ContentProtected,
    /// Document revision reached its maximum value.
    RevisionExhausted,
    /// The file changed externally while the buffer contains edits.
    ExternalConflict,
    /// Search pattern syntax is malformed.
    InvalidPattern,
    /// Search was cancelled.
    Cancelled,
    /// An exact coordinate or summary is waiting for progressive indexing.
    IndexPending,
    /// The current source is live and remains read-only until snapshotted.
    ReadOnlySource,
    /// The bounded recovery queue cannot admit another edit without data loss.
    QueueFull,
    /// A prior recovery checkpoint failed and requires explicit retry.
    CheckpointDegraded,
    /// Another live process owns the recovery stream lock.
    StreamLocked,
    /// A legacy recovery journal requires explicit user confirmation.
    RecoveryConfirmationRequired,
    /// Interior WAL corruption requires explicit manual recovery.
    ManualRecoveryRequired {
        /// Last fully committed prefix boundary.
        valid_prefix_end: u64,
        /// First corrupt byte offset.
        corrupt_offset: u64,
    },
    /// A history entry no longer belongs to the live document state.
    StaleHistory,
    /// Recovery candidates are ambiguous or require an explicit decision.
    RecoveryRequired,
    /// A save completion belongs to a different document or operation.
    CompletionIdentityMismatch,
    /// Publication may have reached storage and requires exact retry.
    DurabilityUncertain,
    /// A save session is already active for this document.
    SaveInProgress,
}

impl fmt::Display for BufferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::SelectionOutOfBounds { offset, doc_len } => {
                write!(f, "byte offset {offset} exceeds document length {doc_len}")
            }
            Self::InvalidUtf8Boundary { offset } => {
                write!(f, "byte offset {offset} is not a UTF-8 scalar boundary")
            }
            Self::StaleRevision { expected, actual } => write!(
                f,
                "stale revision {} (current revision is {})",
                expected.raw(),
                actual.raw()
            ),
            Self::OffsetOverflow => f.write_str("64-bit document byte offset arithmetic overflow"),
            Self::IoFailure => f.write_str("document storage operation failed"),
            Self::PermissionDenied => {
                f.write_str("permission denied or target file is read-only")
            }
            Self::InvalidText => f.write_str("document contains invalid UTF-8 text"),
            Self::UnmappableCharacter => f.write_str(
                "document contains characters that cannot be represented in its encoding",
            ),
            Self::ContentProtected => {
                f.write_str("binary or protected document cannot be saved as text")
            }
            Self::RevisionExhausted => f.write_str("document revision counter is exhausted"),
            Self::ExternalConflict => {
                f.write_str("document changed externally while local edits are pending")
            }
            Self::InvalidPattern => f.write_str("search pattern is malformed"),
            Self::Cancelled => f.write_str("operation was cancelled"),
            Self::IndexPending => f.write_str("exact result is pending sparse indexing"),
            Self::ReadOnlySource => f.write_str("live source must be snapshotted before editing"),
            Self::QueueFull => f.write_str("recovery queue is full; edit was not accepted"),
            Self::CheckpointDegraded => {
                f.write_str("recovery checkpoint is degraded; accepted edits were retained")
            }
            Self::StreamLocked => f.write_str("recovery stream is locked by another process"),
            Self::RecoveryConfirmationRequired => {
                f.write_str("legacy recovery journal requires explicit confirmation")
            }
            Self::ManualRecoveryRequired {
                valid_prefix_end,
                corrupt_offset,
            } => write!(
                f,
                "manual recovery is required at WAL offset {corrupt_offset} after {valid_prefix_end}"
            ),
            Self::StaleHistory => {
                f.write_str("history entry does not match the live document identity or state")
            }
            Self::RecoveryRequired => {
                f.write_str("explicit recovery is required before continuing")
            }
            Self::CompletionIdentityMismatch => {
                f.write_str("save completion does not belong to this document operation")
            }
            Self::DurabilityUncertain => {
                f.write_str("publication durability is uncertain; exact retry is required")
            }
            Self::SaveInProgress => f.write_str("a save session is already in progress"),
        }
    }
}

impl core::error::Error for BufferError {}

impl From<std::io::Error> for BufferError {
    fn from(_error: std::io::Error) -> Self {
        Self::IoFailure
    }
}

#[cfg(test)]
mod tests;
