// @author kongweiguang

//! Safe Win32 path and file-identity conversions.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION;

use crate::buffer::mmap_paged::FileFingerprint;

/// Converts a Win32 file information record into a stable fingerprint.
pub(super) fn fingerprint_from_info(
    info: &BY_HANDLE_FILE_INFORMATION,
    file_size: u64,
) -> FileFingerprint {
    FileFingerprint {
        volume_serial: u64::from(info.dwVolumeSerialNumber),
        file_index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        file_size,
        last_write_time: (u64::from(info.ftLastWriteTime.dwHighDateTime) << 32)
            | u64::from(info.ftLastWriteTime.dwLowDateTime),
    }
}

/// Encodes a path as the NUL-terminated UTF-16 expected by Win32.
pub(super) fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
