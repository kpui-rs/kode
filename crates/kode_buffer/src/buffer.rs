// @author kongweiguang

//! Document metadata, revision coordination, and edit entry points.

mod external;
pub mod index;
mod metadata;
pub mod mmap_paged;
mod ops;
pub use metadata::{
    DocumentMetadata, ExternalChange, LineEnding, SaveOutcome, SavePhase, TextEncoding,
};
pub use source::{ReadCancellation, ReadClass, SourceConsistencyPolicy};
#[cfg(not(windows))]
mod mmap_portable;
mod mmap_win32;
#[cfg(windows)]
mod mmap_win32_helpers;
pub mod persistence;
pub mod piece_table;
mod source;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::{LinePosition, PieceTable};
use crate::{
    BufferError, BufferStrategy, ByteOffset, CursorSelection, DocumentId, DocumentRevision, Edit,
    EditTransaction, IndexEpoch, IndexProgress, PieceSummary, Resolution, SourceGeneration,
};

static NEXT_DOCUMENT_ID: AtomicU64 = AtomicU64::new(1);

/// Result type used by document operations.
pub type BufferIoResult<T> = Result<T, BufferError>;

/// Revisioned text document with a piece overlay and persistence metadata.
#[derive(Debug)]
pub struct TextBuffer {
    pub(crate) id: DocumentId,
    pub(crate) revision: DocumentRevision,
    pub(crate) saved_revision: DocumentRevision,
    pub(crate) queued_revision: DocumentRevision,
    pub(crate) durable_revision: DocumentRevision,
    pub(crate) save_phase: SavePhase,
    pub(crate) source_generation: SourceGeneration,
    pub(crate) metadata: DocumentMetadata,
    pub(crate) table: PieceTable,
    pub(crate) dirty: bool,
    pub(crate) external_fingerprint: Option<FileFingerprint>,
    pub(crate) remap_pending: bool,
}

#[derive(Debug)]
struct ValidatedEdits {
    edits: Vec<Edit>,
    removed: Vec<String>,
    inserted: Vec<String>,
}

impl TextBuffer {
    /// Creates a new in-memory UTF-8 document.
    pub fn new(text: &str) -> BufferIoResult<Self> {
        Self::from_text_with_id(
            DocumentId::new(NEXT_DOCUMENT_ID.fetch_add(1, Ordering::Relaxed)),
            text,
        )
    }

    /// Creates a new disk-backed UTF-8 document that does not exist yet.
    pub fn create(path: impl AsRef<Path>, text: &str) -> BufferIoResult<Self> {
        let path = path.as_ref().to_path_buf();
        let mut buffer = Self::new(text)?;
        buffer.metadata.path = Some(path);
        buffer.dirty = true;
        Ok(buffer)
    }

    /// Opens a file and detects its storage strategy, encoding, BOM, and dominant line ending.
    pub fn open(path: impl AsRef<Path>) -> BufferIoResult<Self> {
        Self::open_with_id(
            path,
            DocumentId::new(NEXT_DOCUMENT_ID.fetch_add(1, Ordering::Relaxed)),
        )
    }

    /// Opens a file using a caller-supplied stable ID, useful for recovery after restart.
    pub fn open_with_id(path: impl AsRef<Path>, id: DocumentId) -> BufferIoResult<Self> {
        Self::open_with_consistency_policy(path, id, None)
    }

    /// Opens a file under an explicitly selected source-consistency policy.
    pub fn open_with_consistency_policy(
        path: impl AsRef<Path>,
        id: DocumentId,
        policy: Option<SourceConsistencyPolicy>,
    ) -> BufferIoResult<Self> {
        Self::open_internal(path.as_ref(), id, policy, None)
    }

    /// Opens a file using a caller-selected persistent encoding.
    pub fn open_with_encoding(
        path: impl AsRef<Path>,
        encoding: TextEncoding,
    ) -> BufferIoResult<Self> {
        Self::open_internal(
            path.as_ref(),
            DocumentId::new(NEXT_DOCUMENT_ID.fetch_add(1, Ordering::Relaxed)),
            None,
            Some(encoding),
        )
    }

    /// Opens a file and constructs its decoded text with the requested policy and encoding.
    fn open_internal(
        path: &Path,
        id: DocumentId,
        policy: Option<SourceConsistencyPolicy>,
        encoding: Option<TextEncoding>,
    ) -> BufferIoResult<Self> {
        let path = path.to_path_buf();
        let file_len = std::fs::metadata(&path)
            .map_err(|_| BufferError::IoFailure)?
            .len();
        let strategy = BufferStrategy::select_for_file_size(file_len);
        let detected = if let Some(encoding) = encoding {
            persistence::detect_document_with_encoding(&path, strategy, encoding)
        } else {
            persistence::detect_document_with_policy(&path, strategy, policy)
        }
        .map_err(|_| BufferError::IoFailure)?;
        let table = if let Some(source) = detected.source {
            PieceTable::from_source(source).map_err(|_| BufferError::IoFailure)?
        } else {
            PieceTable::from_text(detected.text.as_deref().unwrap_or_default())
                .map_err(|_| BufferError::IoFailure)?
        };
        Ok(Self {
            id,
            revision: DocumentRevision::INITIAL,
            saved_revision: DocumentRevision::INITIAL,
            queued_revision: DocumentRevision::INITIAL,
            durable_revision: DocumentRevision::INITIAL,
            save_phase: SavePhase::Idle,
            source_generation: SourceGeneration::INITIAL,
            metadata: DocumentMetadata {
                id,
                path: Some(path),
                encoding: detected.encoding,
                line_ending: detected.line_ending,
                has_bom: detected.has_bom,
                binary_protected: detected.binary_protected,
                strategy,
                source_policy: detected.source_policy,
                original_len: file_len,
            },
            table,
            dirty: false,
            external_fingerprint: Some(detected.fingerprint),
            remap_pending: false,
        })
    }

    /// Opens an externally changing file as a read-only live source.
    pub fn open_live_read_only(path: impl AsRef<Path>) -> BufferIoResult<Self> {
        Self::open_with_consistency_policy(
            path,
            DocumentId::new(NEXT_DOCUMENT_ID.fetch_add(1, Ordering::Relaxed)),
            Some(SourceConsistencyPolicy::LiveReadOnly),
        )
    }

    /// Opens a file and applies the newest complete journal snapshot when present.
    pub fn open_recovering(path: impl AsRef<Path>, id: DocumentId) -> BufferIoResult<Self> {
        let mut buffer = Self::open_with_id(path, id)?;
        let Some(path) = buffer.metadata.path.as_deref() else {
            return Ok(buffer);
        };
        if let Some(revision) =
            persistence::load_wal(path, id, buffer.external_fingerprint, &mut buffer.table)
                .map_err(|_| BufferError::IoFailure)?
        {
            buffer.revision = revision;
            buffer.queued_revision = revision;
            buffer.durable_revision = revision;
            buffer.dirty = true;
        }
        Ok(buffer)
    }

    fn from_text_with_id(id: DocumentId, text: &str) -> BufferIoResult<Self> {
        let line_ending = if text.contains("\r\n") {
            LineEnding::CrLf
        } else if text.contains('\r') {
            LineEnding::Cr
        } else {
            LineEnding::Lf
        };
        Ok(Self {
            id,
            revision: DocumentRevision::INITIAL,
            saved_revision: DocumentRevision::INITIAL,
            queued_revision: DocumentRevision::INITIAL,
            durable_revision: DocumentRevision::INITIAL,
            save_phase: SavePhase::Idle,
            source_generation: SourceGeneration::INITIAL,
            metadata: DocumentMetadata {
                id,
                path: None,
                encoding: TextEncoding::Utf8,
                line_ending,
                has_bom: false,
                binary_protected: false,
                strategy: BufferStrategy::InMemoryPieceTable,
                source_policy: SourceConsistencyPolicy::OwnedMemory,
                original_len: text.len() as u64,
            },
            table: PieceTable::from_text(text).map_err(|_| BufferError::IoFailure)?,
            dirty: false,
            external_fingerprint: None,
            remap_pending: false,
        })
    }

    /// Returns the stable document identifier.
    #[must_use]
    pub const fn id(&self) -> DocumentId {
        self.id
    }
    /// Returns the current document revision.
    #[must_use]
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }
    /// Returns the last revision confirmed as saved to the target file.
    #[must_use]
    pub const fn saved_revision(&self) -> DocumentRevision {
        self.saved_revision
    }
    /// Returns the newest edit revision accepted by the persistence queue.
    #[must_use]
    pub const fn queued_revision(&self) -> DocumentRevision {
        self.queued_revision
    }
    /// Returns the newest edit revision confirmed durable in recovery storage.
    #[must_use]
    pub const fn durable_revision(&self) -> DocumentRevision {
        self.durable_revision
    }
    /// Returns the phase of the most recent save operation.
    #[must_use]
    pub const fn save_phase(&self) -> SavePhase {
        self.save_phase
    }
    /// Returns the current source replacement generation.
    #[must_use]
    pub const fn source_generation(&self) -> SourceGeneration {
        self.source_generation
    }
    /// Returns the current sparse-index publication generation.
    #[must_use]
    pub fn index_epoch(&self) -> IndexEpoch {
        IndexEpoch::new(self.table.index_epoch())
    }
    /// Returns the indexed prefix and total source lengths.
    #[must_use]
    pub fn index_progress(&self) -> IndexProgress {
        self.table.index_progress()
    }
    /// Advances sparse indexing without changing the document revision.
    pub fn advance_index(&self, max_blocks: usize) -> BufferIoResult<IndexProgress> {
        self.table.advance_index(max_blocks)
    }
    /// Returns the exact document summary or the work required to produce it.
    pub fn resolve_summary(&self) -> Resolution<PieceSummary> {
        self.table.resolve_summary()
    }
    /// Returns the document metadata.
    #[must_use]
    pub const fn metadata(&self) -> &DocumentMetadata {
        &self.metadata
    }
    /// Returns the active storage strategy.
    #[must_use]
    pub const fn strategy(&self) -> BufferStrategy {
        self.metadata.strategy
    }
    /// Returns whether unsaved edits are present.
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }
    /// Returns whether a committed save is waiting for a remap or journal cleanup retry.
    #[must_use]
    pub const fn is_remap_pending(&self) -> bool {
        self.remap_pending
    }
    /// Returns the current UTF-8 byte length.
    #[must_use]
    pub fn len(&self) -> u64 {
        self.table.len()
    }
    /// Returns whether the current document is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }
    /// Returns the whole-document summary.
    #[must_use]
    pub fn summary(&self) -> PieceSummary {
        self.table.summary()
    }
    /// Returns the logical line count, including the final line after a trailing break.
    #[must_use]
    pub fn line_count(&self) -> u64 {
        self.table.summary().line_breaks().saturating_add(1)
    }
    /// Returns the entire document as UTF-8 text.
    pub fn read_text(&self) -> BufferIoResult<String> {
        self.table.read_text()
    }
    /// Copies the requested byte range into a caller-owned vector.
    pub fn read_range(&self, start: ByteOffset, end: ByteOffset) -> BufferIoResult<Vec<u8>> {
        self.table.read_range(start, end)
    }
    /// Returns whether an absolute byte offset is a valid UTF-8 scalar boundary.
    pub fn is_boundary(&self, offset: ByteOffset) -> BufferIoResult<bool> {
        self.table.is_boundary(offset)
    }

    /// Returns the line and byte/UTF-16 columns for a document offset.
    pub fn offset_to_line_col(&self, offset: ByteOffset) -> BufferIoResult<LinePosition> {
        self.table.offset_to_line_col(offset)
    }
    /// Returns the byte offset at the start of a logical line.
    pub fn line_to_offset(&self, line: u64) -> BufferIoResult<ByteOffset> {
        self.table.line_to_offset(line)
    }
    /// Converts a zero-based line and UTF-16 column to a byte offset.
    pub fn line_utf16_to_offset(&self, line: u64, column: u64) -> BufferIoResult<ByteOffset> {
        self.table.line_utf16_to_offset(line, column)
    }

    /// Applies one UTF-8 replacement edit as a single revision.
    pub fn apply_edit(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        replacement: &str,
    ) -> BufferIoResult<()> {
        let transaction = EditTransaction::single(self.revision, start, end, replacement);
        self.apply_transaction(&transaction).map(|_| ())
    }

    /// Applies all non-overlapping transaction edits from highest byte offset to lowest.
    pub fn apply_transaction(
        &mut self,
        transaction: &EditTransaction,
    ) -> BufferIoResult<Vec<Edit>> {
        if self.metadata.binary_protected {
            return Err(BufferError::ContentProtected);
        }
        if self.metadata.source_policy == SourceConsistencyPolicy::LiveReadOnly {
            return Err(BufferError::ReadOnlySource);
        }
        if self.remap_pending {
            return Err(BufferError::IoFailure);
        }
        if transaction.base_revision() != self.revision {
            return Err(BufferError::StaleRevision {
                expected: transaction.base_revision(),
                actual: self.revision,
            });
        }
        let next_revision = self.revision.next().ok_or(BufferError::RevisionExhausted)?;
        let validated = self.validate_edits(transaction.edits())?;
        let edits = &validated.edits;
        let mut inverse = Vec::with_capacity(edits.len());
        let mut displacement = 0_i128;
        for ((edit, deleted), replacement) in edits
            .iter()
            .zip(&validated.removed)
            .zip(&validated.inserted)
        {
            let result_start = (i128::from(edit.start().0) + displacement)
                .try_into()
                .map_err(|_| BufferError::OffsetOverflow)?;
            inverse.push(Edit::new(
                ByteOffset(result_start),
                ByteOffset(result_start + replacement.len() as u64),
                deleted.clone(),
            ));
            displacement +=
                i128::from(replacement.len() as u64) - i128::from(edit.end().0 - edit.start().0);
        }
        let mut candidate = self.table.clone();
        for ((edit, deleted), replacement) in edits
            .iter()
            .zip(&validated.removed)
            .zip(&validated.inserted)
            .rev()
        {
            let old = candidate.replace(edit.start(), edit.end(), replacement)?;
            if &old != deleted {
                return Err(BufferError::ExternalConflict);
            }
        }
        if let Some(path) = self.metadata.path.as_deref() {
            persistence::append_wal(
                path,
                self.id,
                self.external_fingerprint,
                next_revision,
                edits,
                &candidate,
            )
            .map_err(|_| BufferError::IoFailure)?;
        }
        self.table = candidate;
        self.revision = next_revision;
        self.queued_revision = next_revision;
        self.durable_revision = next_revision;
        self.dirty = true;
        Ok(inverse)
    }

    /// Builds a selection set validated against this document revision and UTF-8 boundaries.
    pub fn selection_set(
        &self,
        selections: Vec<CursorSelection>,
    ) -> BufferIoResult<crate::SelectionSet> {
        crate::SelectionSet::new(self.revision, selections, &self.table)
    }

    /// Returns a copy-on-write root handle for concurrent readers and downstream snapshots.
    #[must_use]
    pub fn piece_tree_snapshot(&self) -> crate::PieceTreeSnapshot {
        self.table.snapshot()
    }

    /// Creates a stable editable sibling snapshot of a live read-only source.
    pub fn create_editable_snapshot(&mut self) -> BufferIoResult<PathBuf> {
        if self.metadata.source_policy != SourceConsistencyPolicy::LiveReadOnly {
            return self.metadata.path.clone().ok_or(BufferError::IoFailure);
        }
        let source_path = self.metadata.path.clone().ok_or(BufferError::IoFailure)?;
        let next_generation = self
            .source_generation
            .next()
            .ok_or(BufferError::RevisionExhausted)?;
        let name = source_path
            .file_name()
            .ok_or(BufferError::IoFailure)?
            .to_string_lossy();
        let snapshot_path =
            source_path.with_file_name(format!(".{name}.kode-{}.base", self.id.raw()));
        let before = mmap_win32::fingerprint(&source_path).map_err(|_| BufferError::IoFailure)?;
        let copy_result = ops::copy_live_source(&source_path, &snapshot_path);
        if let Err(error) = copy_result {
            let _ = std::fs::remove_file(&snapshot_path);
            return Err(error);
        }
        let after = mmap_win32::fingerprint(&source_path).map_err(|_| BufferError::IoFailure)?;
        if before != after {
            let _ = std::fs::remove_file(&snapshot_path);
            return Err(BufferError::ExternalConflict);
        }
        let mut snapshot = Self::open_with_consistency_policy(
            &snapshot_path,
            self.id,
            Some(SourceConsistencyPolicy::StableHandle),
        )?;
        snapshot.revision = self.revision;
        snapshot.saved_revision = self.revision;
        snapshot.queued_revision = self.revision;
        snapshot.durable_revision = self.revision;
        snapshot.source_generation = next_generation;
        *self = snapshot;
        Ok(snapshot_path)
    }

    /// Returns the recovery journal path when this document is disk-backed.
    pub fn recovery_path(&self) -> BufferIoResult<Option<PathBuf>> {
        self.metadata
            .path
            .as_deref()
            .map(|path| {
                persistence::journal_path(path, self.id).map_err(|_| BufferError::IoFailure)
            })
            .transpose()
    }
}
