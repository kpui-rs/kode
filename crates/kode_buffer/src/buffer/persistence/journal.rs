// @author kongweiguang

//! Append-only recovery snapshots and restart replay.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::DocumentId;

const JOURNAL_MAGIC: &[u8; 8] = b"KODEJ01\0";

/// Appends a complete text snapshot to the per-document write-ahead journal.
pub(crate) fn append_wal(path: &Path, id: DocumentId, text: &str) -> std::io::Result<PathBuf> {
    let journal = journal_path(path, id)?;
    if let Some(parent) = journal.parent() {
        fs::create_dir_all(parent)?;
    }
    let fresh = !journal.exists();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&journal)?;
    if fresh {
        file.write_all(JOURNAL_MAGIC)?;
    }
    file.write_all(&(text.len() as u64).to_le_bytes())?;
    file.write_all(text.as_bytes())?;
    file.sync_data()?;
    Ok(journal)
}

/// Loads the last complete UTF-8 snapshot from a recovery journal.
pub(crate) fn load_wal(path: &Path, id: DocumentId) -> std::io::Result<Option<String>> {
    let journal = journal_path(path, id)?;
    if !journal.exists() {
        return Ok(None);
    }
    let raw = fs::read(journal)?;
    if !raw.starts_with(JOURNAL_MAGIC) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid recovery journal header",
        ));
    }
    let mut at = JOURNAL_MAGIC.len();
    let mut latest = None;
    while at + 8 <= raw.len() {
        let length = u64::from_le_bytes(raw[at..at + 8].try_into().map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid journal length")
        })?);
        at += 8;
        let length = usize::try_from(length).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "journal record exceeds address space",
            )
        })?;
        let Some(end) = at.checked_add(length) else {
            break;
        };
        if end > raw.len() {
            break;
        }
        let Ok(text) = String::from_utf8(raw[at..end].to_vec()) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "journal snapshot is invalid UTF-8",
            ));
        };
        latest = Some(text);
        at = end;
    }
    Ok(latest)
}

/// Returns the journal path associated with a document and recovery ID.
pub(crate) fn journal_path(path: &Path, id: DocumentId) -> std::io::Result<PathBuf> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "document has no parent directory",
        )
    })?;
    Ok(parent
        .join(".kode-recovery")
        .join(format!("{}.journal", id.raw())))
}

/// Clears a journal only after replacement and remapping have both succeeded.
pub(crate) fn clear_wal(path: &Path, id: DocumentId) -> std::io::Result<()> {
    match fs::remove_file(journal_path(path, id)?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
