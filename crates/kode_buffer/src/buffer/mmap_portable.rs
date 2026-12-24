// @author kongweiguang
#![deny(unsafe_code)]

//! Safe file operations for non-Windows builds.

use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::Path;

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

/// Streams an FNV-1a digest from the current position of an open file.
fn digest_open_file(file: &mut File) -> io::Result<u64> {
    let mut hash = FNV_OFFSET;
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            return Ok(hash);
        }
        hash = fnv1a_update(hash, &buffer[..count]);
    }
}

/// Returns a content-strengthened fingerprint for files below the strategy threshold.
pub(crate) fn fingerprint(path: &Path) -> io::Result<FileFingerprint> {
    let metadata = fs::metadata(path)?;
    if metadata.len() >= crate::MMAP_STRATEGY_THRESHOLD_BYTES {
        return Ok(metadata_fingerprint(&metadata));
    }
    let mut file = File::open(path)?;
    let before = file.metadata()?;
    if before.len() >= crate::MMAP_STRATEGY_THRESHOLD_BYTES {
        return Ok(metadata_fingerprint(&before));
    }
    let digest = digest_open_file(&mut file)?;
    let after = file.metadata()?;
    if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
        return Err(io::Error::other("file changed while fingerprinting"));
    }
    let mut fingerprint = metadata_fingerprint(&after);
    fingerprint.last_write_time = mix_mutation_stamp(fingerprint.last_write_time, digest);
    Ok(fingerprint)
}

/// Returns the raw physical identity of an open file without hashing its contents.
pub(crate) fn fingerprint_of_file(file: &File) -> io::Result<FileFingerprint> {
    Ok(metadata_fingerprint(&file.metadata()?))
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

/// Replaces an existing target with a sibling file on non-Windows builds.
///
/// Renaming publishes a new identity, so other hard links keep the old inode.
pub(crate) fn replace_file(target: &Path, replacement: &Path) -> io::Result<()> {
    fs::rename(replacement, target)
}

/// Moves a sibling file into a path that does not yet exist.
pub(crate) fn move_new_file(target: &Path, replacement: &Path) -> io::Result<()> {
    fs::hard_link(replacement, target)?;
    let _ = fs::remove_file(replacement);
    Ok(())
}
