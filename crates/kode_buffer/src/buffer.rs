// @author kongweiguang
#![deny(unsafe_code)]

//! Document metadata, revision coordination, and edit entry points.

mod discard;
mod external;
pub mod file_ownership;
pub mod index;
mod lifecycle;
mod metadata;
pub mod mmap_paged;
pub(crate) mod ops;
pub(crate) use metadata::MetadataSnapshot;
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
mod window;

pub use self::window::{
    BINARY_PROBE_BYTES, MAX_BOUNDED_WINDOW_BYTES, has_binary_nul_in_header, normalize_line_endings,
};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::{LinePosition, PieceTable};
use crate::{
    BufferError, BufferStrategy, ByteOffset, CursorSelection, DocumentId, DocumentRevision, Edit,
    EditTransaction, IndexEpoch, IndexProgress, PieceSummary, Resolution, SourceGeneration,
};

static NEXT_DOCUMENT_ID: AtomicU64 = AtomicU64::new(1);

/// Shared savepoint pins used by sessions and history coalescing checks.
pub(crate) type InflightPins = Arc<Mutex<BTreeMap<HistoryStateId, usize>>>;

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
    pub(crate) history_epoch: SourceGeneration,
    pub(crate) metadata: DocumentMetadata,
    pub(crate) table: PieceTable,
    pub(crate) dirty: bool,
    pub(crate) current_state: HistoryStateId,
    pub(crate) saved_state: Option<HistoryStateId>,
    pub(crate) saved_state_revision: DocumentRevision,
    pub(crate) next_state: Option<HistoryStateId>,
    pub(crate) saved_metadata: MetadataSnapshot,
    pub(crate) saved_content_digest: Option<(u64, u64)>,
    pub(crate) content_matches_saved: bool,
    pub(crate) orphaned_deleted: bool,
    pub(crate) external_fingerprint: Option<FileFingerprint>,
    pub(crate) backing_path: Option<PathBuf>,
    pub(crate) backing_fingerprint: Option<FileFingerprint>,
    pub(crate) remap_pending: bool,
    pub(crate) recovery_stream: Option<Arc<persistence::RecoveryStream>>,
    pub(crate) recovery_worker: Option<Arc<persistence::RecoveryWorker>>,
    pub(crate) checkpoint_degraded: bool,
    pub(crate) pending_completion: Option<persistence::SaveCompletion>,
    pub(crate) save_operation: Option<persistence::SaveOperationId>,
    pub(crate) save_active: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) pending_streaming_retry: Option<persistence::WalTask>,
    pub(crate) inflight_pins: InflightPins,
    pub(crate) recovered_undo: Option<EditTransaction>,
    pub(crate) recovered_forward_edits: Vec<Edit>,
    pub(crate) recovered_undo_unavailable_reason: Option<&'static str>,
    pub(crate) recovered_undo_state: Option<HistoryStateId>,
}

#[derive(Debug)]
pub(crate) struct ValidatedEdits {
    pub(crate) edits: Vec<Edit>,
    pub(crate) removed: Vec<String>,
    pub(crate) inserted: Vec<String>,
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
            || self.pending_streaming_retry.is_some()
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
    /// Returns the private editable backing path without reopening it.
    #[must_use]
    pub fn backing_path(&self) -> Option<&Path> {
        self.backing_path.as_deref()
    }

    /// Rebinds only the logical save target after a rename, preserving content and history.
    /// The pinned source fingerprint still prevents a different file from being overwritten.
    pub fn rebind_logical_path(&mut self, new_path: impl AsRef<Path>) {
        self.metadata.path = Some(new_path.as_ref().to_path_buf());
    }

    /// Returns the identity captured from the private backing handle.
    #[must_use]
    pub const fn backing_fingerprint(&self) -> Option<FileFingerprint> {
        self.backing_fingerprint
    }

    /// Returns the current source replacement generation.
    #[must_use]
    pub const fn source_generation(&self) -> SourceGeneration {
        self.source_generation
    }

    /// Returns the reload epoch used to reject history from a different source.
    #[must_use]
    pub(crate) const fn history_epoch(&self) -> SourceGeneration {
        self.history_epoch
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
            || (!self.content_matches_saved
                && self.effective_saved_state() != Some(self.current_state))
    }
    /// Returns whether an active save session pins this exact history state.
    pub(crate) fn is_inflight_pinned(&self, state: HistoryStateId) -> bool {
        self.inflight_pins
            .lock()
            .map_or(true, |pins| pins.contains_key(&state))
    }

    /// Returns why recovered undo is unavailable, when applicable.
    #[must_use]
    pub const fn recovered_undo_unavailable_reason(&self) -> Option<&'static str> {
        self.recovered_undo_unavailable_reason
    }

    /// Returns original forward edits for `UndoTree` integration.
    pub(crate) fn recovered_forward_edits(&self) -> &[Edit] {
        &self.recovered_forward_edits
    }

    /// Returns normalized inverse edits for `UndoTree` integration.
    pub(crate) fn recovered_inverse_edits(&self) -> &[Edit] {
        self.recovered_undo
            .as_ref()
            .map_or(&[], |transaction| transaction.edits())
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
        let summary = match self.table.resolve_summary() {
            Resolution::Ready(summary) => summary,
            Resolution::Pending(_) | Resolution::Unavailable(_) => self.table.summary(),
        };
        summary.line_breaks().saturating_add(1)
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

    #[allow(
        clippy::too_many_lines,
        reason = "Validation, bounded admission, and candidate publication form one atomic edit."
    )]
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
        if self.checkpoint_degraded() {
            return Err(BufferError::CheckpointDegraded);
        }
        if transaction.base_revision() != self.revision {
            return Err(BufferError::StaleRevision {
                expected: transaction.base_revision(),
                actual: self.revision,
            });
        }
        persistence::validate_recovery_transaction(transaction.edits())
            .map_err(|_| BufferError::QueueFull)?;
        let next_revision = self.revision.next().ok_or(BufferError::RevisionExhausted)?;
        let next_state = match restore_state {
            Some(state) => state,
            None => self.next_state.ok_or(BufferError::RevisionExhausted)?,
        };
        let validated = self.validate_edits(transaction.edits())?;
        let inverse = ops::inverse_edits(&validated)?;
        let edits = &validated.edits;
        let required = if self.metadata.path.is_some() {
            persistence::recovery_transaction_bytes(edits).ok_or(BufferError::QueueFull)?
        } else {
            0
        };
        let streaming = required >= persistence::RECOVERY_QUEUE_BUDGET_BYTES;
        let recovery = if self.metadata.path.is_some() {
            let stream = self.ensure_recovery()?;
            let worker = self
                .recovery_worker
                .as_ref()
                .map(Arc::clone)
                .ok_or(BufferError::IoFailure)?;
            Some((stream, worker))
        } else {
            None
        };
        let _admission = match recovery.as_ref() {
            Some((stream, _)) => Some(
                stream
                    .admission()
                    .map_err(persistence::recovery_to_buffer)?,
            ),
            None => None,
        };
        let reservation = match recovery.as_ref() {
            Some((_, worker)) if !streaming => Some(
                worker
                    .reserve(required)
                    .map_err(|error| persistence::queue_to_buffer(&error))?,
            ),
            Some((_, worker)) => {
                worker
                    .flush()
                    .map_err(|error| persistence::queue_to_buffer(&error))?;
                None
            }
            None => None,
        };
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
        if let Some((stream, worker)) = recovery.as_ref() {
            if streaming {
                let task =
                    persistence::WalTask::new(Arc::clone(stream), next_revision, edits, &candidate);
                let needs_retry = match task.execute() {
                    Ok(()) => stream.checkpoint_degraded(),
                    Err(
                        persistence::RecoveryError::CheckpointDegraded(_)
                        | persistence::RecoveryError::DurabilityUncertain,
                    ) => true,
                    Err(error) => return Err(persistence::recovery_to_buffer(error)),
                };
                if needs_retry {
                    self.pending_streaming_retry = Some(task);
                    self.checkpoint_degraded = true;
                } else {
                    worker.seed_durable(next_revision);
                    self.durable_revision = next_revision;
                }
            } else {
                let task =
                    persistence::WalTask::new(Arc::clone(stream), next_revision, edits, &candidate);
                let reservation = reservation.ok_or(BufferError::IoFailure)?;
                if let Err(error) = worker.push_reserved(task, reservation) {
                    let mapped = persistence::queue_to_buffer(&error);
                    if mapped == BufferError::CheckpointDegraded {
                        self.checkpoint_degraded = true;
                    }
                    return Err(mapped);
                }
            }
        }
        self.table = candidate;
        self.revision = next_revision;
        self.queued_revision = next_revision;
        if self.metadata.path.is_none() {
            self.durable_revision = next_revision;
        }
        self.current_state = next_state;
        self.recovered_undo = None;
        self.recovered_forward_edits.clear();
        self.recovered_undo_state = None;
        self.recovered_undo_unavailable_reason = Some("recovered history invalidated");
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
