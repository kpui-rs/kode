// @author kongweiguang
#![deny(unsafe_code)]

//! Checkpoint replacement, filtered replay, and compatibility-checked WAL cleanup.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::PieceTable;
use crate::{DocumentId, DocumentRevision};

use super::super::manifest::SaveIntent;
use super::intent::append_save_intent_file;
use super::{ReplayOutcome, ScanReport, checkpoint, journal_path, replay, scan_file_any};

/// Replaces recovery history with one verified snapshot after a save rebase.
#[cfg(test)]
pub(crate) fn rewrite_checkpoint_for_save(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    text: &str,
) -> io::Result<PathBuf> {
    rewrite_checkpoint_for_save_with(
        path,
        id,
        source,
        revision,
        text,
        &checkpoint::replace_journal,
    )
}

/// Replaces recovery history by streaming a piece table through checkpoint chunks.
pub(crate) fn rewrite_checkpoint_table_for_save(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    table: &PieceTable,
) -> io::Result<PathBuf> {
    let journal = journal_path(path, id)?;
    checkpoint::write_checkpoint_table(
        &journal,
        source,
        revision,
        table,
        &checkpoint::replace_journal,
    )?;
    Ok(journal)
}

/// Checkpoint replacement with an explicit publication seam for fault injection.
#[cfg(test)]
pub(crate) fn rewrite_checkpoint_for_save_with(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    text: &str,
    replace: checkpoint::ReplaceFn<'_>,
) -> io::Result<PathBuf> {
    let journal = journal_path(path, id)?;
    checkpoint::write_checkpoint_text(&journal, source, revision, text, replace)?;
    Ok(journal)
}

/// Replays through the exact handle and gated report selected by the caller.
pub(crate) fn replay_wal_file_filtered(
    file: &fs::File,
    report: &ScanReport,
    table: &mut PieceTable,
    skip_through: DocumentRevision,
) -> io::Result<ReplayOutcome> {
    if report.last_discard_intent.is_some() {
        return Ok(ReplayOutcome::default());
    }
    replay::replay_committed_filtered_with_undo(file, report, table, skip_through)
}

/// Appends a save intent through the legacy document/ID path entry point.
pub(crate) fn append_save_intent(
    path: &Path,
    id: DocumentId,
    intent: &SaveIntent,
) -> io::Result<PathBuf> {
    let journal = journal_path(path, id)?;
    append_save_intent_file(&journal, intent)
}

/// Clears a journal only after replacement and remapping have both succeeded.
pub(crate) fn clear_wal(path: &Path, id: DocumentId) -> io::Result<()> {
    let journal = journal_path(path, id)?;
    ensure_compatible_journal(&journal)?;
    match fs::remove_file(&journal) {
        Ok(()) => crate::buffer::mmap_win32::sync_parent_dir(&journal),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Refuses to replace or delete a journal whose header is legacy, future, or corrupt.
pub(crate) fn ensure_compatible_journal(path: &Path) -> io::Result<()> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    scan_file_any(&file).map(|_| ())
}
