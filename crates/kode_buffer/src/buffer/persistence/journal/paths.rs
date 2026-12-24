// @author kongweiguang
#![deny(unsafe_code)]

//! Legacy and generation journal path and record-presence inspection.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::DocumentId;

use super::frame;

/// Returns whether a generation contains any bytes beyond its fixed header.
/// Partial records count as present so cleanup never mistakes them for an empty generation.
pub(crate) fn journal_has_records(path: &Path) -> io::Result<bool> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.len() > frame::HEADER_BYTES as u64),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Returns whether an artifact contains edits or a damaged/incomplete header.
pub(crate) fn journal_needs_recovery(path: &Path) -> io::Result<bool> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.len() != frame::HEADER_BYTES as u64),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Returns whether a path exists, propagating errors other than `NotFound`.
pub(crate) fn path_exists(path: &Path) -> io::Result<bool> {
    match fs::metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Returns the legacy journal path associated with a document and recovery ID.
pub(crate) fn journal_path(path: &Path, id: DocumentId) -> io::Result<PathBuf> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "document has no parent directory",
        )
    })?;
    Ok(parent
        .join(".kode-recovery")
        .join(format!("{}.journal", id.raw())))
}
