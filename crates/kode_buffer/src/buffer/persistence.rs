// @author kongweiguang

//! Durable save coordinator and post-commit remap retry.

mod encoding;
mod journal;

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::buffer::mmap_paged::{self, FileFingerprint};
use crate::buffer::source::{BackingSource, FileSource, SliceSource};
use crate::buffer::{SaveOutcome, TextBuffer, TextEncoding};
use crate::{BufferError, ByteOffset, DocumentId};

pub(super) use self::encoding::detect_document_with_policy;
use self::encoding::file_fingerprint;
pub(super) use self::journal::{append_wal, clear_wal, journal_path, load_wal};

const SAVE_CHUNK_BYTES: u64 = 64 * 1024;

/// Fault point used by deterministic atomic-save tests and storage wrappers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveFaultPoint {
    /// Fail after creating the sibling temporary file and before writing content.
    BeforeWrite,
    /// Fail after flushing the temporary file and before replacement.
    BeforeReplace,
    /// Report a durable save while simulating immediate remap contention.
    AfterReplaceBeforeRemap,
}

/// Save fault-injection seam.
pub trait SaveHooks: std::fmt::Debug + Send + Sync {
    /// Returns `true` when the requested save point should fail.
    fn fail_at(&self, point: SaveFaultPoint) -> bool;
}

/// Deterministic hook that fails at one selected save point.
#[derive(Clone, Copy, Debug, Default)]
pub struct SaveFaults {
    point: Option<SaveFaultPoint>,
}

impl SaveFaults {
    /// Creates a hook that fails at `point`.
    #[must_use]
    pub const fn at(point: SaveFaultPoint) -> Self {
        Self { point: Some(point) }
    }
}

impl SaveHooks for SaveFaults {
    fn fail_at(&self, point: SaveFaultPoint) -> bool {
        self.point == Some(point)
    }
}

/// Streams the current piece table to a sibling file and crosses the durable replacement boundary.
pub(crate) fn save(
    buffer: &mut TextBuffer,
    hooks: &dyn SaveHooks,
) -> Result<SaveOutcome, BufferError> {
    if buffer.metadata.source_policy == crate::SourceConsistencyPolicy::LiveReadOnly {
        return Err(BufferError::ReadOnlySource);
    }
    if buffer.metadata.binary_protected {
        return Err(BufferError::ContentProtected);
    }
    let target = buffer.metadata.path.clone().ok_or(BufferError::IoFailure)?;
    let next_revision = buffer
        .revision
        .next()
        .ok_or(BufferError::RevisionExhausted)?;
    let next_source_generation = buffer
        .source_generation
        .next()
        .ok_or(BufferError::RevisionExhausted)?;
    let temporary = temporary_path(&target, buffer.id);
    if temporary.exists() {
        fs::remove_file(&temporary).map_err(|_| BufferError::IoFailure)?;
    }
    if let Err(error) = write_and_flush(buffer, hooks, &temporary) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    if hooks.fail_at(SaveFaultPoint::BeforeReplace) {
        let _ = fs::remove_file(&temporary);
        return Err(BufferError::IoFailure);
    }
    let result = if target.exists() {
        crate::buffer::mmap_win32::replace_file(&target, &temporary)
    } else {
        crate::buffer::mmap_win32::move_new_file(&target, &temporary)
    };
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
        return Err(BufferError::IoFailure);
    }
    finish_committed_save(buffer, target, next_revision, next_source_generation, hooks)
}

fn write_and_flush(
    buffer: &TextBuffer,
    hooks: &dyn SaveHooks,
    temporary: &Path,
) -> Result<(), BufferError> {
    let mut output = save_to_temp(buffer, hooks, temporary)?;
    output.flush().map_err(|_| BufferError::IoFailure)?;
    crate::buffer::mmap_win32::flush_file(&output).map_err(|_| BufferError::IoFailure)?;
    drop(output);
    Ok(())
}

fn finish_committed_save(
    buffer: &mut TextBuffer,
    target: PathBuf,
    revision: crate::DocumentRevision,
    source_generation: crate::SourceGeneration,
    hooks: &dyn SaveHooks,
) -> Result<SaveOutcome, BufferError> {
    buffer.revision = revision;
    buffer.source_generation = source_generation;
    buffer.dirty = false;
    buffer.metadata.original_len =
        fs::metadata(&target).map_or(buffer.table.len(), |item| item.len());
    if hooks.fail_at(SaveFaultPoint::AfterReplaceBeforeRemap) {
        buffer.remap_pending = true;
        return Ok(SaveOutcome::CommittedRemapPending {
            revision,
            path: target,
        });
    }
    match table_from_saved_file(
        &target,
        buffer.metadata.encoding,
        buffer.metadata.has_bom,
        buffer.metadata.strategy,
    ) {
        Ok((table, fingerprint)) => {
            buffer.table = table;
            buffer.external_fingerprint = Some(fingerprint);
            buffer.metadata.source_policy =
                if buffer.metadata.strategy == crate::BufferStrategy::PagedReadOnlyMmap {
                    crate::SourceConsistencyPolicy::StableHandle
                } else {
                    crate::SourceConsistencyPolicy::OwnedMemory
                };
            if clear_wal(&target, buffer.id).is_err() {
                buffer.remap_pending = true;
                return Ok(SaveOutcome::CommittedRemapPending {
                    revision,
                    path: target,
                });
            }
            buffer.remap_pending = false;
            Ok(SaveOutcome::Committed { revision })
        }
        Err(_) => {
            buffer.remap_pending = true;
            Ok(SaveOutcome::CommittedRemapPending {
                revision,
                path: target,
            })
        }
    }
}

/// Retries a remap and recovery cleanup after the durable replacement point.
pub(crate) fn retry_remap(buffer: &mut TextBuffer) -> Result<(), BufferError> {
    if !buffer.remap_pending {
        return Ok(());
    }
    let target = buffer.metadata.path.clone().ok_or(BufferError::IoFailure)?;
    let (table, fingerprint) = table_from_saved_file(
        &target,
        buffer.metadata.encoding,
        buffer.metadata.has_bom,
        buffer.metadata.strategy,
    )
    .map_err(|_| BufferError::IoFailure)?;
    clear_wal(&target, buffer.id).map_err(|_| BufferError::IoFailure)?;
    buffer.table = table;
    buffer.external_fingerprint = Some(fingerprint);
    buffer.metadata.source_policy =
        if buffer.metadata.strategy == crate::BufferStrategy::PagedReadOnlyMmap {
            crate::SourceConsistencyPolicy::StableHandle
        } else {
            crate::SourceConsistencyPolicy::OwnedMemory
        };
    buffer.remap_pending = false;
    Ok(())
}

fn save_to_temp(
    buffer: &TextBuffer,
    hooks: &dyn SaveHooks,
    temporary: &Path,
) -> Result<File, BufferError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary)
        .map_err(|_| BufferError::IoFailure)?;
    if hooks.fail_at(SaveFaultPoint::BeforeWrite) {
        return Err(BufferError::IoFailure);
    }
    write_bom(&mut file, buffer.metadata.encoding, buffer.metadata.has_bom)?;
    let mut start = 0_u64;
    while start < buffer.table.len() {
        let mut end = (start + SAVE_CHUNK_BYTES).min(buffer.table.len());
        while end > start && !buffer.table.is_boundary(ByteOffset(end))? {
            end -= 1;
        }
        if end == start {
            return Err(BufferError::InvalidUtf8Boundary {
                offset: ByteOffset(start),
            });
        }
        let bytes = buffer
            .table
            .read_range(ByteOffset(start), ByteOffset(end))?;
        let text = std::str::from_utf8(&bytes).map_err(|_| BufferError::InvalidText)?;
        write_encoded(&mut file, text, &bytes, buffer.metadata.encoding)?;
        start = end;
    }
    Ok(file)
}

fn write_bom(file: &mut File, encoding: TextEncoding, has_bom: bool) -> Result<(), BufferError> {
    if !has_bom {
        return Ok(());
    }
    let bom: &[u8] = match encoding {
        TextEncoding::Utf8 => &[0xef, 0xbb, 0xbf],
        TextEncoding::Utf16Le => &[0xff, 0xfe],
        TextEncoding::Utf16Be => &[0xfe, 0xff],
    };
    file.write_all(bom).map_err(|_| BufferError::IoFailure)
}

fn write_encoded(
    file: &mut File,
    text: &str,
    bytes: &[u8],
    encoding: TextEncoding,
) -> Result<(), BufferError> {
    match encoding {
        TextEncoding::Utf8 => file.write_all(bytes).map_err(|_| BufferError::IoFailure),
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
            for unit in text.encode_utf16() {
                let encoded = if encoding == TextEncoding::Utf16Le {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                file.write_all(&encoded)
                    .map_err(|_| BufferError::IoFailure)?;
            }
            Ok(())
        }
    }
}

fn table_from_saved_file(
    path: &Path,
    encoding: TextEncoding,
    has_bom: bool,
    strategy: crate::BufferStrategy,
) -> std::io::Result<(crate::buffer::piece_table::PieceTable, FileFingerprint)> {
    if encoding != TextEncoding::Utf8 {
        return table_from_utf16_file(path, encoding, has_bom);
    }
    let metadata = fs::metadata(path)?;
    let (source, fingerprint) = if strategy == crate::BufferStrategy::PagedReadOnlyMmap {
        mmap_paged::open_paged_source(path)?
    } else {
        (
            Arc::new(FileSource::open(path)?) as Arc<dyn BackingSource>,
            file_fingerprint(path, metadata.len())?,
        )
    };
    let skip = if has_bom { 3 } else { 0 };
    let source: Arc<dyn BackingSource> = if skip == 0 {
        source
    } else {
        Arc::new(SliceSource::new(
            source,
            skip,
            metadata.len().saturating_sub(skip),
        )?)
    };
    Ok((
        crate::buffer::piece_table::PieceTable::from_source(source)?,
        fingerprint,
    ))
}

fn table_from_utf16_file(
    path: &Path,
    encoding: TextEncoding,
    has_bom: bool,
) -> std::io::Result<(crate::buffer::piece_table::PieceTable, FileFingerprint)> {
    let raw = fs::read(path)?;
    let skip = if has_bom { 2 } else { 0 };
    let payload = raw.get(skip..).unwrap_or_default();
    let words: Vec<u16> = payload
        .chunks_exact(2)
        .map(|pair| {
            if encoding == TextEncoding::Utf16Le {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    let text = String::from_utf16_lossy(&words);
    Ok((
        crate::buffer::piece_table::PieceTable::from_text(&text)?,
        file_fingerprint(path, raw.len() as u64)?,
    ))
}

fn temporary_path(target: &Path, id: DocumentId) -> PathBuf {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    target.with_file_name(format!(".{name}.kode-{}.tmp", id.raw()))
}
