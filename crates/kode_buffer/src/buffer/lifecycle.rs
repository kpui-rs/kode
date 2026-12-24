// @author kongweiguang
#![deny(unsafe_code)]

//! Document construction, recovery, and editable snapshot lifecycle.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use super::{
    BufferIoResult, DocumentMetadata, LineEnding, NEXT_DOCUMENT_ID, SavePhase,
    SourceConsistencyPolicy, TextBuffer, mmap_win32, ops, persistence,
};
use crate::buffer::piece_table::PieceTable;
use crate::{
    BufferError, BufferStrategy, DocumentId, DocumentRevision, SourceGeneration, TextEncoding,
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
            external_fingerprint: None,
            remap_pending: false,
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
