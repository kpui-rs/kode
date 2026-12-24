// @author kongweiguang
#![deny(unsafe_code)]

//! Safe public handle-bound physical file identity and ownership helpers.
//!
//! These helpers re-export the existing platform file primitives without introducing
//! any new `unsafe` code or hashing mutable file contents during ownership checks.

use std::fs::File;
use std::io;
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;

pub use crate::buffer::mmap_paged::FileFingerprint;

/// Compares only immutable physical identity (volume/device ID and file index/inode).
///
/// Mutable file size and write timestamps are intentionally ignored so partial writes
/// and flush failures still recognize the same owned file handle.
#[must_use]
pub fn same_physical_identity(actual: &FileFingerprint, expected: &FileFingerprint) -> bool {
    crate::buffer::mmap_paged::same_physical_identity(actual, expected)
}

/// Returns the raw physical identity of an open file handle without reading or hashing bytes.
pub fn physical_identity_of_file(file: &File) -> io::Result<FileFingerprint> {
    crate::buffer::mmap_win32::fingerprint_of_file(file)
}

/// Opens `path` without following a final symlink where supported and returns its raw identity.
pub fn physical_identity_of_path(path: &Path) -> io::Result<FileFingerprint> {
    let file = open_regular_no_follow(path)?;
    physical_identity_of_file(&file)
}

/// Opens a real non-symlink directory without following reparse points and returns its identity.
///
/// Kept separate from [`physical_identity_of_path`] so regular-file verification continues
/// rejecting directories and reparse points.
pub fn physical_identity_of_dir(path: &Path) -> io::Result<FileFingerprint> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_READ_ATTRIBUTES: u32 = 0x0080;
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        const FILE_SHARE_WRITE: u32 = 0x0000_0002;
        const FILE_SHARE_DELETE: u32 = 0x0000_0004;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

        let file = std::fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let file_type = file.metadata()?.file_type();
        if !file_type.is_dir() || file_type.is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path is not a regular directory",
            ));
        }
        physical_identity_of_file(&file)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;

        let meta = std::fs::symlink_metadata(path)?;
        if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path is not a regular directory",
            ));
        }
        let file = File::open(path)?;
        let opened_meta = file.metadata()?;
        if !opened_meta.file_type().is_dir()
            || opened_meta.dev() != meta.dev()
            || opened_meta.ino() != meta.ino()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "directory changed while opening",
            ));
        }
        physical_identity_of_file(&file)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let meta = std::fs::symlink_metadata(path)?;
        if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path is not a regular directory",
            ));
        }
        physical_identity_of_file(&File::open(path)?)
    }
}

/// Creates a new file with `create_new` semantics and retains exclusive delete/write ownership.
///
/// On Windows the handle requests `GENERIC_READ | GENERIC_WRITE | DELETE` with
/// `FILE_SHARE_READ`, preventing other processes from unlinking, renaming, or writing
/// the file while the handle remains open.
pub fn create_exclusive_owned_file(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        const GENERIC_READ: u32 = 0x8000_0000;
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const DELETE: u32 = 0x0001_0000;
        const FILE_SHARE_READ: u32 = 0x0000_0001;

        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
            .share_mode(FILE_SHARE_READ)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        crate::buffer::mmap_win32::create_temp_file(path)
    }
}

/// Opens an existing regular file without following a final symlink, blocking concurrent writers.
///
/// On Windows this uses `FILE_SHARE_READ | FILE_FLAG_OPEN_REPARSE_POINT` so callers can
/// read and verify a file without another process mutating or replacing it mid-check.
pub fn open_for_verified_read(path: &Path) -> io::Result<File> {
    open_regular_no_follow(path)
}

/// Opens an existing file for handle-bound deletion on Windows without following reparse points.
#[cfg(windows)]
pub fn open_for_owned_delete(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;

    const GENERIC_READ: u32 = 0x8000_0000;
    const DELETE: u32 = 0x0001_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    std::fs::OpenOptions::new()
        .read(true)
        .access_mode(GENERIC_READ | DELETE)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Marks the retained handle itself for deletion, never a substituted directory entry.
#[cfg(windows)]
pub fn delete_owned_handle(file: &File) -> io::Result<()> {
    crate::buffer::mmap_win32::delete_owned_handle(file)
}

/// Renames the retained handle itself to `target`, keeping the handle alive across publication.
///
/// Requires the handle to have been opened with `DELETE` access (such as via
/// [`create_exclusive_owned_file`] or [`open_for_owned_delete`]).
#[cfg(windows)]
pub fn rename_owned_handle(file: &File, target: &Path, replace_if_exists: bool) -> io::Result<()> {
    crate::buffer::mmap_win32::rename_owned_handle(file, target, replace_if_exists)
}

/// Returns the current OS path referenced by an already-open handle.
#[cfg(windows)]
pub fn handle_path(file: &File) -> io::Result<PathBuf> {
    crate::buffer::mmap_win32::handle_path(file)
}

/// Flushes the containing directory after a publication or deletion.
pub fn sync_parent_dir(path: &Path) -> io::Result<()> {
    crate::buffer::mmap_win32::sync_parent_dir(path)
}

/// Opens a regular file without following a final symlink or reparse point where supported.
fn open_regular_no_follow(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        const GENERIC_READ: u32 = 0x8000_0000;
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

        let file = std::fs::OpenOptions::new()
            .read(true)
            .access_mode(GENERIC_READ)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path is not a regular file",
            ));
        }
        Ok(file)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;

        let meta = std::fs::symlink_metadata(path)?;
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path is not a regular file",
            ));
        }
        let file = File::open(path)?;
        let opened_meta = file.metadata()?;
        if !opened_meta.file_type().is_file()
            || opened_meta.dev() != meta.dev()
            || opened_meta.ino() != meta.ino()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path changed while opening",
            ));
        }
        Ok(file)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let meta = std::fs::symlink_metadata(path)?;
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path is not a regular file",
            ));
        }
        File::open(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_identity_of_dir_matches_same_dir_and_rejects_file() {
        let dir = std::env::temp_dir().join(format!("kode-dir-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("entry.txt");
        std::fs::write(&file_path, b"data").unwrap();

        let id_a = physical_identity_of_dir(&dir).unwrap();
        let id_b = physical_identity_of_dir(&dir).unwrap();
        assert!(same_physical_identity(&id_a, &id_b));
        assert!(physical_identity_of_dir(&file_path).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
