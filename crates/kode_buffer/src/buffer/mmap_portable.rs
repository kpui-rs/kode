// @author kongweiguang
#![deny(unsafe_code)]

//! Safe file operations for non-Windows builds.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
#[cfg(not(unix))]
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::buffer::mmap_paged::{FNV_OFFSET, FileFingerprint, fnv1a_update, mix_mutation_stamp};

#[cfg(unix)]
fn platform_identity(metadata: &Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (metadata.dev(), metadata.ino())
}

#[cfg(not(unix))]
fn platform_identity(_metadata: &Metadata) -> (u64, u64) {
    (0, 0)
}

#[cfg(unix)]
fn platform_has_multiple_hardlinks(path: &Path) -> Option<bool> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|metadata| metadata.nlink() > 1)
}

#[cfg(not(unix))]
fn platform_has_multiple_hardlinks(_path: &Path) -> Option<bool> {
    None
}

/// Builds a raw identity fingerprint from platform metadata.
fn metadata_fingerprint(metadata: &Metadata) -> FileFingerprint {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_nanos() as u64);
    let (volume_serial, file_index) = platform_identity(metadata);
    FileFingerprint {
        volume_serial,
        file_index,
        file_size: metadata.len(),
        last_write_time: modified,
    }
}

/// Streams an FNV-1a digest from offset zero without sharing a file cursor.
fn digest_open_file(file: &File) -> io::Result<u64> {
    let length = file.metadata()?.len();
    let mut hash = FNV_OFFSET;
    let mut offset = 0_u64;
    let mut buffer = vec![0_u8; 64 * 1024];
    while offset < length {
        let wanted = buffer
            .len()
            .min(usize::try_from(length - offset).unwrap_or(usize::MAX));
        let count = read_positional(file, offset, &mut buffer[..wanted])?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "file ended while hashing",
            ));
        }
        hash = fnv1a_update(hash, &buffer[..count]);
        offset += count as u64;
    }
    Ok(hash)
}

#[cfg(unix)]
fn read_positional(file: &File, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buffer, offset)
}

#[cfg(not(unix))]
fn read_positional(file: &File, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
    use std::io::{Seek, SeekFrom};

    let mut clone = file.try_clone()?;
    clone.seek(SeekFrom::Start(offset))?;
    clone.read(buffer)
}

/// Returns a content-strengthened fingerprint for a path through one handle.
pub(crate) fn fingerprint(path: &Path) -> io::Result<FileFingerprint> {
    fingerprint_open_file(&File::open(path)?)
}

/// Hashes every byte through the supplied handle with bounded memory.
pub(crate) fn fingerprint_open_file(file: &File) -> io::Result<FileFingerprint> {
    let before = metadata_fingerprint(&file.metadata()?);
    let digest = digest_open_file(file)?;
    let after = metadata_fingerprint(&file.metadata()?);
    if before.file_size != after.file_size
        || before.last_write_time != after.last_write_time
        || before.volume_serial != after.volume_serial
        || before.file_index != after.file_index
    {
        return Err(io::Error::other("file changed while fingerprinting"));
    }
    Ok(FileFingerprint {
        last_write_time: mix_mutation_stamp(after.last_write_time, digest),
        ..after
    })
}

/// Returns the raw physical identity of an open file without hashing its contents.
pub(crate) fn fingerprint_of_file(file: &File) -> io::Result<FileFingerprint> {
    Ok(metadata_fingerprint(&file.metadata()?))
}

/// Opens a WAL without an OS writer guarantee; portable append always revalidates.
pub(crate) fn open_wal_exclusive(path: &Path, write_access: bool) -> io::Result<File> {
    OpenOptions::new().read(true).write(write_access).open(path)
}

/// Creates a sibling temporary file with create-new semantics.
pub(crate) fn create_temp_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)
}

/// Returns whether a path has more than one hard link when the platform exposes link counts.
///
/// Atomic replacement publishes a new identity and therefore breaks hardlink sharing.
pub(crate) fn has_multiple_hardlinks(path: &Path) -> Option<bool> {
    platform_has_multiple_hardlinks(path)
}

/// Flushes all file data on non-Windows builds.
pub(crate) fn flush_file(file: &File) -> io::Result<()> {
    file.sync_all()
}

/// Flushes the containing directory after a rename has published a file.
pub(crate) fn sync_parent_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let parent = path
            .parent()
            .filter(|directory| !directory.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        File::open(parent)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// Replaces a target while retaining a strict no-replace hard-link backup on POSIX.
///
/// The backup link and the replacement rename are separate syscalls, so this pair is
/// intentionally non-atomic on POSIX. Any uncertain failure preserves the backup and
/// returns RecoveryRequired instead of unlinking evidence; Windows uses ReplaceFileW.
pub(crate) fn replace_file(
    target: &Path,
    replacement: &Path,
    expected_target_identity: Option<FileFingerprint>,
) -> io::Result<Option<PathBuf>> {
    use crate::buffer::mmap_paged::{recovery_required_error, verify_target_identity};

    let expected = expected_target_identity.ok_or_else(recovery_required_error)?;
    verify_target_identity(target, Some(expected))?;
    let backup = crate::buffer::mmap_paged::controlled_backup_path(target);
    if let Err(error) = fs::hard_link(target, &backup) {
        return if error.kind() == io::ErrorKind::AlreadyExists {
            Err(recovery_required_error())
        } else {
            Err(error)
        };
    }
    let backup_matches = fingerprint(&backup).is_ok_and(|actual| actual == expected);
    if !backup_matches || verify_target_identity(target, Some(expected)).is_err() {
        return Err(recovery_required_error());
    }
    if fs::rename(replacement, target).is_err() {
        return Err(recovery_required_error());
    }
    Ok(Some(backup))
}

/// Moves a sibling file into a path that does not yet exist without replacing a racer.
pub(crate) fn move_new_file(
    target: &Path,
    replacement: &Path,
    expected_target_identity: Option<FileFingerprint>,
) -> io::Result<()> {
    use crate::buffer::mmap_paged::recovery_required_error;

    crate::buffer::mmap_paged::verify_target_identity(target, expected_target_identity)?;
    fs::hard_link(replacement, target)?;
    if fs::remove_file(replacement).is_err() {
        return Err(recovery_required_error());
    }
    Ok(())
}
