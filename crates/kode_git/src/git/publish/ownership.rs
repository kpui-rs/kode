// @author kongweiguang

//! Handle-based physical file identity and ownership helpers backed by `kode_buffer`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub(in crate::git) use kode_buffer::buffer::file_ownership::physical_identity_of_path;
pub(super) use kode_buffer::buffer::file_ownership::{
    FileFingerprint, create_exclusive_owned_file, open_for_verified_read,
    physical_identity_of_file, same_physical_identity, sync_parent_dir,
};
#[cfg(windows)]
pub(super) use kode_buffer::buffer::file_ownership::{
    delete_owned_handle, handle_path, open_for_owned_delete, rename_owned_handle,
};

use super::super::error::GitError;

/// Captures immutable physical identity (`volume_serial/dev`, `file_index/ino`) from an open handle.
pub(super) fn capture_file_identity(file: &File, path: &Path) -> Result<FileFingerprint, GitError> {
    let identity = physical_identity_of_file(file)
        .map_err(|error| io_error("stat owned file", path, error))?;
    if identity.volume_serial == 0 && identity.file_index == 0 {
        return Err(GitError::Io {
            operation: "stat owned file",
            path: path.to_path_buf(),
            message: "filesystem did not report a stable physical file identity".to_owned(),
        });
    }
    Ok(identity)
}

/// Checks that an already-open handle still refers to the captured physical file identity.
pub(super) fn handle_matches_identity(file: &File, expected: &FileFingerprint) -> bool {
    physical_identity_of_file(file).is_ok_and(|actual| same_physical_identity(&actual, expected))
}

/// Checks that the live directory entry at `path` still resolves (no-follow) to `expected`.
pub(super) fn verify_live_path_identity(path: &Path, expected: &FileFingerprint) -> bool {
    physical_identity_of_path(path).is_ok_and(|actual| same_physical_identity(&actual, expected))
}

/// Verifies both the retained handle identity and that `path` still names that exact regular file.
pub(super) fn verify_owned_handle_path(
    file: &File,
    path: &Path,
    expected: &FileFingerprint,
) -> bool {
    if !handle_matches_identity(file, expected) {
        return false;
    }
    let Ok(link_meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !link_meta.file_type().is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        let Ok(actual_handle_path) = handle_path(file) else {
            return false;
        };
        let Ok(expected_canon) = std::fs::canonicalize(path) else {
            return false;
        };
        actual_handle_path == expected_canon
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // Fail closed on hardlinked or redirected entries where safe Rust cannot hold unlinkat.
        if link_meta.nlink() != 1 {
            return false;
        }
        if let Some(parent) = path.parent()
            && !is_real_dir_no_follow(parent)
        {
            return false;
        }
        link_meta.dev() == expected.volume_serial && link_meta.ino() == expected.file_index
    }
    #[cfg(not(any(windows, unix)))]
    {
        false
    }
}

/// Deletes an owned file via its retained handle on Windows, or fail-closed verification on Unix.
///
/// Without `unsafe` `unlinkat`, Unix cannot maintain kernel-level replacement exclusion across
/// the final unlink; ambiguous, hardlinked, symlinked, or substituted entries are preserved.
pub(super) fn delete_owned_file(
    file: &File,
    path: &Path,
    expected: &FileFingerprint,
) -> Result<(), GitError> {
    if !handle_matches_identity(file, expected) {
        return Err(GitError::ActiveIndexLock {
            path: path.to_path_buf(),
        });
    }
    #[cfg(windows)]
    {
        delete_owned_handle(file).map_err(|error| io_error("delete owned handle", path, error))?;
        Ok(())
    }
    #[cfg(unix)]
    {
        if !verify_owned_handle_path(file, path, expected)
            || !verify_live_path_identity(path, expected)
        {
            return Err(GitError::ActiveIndexLock {
                path: path.to_path_buf(),
            });
        }
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error("remove owned file", path, error)),
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        Err(GitError::Io {
            operation: "delete owned file",
            path: path.to_path_buf(),
            message: "platform does not support identity-verified deletion".to_owned(),
        })
    }
}

/// Reads an existing regular file and captures its physical identity from one open handle.
pub(super) fn read_file_and_identity(
    path: &Path,
) -> Result<Option<(Vec<u8>, FileFingerprint)>, GitError> {
    let file = match open_for_verified_read(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error("open verified file", path, error)),
    };
    let (_file, bytes, id) = read_and_verify_handle(file, path)?;
    Ok(Some((bytes, id)))
}

/// Reads a regular file, captures its physical identity, and retains the open handle for cleanup.
///
/// On Windows the handle requests `GENERIC_READ | DELETE` with
/// `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE` so cleanup can delete the verified
/// file object directly via `delete_owned_handle` while matching Unix open-fd semantics (verified
/// bytes are already captured in memory and never re-read during publication). On Unix the open
/// descriptor pins the inode so the kernel cannot reuse it before cleanup finishes.
pub(super) fn read_file_and_identity_retained(
    path: &Path,
) -> Result<Option<(File, Vec<u8>, FileFingerprint)>, GitError> {
    let file = match open_for_retained_temp_index(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error("open verified temp index", path, error)),
    };
    read_and_verify_handle(file, path).map(Some)
}

/// Reads all bytes from `file` while confirming its physical identity stayed stable throughout.
fn read_and_verify_handle(
    mut file: File,
    path: &Path,
) -> Result<(File, Vec<u8>, FileFingerprint), GitError> {
    let before = capture_file_identity(&file, path)?;
    let bytes = read_handle_bytes(&mut file, path)?;
    let after = capture_file_identity(&file, path)?;
    if !same_physical_identity(&after, &before) {
        return Err(GitError::Io {
            operation: "verify read file",
            path: path.to_path_buf(),
            message: "file identity changed while reading".to_owned(),
        });
    }
    Ok((file, bytes, before))
}

/// Opens a verified temp index without following reparse points while keeping the handle live.
fn open_for_retained_temp_index(path: &Path) -> std::io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        const GENERIC_READ: u32 = 0x8000_0000;
        const DELETE: u32 = 0x0001_0000;
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        const FILE_SHARE_WRITE: u32 = 0x0000_0002;
        const FILE_SHARE_DELETE: u32 = 0x0000_0004;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

        let file = std::fs::OpenOptions::new()
            .read(true)
            .access_mode(GENERIC_READ | DELETE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path is not a regular file",
            ));
        }
        Ok(file)
    }
    #[cfg(not(windows))]
    {
        open_for_verified_read(path)
    }
}

/// Reads all bytes from offset zero through an already-open file handle.
pub(super) fn read_handle_bytes(file: &mut File, path: &Path) -> Result<Vec<u8>, GitError> {
    file.seek(SeekFrom::Start(0))
        .map_err(|error| io_error("seek verified file", path, error))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| io_error("read verified file", path, error))?;
    Ok(bytes)
}

/// Returns `true` when `path` is a real non-symlink directory.
pub(super) fn is_real_dir_no_follow(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.file_type().is_dir() && !meta.file_type().is_symlink())
}

/// Builds a filesystem error retaining operation and path context.
pub(super) fn io_error(operation: &'static str, path: &Path, error: std::io::Error) -> GitError {
    GitError::Io {
        operation,
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}
