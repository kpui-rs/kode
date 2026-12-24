// @author kongweiguang
#![deny(unsafe_code)]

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

/// Returns whether two handle queries observed the same size and write timestamp.
pub(super) fn same_mutation(
    left: &BY_HANDLE_FILE_INFORMATION,
    right: &BY_HANDLE_FILE_INFORMATION,
) -> bool {
    left.nFileSizeHigh == right.nFileSizeHigh
        && left.nFileSizeLow == right.nFileSizeLow
        && left.ftLastWriteTime.dwHighDateTime == right.ftLastWriteTime.dwHighDateTime
        && left.ftLastWriteTime.dwLowDateTime == right.ftLastWriteTime.dwLowDateTime
}
