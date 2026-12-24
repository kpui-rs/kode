// @author kongweiguang
#![deny(unsafe_code)]

//! Document construction, recovery, and editable snapshot lifecycle.

mod dirty;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use super::{
    BufferIoResult, DocumentMetadata, LineEnding, MetadataSnapshot, NEXT_DOCUMENT_ID, SavePhase,
    SourceConsistencyPolicy, TextBuffer, mmap_paged, persistence,
};
use crate::buffer::piece_table::PieceTable;
use crate::buffer::source::{BackingSource, SliceSource};
use crate::{
    BufferError, BufferStrategy, DocumentId, DocumentRevision, EditTransaction, HistoryStateId,
    SourceGeneration, TextEncoding,
};

impl TextBuffer {
    /// Creates a new in-memory UTF-8 document.
    pub fn new(text: &str) -> BufferIoResult<Self> {
        Self::from_text_with_id(
            DocumentId::new(NEXT_DOCUMENT_ID.fetch_add(1, Ordering::Relaxed)),
            text,
        )
    }

    /// Creates an in-memory document with an identity allocated by the owning registry.
    pub fn new_with_id(text: &str, id: DocumentId) -> BufferIoResult<Self> {
        Self::from_text_with_id(id, text)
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
            history_epoch: SourceGeneration::INITIAL,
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
            saved_metadata: MetadataSnapshot::new(
                detected.encoding,
                detected.has_bom,
                detected.line_ending,
            ),
            save_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            orphaned_deleted: false,
            external_fingerprint: Some(detected.fingerprint),
            backing_path: None,
            backing_fingerprint: None,
            remap_pending: false,
            recovery_stream: None,
            recovery_worker: None,
            checkpoint_degraded: false,
            pending_completion: None,
            save_operation: None,
            pending_streaming_retry: None,
            inflight_pins: std::sync::Arc::new(std::sync::Mutex::new(
                std::collections::BTreeMap::new(),
            )),
            recovered_undo: None,
            recovered_forward_edits: Vec::new(),
            recovered_undo_unavailable_reason: Some("no recovery performed"),
            recovered_undo_state: None,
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
    /// Every recovery outcome refreshes cached dirtiness before external-change decisions.
    #[allow(
        clippy::too_many_lines,
        reason = "Baseline adoption and recovered-history installation share one lifecycle transaction."
    )]
    pub fn open_recovering(path: impl AsRef<Path>, id: DocumentId) -> BufferIoResult<Self> {
        let path = path.as_ref().to_path_buf();
        let mut buffer = Self::open_with_id(&path, id)?;
        let mut stream = std::sync::Arc::new(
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
        if matches!(
            report.status(),
            persistence::RecoveryStatus::Discarded { .. }
        ) {
            stream = std::sync::Arc::new(
                persistence::RecoveryStream::open_fresh_with_savepoint(
                    &path,
                    id,
                    report.saved_revision(),
                    report.saved_history_state(),
                    buffer.external_fingerprint,
                )
                .map_err(persistence::recovery_to_buffer)?,
            );
        }
        buffer.table = table;
        buffer.revision = report.revision();
        buffer.saved_revision = report.saved_revision();
        buffer.queued_revision = report.revision();
        buffer.durable_revision = report.revision();
        let disk_state = report.saved_history_state();
        buffer.current_state = disk_state;
        buffer.saved_state = Some(disk_state);
        buffer.saved_state_revision = buffer.saved_revision;
        buffer.next_state = disk_state.next();
        buffer.recovered_forward_edits = report.recovered_forward_edits().to_vec();
        buffer.recovered_undo_unavailable_reason = report.recovered_undo_unavailable_reason();
        let recovered_undo = if report.recovered_undo_edits().is_empty()
            || report.recovered_undo_unavailable_reason().is_some()
        {
            None
        } else {
            Some(EditTransaction::new(
                report.revision(),
                report.recovered_undo_edits().to_vec(),
                None,
                None,
            ))
        };
        if report.replayed() || report.revision() > report.saved_revision() {
            let depth = report.undo_depth_replayed().max(1);
            let current_raw = disk_state
                .raw()
                .checked_add(depth)
                .ok_or(BufferError::RevisionExhausted)?;
            buffer.current_state = HistoryStateId::new(current_raw);
            buffer.next_state = buffer.current_state.next();
            buffer.orphaned_deleted = false;
            buffer.recovered_undo_state = if recovered_undo.is_some() {
                Some(HistoryStateId::new(
                    disk_state
                        .raw()
                        .checked_add(depth - 1)
                        .ok_or(BufferError::RevisionExhausted)?,
                ))
            } else {
                None
            };
        } else {
            buffer.recovered_undo_state = None;
        }
        buffer.refresh_dirty();
        buffer.recovered_undo = recovered_undo;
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
            history_epoch: SourceGeneration::INITIAL,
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
            saved_metadata: MetadataSnapshot::new(TextEncoding::Utf8, false, line_ending),
            save_active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            orphaned_deleted: false,
            external_fingerprint: None,
            backing_path: None,
            backing_fingerprint: None,
            remap_pending: false,
            recovery_stream: None,
            recovery_worker: None,
            checkpoint_degraded: false,
            pending_completion: None,
            save_operation: None,
            pending_streaming_retry: None,
            inflight_pins: std::sync::Arc::new(std::sync::Mutex::new(
                std::collections::BTreeMap::new(),
            )),
            recovered_undo: None,
            recovered_forward_edits: Vec::new(),
            recovered_undo_unavailable_reason: Some("no recovery performed"),
            recovered_undo_state: None,
        })
    }

    /// Creates a stable editable sibling snapshot of a live read-only source.
    /// Saved source metadata controls decoding while pending output metadata stays unchanged.
    #[allow(
        clippy::too_many_lines,
        reason = "Handle verification and encoding adoption must succeed as one snapshot transaction."
    )]
    pub fn create_editable_snapshot(&mut self) -> BufferIoResult<PathBuf> {
        if self.metadata.source_policy != SourceConsistencyPolicy::LiveReadOnly {
            return self.metadata.path.clone().ok_or(BufferError::IoFailure);
        }
        let source_path = self.metadata.path.clone().ok_or(BufferError::IoFailure)?;
        let logical_fingerprint = self.external_fingerprint;
        let next_generation = self
            .source_generation
            .next()
            .ok_or(BufferError::RevisionExhausted)?;
        let next_history_epoch = self
            .history_epoch
            .next()
            .ok_or(BufferError::RevisionExhausted)?;
        let name = source_path
            .file_name()
            .ok_or(BufferError::IoFailure)?
            .to_string_lossy();
        let snapshot_path =
            source_path.with_file_name(format!(".{name}.kode-{}.base", self.id.raw()));
        let editable = mmap_paged::copy_editable_snapshot(&source_path, &snapshot_path)?;
        let backing_fingerprint = editable.fingerprint();
        let file = editable.into_file();
        let strategy = BufferStrategy::select_for_file_size(file.metadata()?.len());
        let source_metadata = self.saved_metadata;
        let table = if source_metadata.encoding == TextEncoding::Utf8 {
            let (source, handle_fingerprint) = mmap_paged::open_paged_source_from_file(
                file,
                SourceConsistencyPolicy::StableHandle,
            )?;
            if handle_fingerprint != backing_fingerprint {
                return Err(BufferError::ExternalConflict);
            }
            let source_len = source.len();
            let skip = persistence::source_bom_len(
                source.as_ref(),
                source_metadata.encoding,
                source_metadata.has_bom,
            )
            .map_err(|_| BufferError::IoFailure)?;
            let source: std::sync::Arc<dyn BackingSource> = if skip == 0 {
                source
            } else {
                std::sync::Arc::new(SliceSource::new(
                    source,
                    skip,
                    source_len.saturating_sub(skip),
                )?)
            };
            PieceTable::from_source(source)?
        } else {
            let before = crate::buffer::mmap_win32::fingerprint_open_file(&file)
                .map_err(|_| BufferError::IoFailure)?;
            if before != backing_fingerprint {
                return Err(BufferError::ExternalConflict);
            }
            let table = persistence::table_from_handle(
                &file,
                source_metadata.encoding,
                source_metadata.has_bom,
            )
            .map_err(|_| BufferError::IoFailure)?;
            let after = crate::buffer::mmap_win32::fingerprint_open_file(&file)
                .map_err(|_| BufferError::IoFailure)?;
            if after != backing_fingerprint {
                return Err(BufferError::ExternalConflict);
            }
            table
        };
        let mut snapshot = Self::from_text_with_id(self.id, "")?;
        snapshot.metadata = self.metadata.clone();
        snapshot.metadata.strategy = strategy;
        snapshot.metadata.source_policy = SourceConsistencyPolicy::StableHandle;
        snapshot.table = table;
        snapshot.revision = self.revision;
        snapshot.saved_revision = self.revision;
        snapshot.queued_revision = self.revision;
        snapshot.durable_revision = self.revision;
        snapshot.source_generation = next_generation;
        snapshot.history_epoch = next_history_epoch;
        snapshot.metadata.path = Some(source_path);
        snapshot.external_fingerprint = logical_fingerprint;
        snapshot.backing_path = Some(snapshot_path.clone());
        snapshot.backing_fingerprint = Some(backing_fingerprint);
        snapshot.current_state = self.current_state;
        snapshot.next_state = self.next_state;
        snapshot.saved_state = Some(self.current_state);
        snapshot.saved_state_revision = snapshot.saved_revision;
        snapshot.saved_metadata = self.saved_metadata;
        snapshot.orphaned_deleted = false;
        snapshot.refresh_dirty();
        *self = snapshot;
        Ok(snapshot_path)
    }

    /// Pins `state` and the current persistent metadata as the clean savepoint.
    pub fn mark_saved(&mut self, state: HistoryStateId) {
        let metadata = self.metadata.persistent_snapshot();
        self.mark_saved_with_metadata(state, metadata);
    }

    /// Pins the exact content and metadata snapshots produced by one save.
    pub(crate) fn mark_saved_with_metadata(
        &mut self,
        state: HistoryStateId,
        metadata: MetadataSnapshot,
    ) {
        self.saved_state = Some(state);
        self.saved_state_revision = self.saved_revision;
        self.saved_metadata = metadata;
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
        self.refresh_dirty();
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
