// @author kongweiguang
#![deny(unsafe_code)]

//! Document construction, recovery, and editable snapshot lifecycle.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use super::{
    BufferIoResult, DocumentMetadata, LineEnding, NEXT_DOCUMENT_ID, SavePhase,
    SourceConsistencyPolicy, TextBuffer, mmap_paged, persistence,
};
use crate::buffer::piece_table::PieceTable;
use crate::{
    BufferError, BufferStrategy, DocumentId, DocumentRevision, HistoryStateId, SourceGeneration,
    TextEncoding,
};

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
        buffer.saved_state = None;
        buffer.saved_state_revision = buffer.saved_revision;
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
            current_state: HistoryStateId::INITIAL,
            saved_state: Some(HistoryStateId::INITIAL),
            saved_state_revision: DocumentRevision::INITIAL,
            next_state: HistoryStateId::INITIAL.next(),
            meta_dirty: false,
            meta_dirty_revision: DocumentRevision::INITIAL,
            orphaned_deleted: false,
            external_fingerprint: Some(detected.fingerprint),
            remap_pending: false,
            recovery_stream: None,
            recovery_worker: None,
            checkpoint_degraded: false,
            pending_completion: None,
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
        let path = path.as_ref().to_path_buf();
        let mut buffer = Self::open_with_id(&path, id)?;
        let stream = std::sync::Arc::new(
            persistence::RecoveryStream::open_existing(&path, id)
                .map_err(persistence::recovery_to_buffer)?,
        );
        let mut table = buffer.table.clone();
        let report = stream
            .recover_report(&mut table)
            .map_err(persistence::recovery_to_buffer)?;
        if matches!(
            report.status(),
            persistence::RecoveryStatus::LegacyV2ConfirmationRequired { .. }
        ) {
            return Err(BufferError::RecoveryConfirmationRequired);
        }
        buffer.table = table;
        buffer.revision = report.revision();
        buffer.saved_revision = report.saved_revision();
        buffer.queued_revision = report.revision();
        buffer.durable_revision = report.revision();
        buffer.current_state = report.saved_history_state();
        buffer.saved_state = Some(report.saved_history_state());
        buffer.saved_state_revision = buffer.saved_revision;
        buffer.next_state = buffer.current_state.next();
        if report.replayed() || report.revision() > report.saved_revision() {
            buffer.note_recovered_history();
        } else {
            buffer.refresh_dirty();
        }
        let worker = std::sync::Arc::new(persistence::RecoveryWorker::new());
        worker.seed_durable(report.revision());
        buffer.recovery_stream = Some(stream);
        buffer.recovery_worker = Some(worker);
        Ok(buffer)
    }

    /// Builds an owned in-memory document with its detected line-ending convention.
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
            current_state: HistoryStateId::INITIAL,
            saved_state: Some(HistoryStateId::INITIAL),
            saved_state_revision: DocumentRevision::INITIAL,
            next_state: HistoryStateId::INITIAL.next(),
            meta_dirty: false,
            meta_dirty_revision: DocumentRevision::INITIAL,
            orphaned_deleted: false,
            external_fingerprint: None,
            remap_pending: false,
            recovery_stream: None,
            recovery_worker: None,
            checkpoint_degraded: false,
            pending_completion: None,
        })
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
        let _ = mmap_paged::copy_editable_snapshot(&source_path, &snapshot_path)?;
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
        snapshot.current_state = self.current_state;
        snapshot.next_state = self.next_state;
        snapshot.saved_state = Some(self.current_state);
        snapshot.saved_state_revision = snapshot.saved_revision;
        snapshot.meta_dirty = false;
        snapshot.meta_dirty_revision = snapshot.saved_revision;
        snapshot.orphaned_deleted = false;
        snapshot.refresh_dirty();
        *self = snapshot;
        Ok(snapshot_path)
    }

    /// Pins `state` as the clean savepoint and clears metadata-only dirt.
    pub fn mark_saved(&mut self, state: HistoryStateId) {
        self.saved_state = Some(state);
        self.saved_state_revision = self.saved_revision;
        self.meta_dirty = false;
        self.meta_dirty_revision = self.saved_revision;
        self.orphaned_deleted = false;
        self.refresh_dirty();
    }

    /// Pins the current content state as the clean savepoint and returns its identity.
    #[must_use]
    pub fn mark_saved_current(&mut self) -> HistoryStateId {
        let state = self.current_state;
        self.mark_saved(state);
        state
    }

    /// Marks encoding, BOM, or line-ending metadata as changed since the savepoint.
    pub fn mark_metadata_dirty(&mut self) {
        self.meta_dirty = true;
        self.meta_dirty_revision = self.saved_revision;
        self.refresh_dirty();
    }

    /// Returns whether persistent metadata changed since the savepoint.
    #[must_use]
    pub fn is_metadata_dirty(&self) -> bool {
        self.effective_meta_dirty()
    }

    /// Changes the persistent encoding and marks metadata dirty when it differs.
    pub fn set_encoding(&mut self, encoding: TextEncoding) {
        if self.metadata.encoding != encoding {
            self.metadata.encoding = encoding;
            self.mark_metadata_dirty();
        }
    }

    /// Changes the dominant line ending and marks metadata dirty when it differs.
    pub fn set_line_ending(&mut self, line_ending: LineEnding) {
        if self.metadata.line_ending != line_ending {
            self.metadata.line_ending = line_ending;
            self.mark_metadata_dirty();
        }
    }

    /// Changes BOM emission and marks metadata dirty when it differs.
    pub fn set_has_bom(&mut self, has_bom: bool) {
        if self.metadata.has_bom != has_bom {
            self.metadata.has_bom = has_bom;
            self.mark_metadata_dirty();
        }
    }

    /// Returns the effective savepoint after observing any completed file save.
    pub(crate) fn effective_saved_state(&self) -> Option<HistoryStateId> {
        if self.saved_state.is_none() && !self.dirty && self.saved_revision == self.revision {
            // A newly created file can be saved before its first edit, leaving revision unchanged.
            return Some(self.current_state);
        }
        self.saved_state
    }

    /// Returns effective metadata dirt after observing any completed file save.
    pub(crate) fn effective_meta_dirty(&self) -> bool {
        if !self.meta_dirty || self.saved_revision != self.meta_dirty_revision {
            return false;
        }
        if !self.dirty && self.saved_revision == self.revision {
            return false;
        }
        true
    }

    /// Recomputes the legacy dirty flag from the materialized history savepoint fields.
    pub(crate) fn refresh_dirty(&mut self) {
        self.dirty = self.meta_dirty
            || self.orphaned_deleted
            || self.saved_state != Some(self.current_state);
    }

    /// Records recovered content as a fresh state distinct from the on-disk baseline.
    fn note_recovered_history(&mut self) {
        let Some(next) = self.next_state else {
            self.dirty = true;
            return;
        };
        self.current_state = next;
        self.next_state = next.next();
        self.meta_dirty = false;
        self.meta_dirty_revision = self.saved_revision;
        self.orphaned_deleted = false;
        self.refresh_dirty();
    }

    /// Returns the recovery journal path when this document is disk-backed.
    pub fn recovery_path(&self) -> BufferIoResult<Option<PathBuf>> {
        if let Some(stream) = self.recovery_stream.as_ref() {
            // Path inspection is an explicit barrier for tools that truncate or copy WAL files.
            self.flush_recovery()?;
            return Ok(Some(stream.journal_path()));
        }
        self.metadata
            .path
            .as_deref()
            .map(|path| {
                persistence::journal_path(path, self.id).map_err(|_| BufferError::IoFailure)
            })
            .transpose()
    }
}
