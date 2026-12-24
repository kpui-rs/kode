// @author kongweiguang

//! Safe file operations for non-Windows builds.

use std::io;
use std::path::Path;

use crate::buffer::mmap_paged::FileFingerprint;

/// Returns a portable file fingerprint using length and modification time.
pub(crate) fn fingerprint(path: &Path) -> io::Result<FileFingerprint> {
    let metadata = std::fs::metadata(path)?;
    let last_write_time = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_nanos() as u64);
    Ok(FileFingerprint {
        volume_serial: 0,
        file_index: 0,
        file_size: metadata.len(),
        last_write_time,
    })
}

/// Flushes all file data on non-Windows builds.
pub(crate) fn flush_file(file: &std::fs::File) -> io::Result<()> {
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
        std::fs::File::open(parent)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// Replaces an existing target with a sibling file on non-Windows builds.
pub(crate) fn replace_file(target: &Path, replacement: &Path) -> io::Result<()> {
    std::fs::rename(replacement, target)
}

/// Moves a sibling file into a path that does not yet exist.
pub(crate) fn move_new_file(target: &Path, replacement: &Path) -> io::Result<()> {
    std::fs::hard_link(replacement, target)?;
    let _ = std::fs::remove_file(replacement);
    Ok(())
}
