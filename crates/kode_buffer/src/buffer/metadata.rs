// @author kongweiguang

//! Public document metadata and result types.

use std::path::{Path, PathBuf};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::{BufferStrategy, DocumentId, DocumentRevision, SourceConsistencyPolicy};

/// Text encoding preserved by a document save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    /// UTF-8 text.
    Utf8,
    /// Little-endian UTF-16 text.
    Utf16Le,
    /// Big-endian UTF-16 text.
    Utf16Be,
}

/// Dominant line ending recorded when a file is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    /// Line-feed terminator.
    Lf,
    /// Carriage-return followed by line-feed terminator.
    CrLf,
    /// Carriage-return terminator.
    Cr,
}

impl LineEnding {
    /// Returns the UTF-8 sequence inserted for a logical newline.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }
}

/// Stable document properties and its selected backing strategy.
#[derive(Clone, Debug)]
pub struct DocumentMetadata {
    pub(super) id: DocumentId,
    pub(super) path: Option<PathBuf>,
    pub(super) encoding: TextEncoding,
    pub(super) line_ending: LineEnding,
    pub(super) has_bom: bool,
    pub(super) binary_protected: bool,
    pub(super) strategy: BufferStrategy,
    pub(super) source_policy: SourceConsistencyPolicy,
    pub(super) original_len: u64,
}

impl DocumentMetadata {
    /// Returns the stable identifier for this open document.
    #[must_use]
    pub const fn id(&self) -> DocumentId {
        self.id
    }
    /// Returns the file path when the document is disk-backed.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
    /// Returns the detected text encoding.
    #[must_use]
    pub const fn encoding(&self) -> TextEncoding {
        self.encoding
    }
    /// Returns the dominant line ending.
    #[must_use]
    pub const fn line_ending(&self) -> LineEnding {
        self.line_ending
    }
    /// Returns whether the original file had a byte-order mark.
    #[must_use]
    pub const fn has_bom(&self) -> bool {
        self.has_bom
    }
    /// Returns whether destructive text saving is disabled.
    #[must_use]
    pub const fn is_binary_protected(&self) -> bool {
        self.binary_protected
    }
    /// Returns the strategy selected from the original file size.
    #[must_use]
    pub const fn strategy(&self) -> BufferStrategy {
        self.strategy
    }
    /// Returns the selected source-consistency policy.
    #[must_use]
    pub const fn source_policy(&self) -> SourceConsistencyPolicy {
        self.source_policy
    }

    /// Returns the original on-disk file size in bytes.
    #[must_use]
    pub const fn original_len(&self) -> u64 {
        self.original_len
    }
}

/// Outcome after a save reaches its durable replacement boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    /// The replacement and remap completed, and the recovery journal was cleared.
    Committed {
        /// New document revision.
        revision: DocumentRevision,
    },
    /// The replacement is durable, but remapping or recovery cleanup must be retried.
    CommittedRemapPending {
        /// New document revision.
        revision: DocumentRevision,
        /// Saved file path.
        path: PathBuf,
    },
}

/// Result of checking whether the file changed outside the current buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalChange {
    /// The disk fingerprint still matches the last observed version.
    Unchanged,
    /// A clean buffer was reloaded from the new disk version.
    Reloaded {
        /// New buffer revision.
        revision: DocumentRevision,
    },
    /// Local dirty edits were preserved and a conflict was detected.
    Conflict {
        /// Current disk fingerprint.
        disk: FileFingerprint,
    },
}
