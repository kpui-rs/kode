// @author kongweiguang
#![deny(unsafe_code)]

//! Streaming reopen-with-encoding and undo-aware line-ending conversion helpers.

use std::sync::atomic::Ordering;

use super::super::piece_table::PieceTable;
use super::super::{
    BufferIoResult, LineEnding, MetadataSnapshot, SavePhase, TextBuffer, TextEncoding, persistence,
};
use crate::{BufferError, ByteOffset, EditTransaction, HistoryStateId, UndoTree};

impl TextBuffer {
    /// Re-decodes the backing file on disk using `encoding` while preserving document identity.
    ///
    /// Bumps `source_generation` and `history_epoch` so any prior `UndoTree` entries are
    /// cleanly rejected as `StaleHistory` rather than corrupting the newly decoded bytes.
    pub fn reopen_with_encoding(&mut self, encoding: TextEncoding) -> BufferIoResult<()> {
        if self.save_active.load(Ordering::Acquire) {
            return Err(BufferError::SaveInProgress);
        }
        let path = self.metadata.path.clone().ok_or(BufferError::IoFailure)?;
        let next_generation = self
            .source_generation
            .next()
            .ok_or(BufferError::RevisionExhausted)?;
        let next_history_epoch = self
            .history_epoch
            .next()
            .ok_or(BufferError::RevisionExhausted)?;
        let file_len = std::fs::metadata(&path)
            .map_err(|_| BufferError::IoFailure)?
            .len();
        let strategy = crate::BufferStrategy::select_for_file_size(file_len);
        let detected = persistence::detect_document_with_encoding(&path, strategy, encoding)
            .map_err(|_| BufferError::IoFailure)?;
        let table = if let Some(source) = detected.source {
            PieceTable::from_source(source).map_err(|_| BufferError::IoFailure)?
        } else {
            PieceTable::from_text(detected.text.as_deref().unwrap_or_default())
                .map_err(|_| BufferError::IoFailure)?
        };
        if let Some(stream) = self.recovery_stream.take() {
            if let Some(worker) = self.recovery_worker.take() {
                let _ = worker.shutdown(std::time::Duration::from_secs(2));
            }
            let _ = stream.discard();
        }
        let saved_content_digest = Self::bounded_content_digest(&table);
        self.table = table;
        self.metadata.encoding = detected.encoding;
        self.metadata.line_ending = detected.line_ending;
        self.metadata.has_bom = detected.has_bom;
        self.metadata.binary_protected = detected.binary_protected;
        self.metadata.strategy = strategy;
        self.metadata.source_policy = detected.source_policy;
        self.metadata.original_len = file_len;
        self.source_generation = next_generation;
        self.history_epoch = next_history_epoch;
        self.current_state = HistoryStateId::INITIAL;
        self.saved_state = Some(HistoryStateId::INITIAL);
        self.saved_state_revision = self.revision;
        self.saved_revision = self.revision;
        self.queued_revision = self.revision;
        self.durable_revision = self.revision;
        self.next_state = HistoryStateId::INITIAL.next();
        self.saved_metadata = MetadataSnapshot::new(
            detected.encoding,
            detected.has_bom,
            detected.line_ending,
        );
        self.saved_content_digest = saved_content_digest;
        self.content_matches_saved = true;
        self.dirty = false;
        self.orphaned_deleted = false;
        self.external_fingerprint = Some(detected.fingerprint);
        self.backing_path = None;
        self.backing_fingerprint = None;
        self.remap_pending = false;
        self.checkpoint_degraded = false;
        self.pending_completion = None;
        self.save_operation = None;
        self.pending_streaming_retry = None;
        self.recovered_undo = None;
        self.recovered_forward_edits.clear();
        self.recovered_undo_state = None;
        self.recovered_undo_unavailable_reason = Some("reopened with encoding");
        self.save_phase = SavePhase::Idle;
        Ok(())
    }

    /// Scans the buffer in 64 KiB chunks to detect whether any line ending differs from `target`.
    pub fn has_non_matching_line_ending(&self, target: LineEnding) -> BufferIoResult<bool> {
        const CHUNK_BYTES: u64 = 64 * 1024;
        let len = self.table.len();
        let mut start = 0_u64;
        let mut pending_cr = false;
        while start < len {
            let mut end = (start + CHUNK_BYTES).min(len);
            while end > start && !self.table.is_boundary(ByteOffset(end))? {
                end -= 1;
            }
            if end == start {
                return Err(BufferError::InvalidUtf8Boundary {
                    offset: ByteOffset(start),
                });
            }
            let bytes = self.table.read_range(ByteOffset(start), ByteOffset(end))?;
            let mut idx = 0_usize;
            if pending_cr {
                pending_cr = false;
                let was_crlf = bytes.first() == Some(&b'\n');
                match (target, was_crlf) {
                    (LineEnding::CrLf, false)
                    | (LineEnding::Cr, true)
                    | (LineEnding::Lf, _) => return Ok(true),
                    _ => {}
                }
                if was_crlf {
                    idx = 1;
                }
            }
            while idx < bytes.len() {
                match bytes[idx] {
                    b'\r' => {
                        if idx + 1 == bytes.len() {
                            pending_cr = true;
                            break;
                        }
                        let is_crlf = bytes[idx + 1] == b'\n';
                        match (target, is_crlf) {
                            (LineEnding::Lf, _) => return Ok(true),
                            (LineEnding::CrLf, false) => return Ok(true),
                            (LineEnding::Cr, true) => return Ok(true),
                            _ => {}
                        }
                        idx += if is_crlf { 2 } else { 1 };
                    }
                    b'\n' => {
                        if target != LineEnding::Lf {
                            return Ok(true);
                        }
                        idx += 1;
                    }
                    _ => idx += 1,
                }
            }
            start = end;
        }
        if pending_cr && target != LineEnding::Cr {
            return Ok(true);
        }
        Ok(false)
    }

    /// Converts all line terminators to `target` as a single undoable transaction on `history`.
    ///
    /// Restoring the entry via `history.undo(self)` reverts both buffer bytes and
    /// `metadata.line_ending` atomically.
    pub fn convert_line_ending_with_undo(
        &mut self,
        history: &mut UndoTree,
        target: LineEnding,
    ) -> BufferIoResult<bool> {
        if self.metadata.binary_protected {
            return Err(BufferError::ContentProtected);
        }
        let before_eol = self.metadata.line_ending;
        let content_changed = self.has_non_matching_line_ending(target)?;
        let meta_changed = before_eol != target;
        if !content_changed && !meta_changed {
            return Ok(false);
        }
        if content_changed {
            let raw = self.read_text()?;
            let normalized = crate::normalize_line_endings(&raw, target);
            let tx = EditTransaction::single(
                self.revision,
                ByteOffset::ZERO,
                ByteOffset(self.len()),
                normalized,
            );
            history.apply_with_line_ending(self, tx, before_eol, target)?;
        }
        self.set_line_ending(target);
        Ok(true)
    }
}
