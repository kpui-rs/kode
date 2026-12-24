// @author kongweiguang
#![deny(unsafe_code)]

//! Document metadata, revision coordination, and edit entry points.

mod external;
pub mod index;
mod lifecycle;
mod metadata;
pub mod mmap_paged;
mod ops;
pub use metadata::{
    DocumentMetadata, ExternalChange, HistoryStateId, LineEnding, SaveOutcome, SavePhase,
    TextEncoding,
};
pub use source::{ReadCancellation, ReadClass, SourceConsistencyPolicy};
#[cfg(not(windows))]
mod mmap_portable;
mod mmap_win32;
#[cfg(windows)]
mod mmap_win32_helpers;
#[cfg(windows)]
mod mmap_win32_safe;
pub mod persistence;
pub mod piece_table;
mod source;

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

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
    pub(crate) current_state: HistoryStateId,
    pub(crate) saved_state: Option<HistoryStateId>,
    pub(crate) saved_state_revision: DocumentRevision,
    pub(crate) next_state: Option<HistoryStateId>,
    pub(crate) meta_dirty: bool,
    pub(crate) meta_dirty_revision: DocumentRevision,
    pub(crate) orphaned_deleted: bool,
    pub(crate) external_fingerprint: Option<FileFingerprint>,
    pub(crate) remap_pending: bool,
    pub(crate) recovery_stream: Option<Arc<persistence::RecoveryStream>>,
    pub(crate) recovery_worker: Option<Arc<persistence::RecoveryWorker>>,
    pub(crate) checkpoint_degraded: bool,
    pub(crate) pending_completion: Option<persistence::SaveCompletion>,
}

#[derive(Debug)]
struct ValidatedEdits {
    edits: Vec<Edit>,
    removed: Vec<String>,
    inserted: Vec<String>,
}

impl TextBuffer {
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
    /// Returns the newest edit revision accepted into the live document.
    #[must_use]
    pub const fn accepted_revision(&self) -> DocumentRevision {
        self.revision
    }
    /// Returns the newest edit revision accepted by the persistence queue.
    #[must_use]
    pub const fn queued_revision(&self) -> DocumentRevision {
        self.queued_revision
    }
    /// Returns the newest edit revision confirmed durable in recovery storage.
    #[must_use]
    pub fn durable_revision(&self) -> DocumentRevision {
        self.recovery_worker
            .as_ref()
            .map_or(self.durable_revision, |worker| {
                let durable = worker.durable_revision();
                if durable.raw() > self.durable_revision.raw() {
                    durable
                } else {
                    self.durable_revision
                }
            })
    }
    /// Returns whether a recovery checkpoint needs explicit retry.
    #[must_use]
    pub fn checkpoint_degraded(&self) -> bool {
        self.checkpoint_degraded
            || self
                .recovery_worker
                .as_ref()
                .is_some_and(|worker| worker.checkpoint_degraded())
            || self
                .recovery_stream
                .as_ref()
                .is_some_and(|stream| stream.checkpoint_degraded())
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
    /// Returns whether content or metadata differs from the pinned savepoint.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.effective_meta_dirty()
            || self.orphaned_deleted
            || self.effective_saved_state() != Some(self.current_state)
    }
    /// Returns the monotonic identity of the current content state.
    #[must_use]
    pub const fn history_state_id(&self) -> HistoryStateId {
        self.current_state
    }
    /// Returns the pinned savepoint identity after observing any completed file save.
    #[must_use]
    pub fn saved_history_state_id(&self) -> Option<HistoryStateId> {
        self.effective_saved_state()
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
        self.apply_transaction_inner(transaction, None)
    }

    /// Applies a history transaction and restores its recorded state only after success.
    pub(crate) fn apply_history_transaction(
        &mut self,
        transaction: &EditTransaction,
        state: HistoryStateId,
    ) -> BufferIoResult<Vec<Edit>> {
        self.apply_transaction_inner(transaction, Some(state))
    }

    fn apply_transaction_inner(
        &mut self,
        transaction: &EditTransaction,
        restore_state: Option<HistoryStateId>,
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
        let next_state = match restore_state {
            Some(state) => state,
            None => self.next_state.ok_or(BufferError::RevisionExhausted)?,
        };
        let validated = self.validate_edits(transaction.edits())?;
        let inverse = ops::inverse_edits(&validated)?;
        let edits = &validated.edits;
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
        if self.metadata.path.is_some() {
            let stream = self.ensure_recovery()?;
            let worker = self
                .recovery_worker
                .as_ref()
                .ok_or(BufferError::IoFailure)?;
            let task =
                persistence::WalTask::new(Arc::clone(&stream), next_revision, edits, &candidate);
            let _admission = stream
                .admission()
                .map_err(persistence::recovery_to_buffer)?;
            if let Err(error) = worker.push(task) {
                let mapped = persistence::queue_to_buffer(&error);
                if mapped == BufferError::CheckpointDegraded {
                    self.checkpoint_degraded = true;
                }
                return Err(mapped);
            }
        }
        let meta_dirty = self.effective_meta_dirty();
        self.table = candidate;
        self.revision = next_revision;
        self.queued_revision = next_revision;
        if self.metadata.path.is_none() {
            self.durable_revision = next_revision;
        }
        self.meta_dirty = meta_dirty;
        if !meta_dirty {
            self.meta_dirty_revision = self.saved_revision;
        }
        self.current_state = next_state;
        if restore_state.is_none() {
            self.next_state = next_state.next();
        }
        self.refresh_dirty();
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
}
