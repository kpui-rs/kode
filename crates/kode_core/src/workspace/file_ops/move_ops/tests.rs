// @author kongweiguang

//! Platform-native cross-volume error classification tests.

use std::io;
use std::path::Path;

use super::is_cross_volume;
use crate::workspace::{FileOpError, FileOperation};

/// Wraps a raw OS error in the same typed boundary used by native rename.
fn rename_error(code: i32) -> FileOpError {
    FileOpError::io(
        FileOperation::Rename,
        Path::new("source"),
        io::Error::from_raw_os_error(code),
    )
}

/// Verifies Windows `ERROR_NOT_SAME_DEVICE` without conflating Unix `EXDEV`.
#[cfg(windows)]
#[test]
fn windows_not_same_device_17_is_cross_volume() {
    assert!(is_cross_volume(&rename_error(17)));
    assert!(!is_cross_volume(&rename_error(18)));
}

/// Verifies Unix `EXDEV` without conflating Unix `EEXIST`.
#[cfg(unix)]
#[test]
fn unix_exdev_18_is_cross_volume() {
    assert!(is_cross_volume(&rename_error(18)));
    assert!(!is_cross_volume(&rename_error(17)));
}
