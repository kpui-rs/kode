// @author kongweiguang

//! Portable workspace-relative path validation and F2 selection geometry.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf, Prefix};

/// Reason a workspace-relative path was rejected before touching the filesystem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PathValidationReason {
    /// The input was empty where a child path was required.
    Empty,
    /// The path was absolute or rooted.
    Absolute,
    /// The path used a UNC or device prefix.
    Unc,
    /// The path used a drive-relative form such as `C:foo`.
    DriveRelative,
    /// The path contained parent traversal.
    ParentTraversal,
    /// A Windows-incompatible component ended in a dot or space.
    TrailingDotOrSpace,
    /// A component used a reserved Windows device name.
    ReservedDeviceName,
    /// A component contained an NTFS alternate-data-stream separator.
    AlternateDataStream,
    /// A component contained NUL or another unrepresentable form.
    InvalidComponent,
    /// An existing parent was a symbolic link and could redirect the operation.
    SymlinkAncestor,
}

/// Path and structured reason returned by the validation boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathValidationError {
    path: PathBuf,
    reason: PathValidationReason,
}

impl PathValidationError {
    /// Creates a structured validation failure.
    #[must_use]
    pub(crate) fn new(path: &Path, reason: PathValidationReason) -> Self {
        Self {
            path: path.to_path_buf(),
            reason,
        }
    }

    /// Returns the rejected native path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the machine-readable rejection reason.
    #[must_use]
    pub const fn reason(&self) -> PathValidationReason {
        self.reason
    }
}

impl std::fmt::Display for PathValidationError {
    /// Formats the rejected path using a display-only lossy representation.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "invalid workspace path '{}': {:?}",
            self.path.to_string_lossy(),
            self.reason
        )
    }
}

impl std::error::Error for PathValidationError {}

/// Validates and lexically normalizes a native workspace-relative child path.
pub fn validate_relative_path(path: &Path) -> Result<PathBuf, PathValidationError> {
    validate_path(path, false)
}

/// Validates a path while optionally permitting the workspace root itself.
pub(crate) fn validate_path(
    path: &Path,
    allow_empty: bool,
) -> Result<PathBuf, PathValidationError> {
    if path.as_os_str().is_empty() {
        return if allow_empty {
            Ok(PathBuf::new())
        } else {
            Err(PathValidationError::new(path, PathValidationReason::Empty))
        };
    }
    if has_unc_prefix(path) {
        return Err(PathValidationError::new(path, PathValidationReason::Unc));
    }
    if path.is_absolute() {
        return Err(PathValidationError::new(
            path,
            PathValidationReason::Absolute,
        ));
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => {
                let reason = match prefix.kind() {
                    Prefix::Disk(_) | Prefix::VerbatimDisk(_) => {
                        PathValidationReason::DriveRelative
                    }
                    _ => PathValidationReason::Unc,
                };
                return Err(PathValidationError::new(path, reason));
            }
            Component::RootDir => {
                return Err(PathValidationError::new(
                    path,
                    PathValidationReason::Absolute,
                ));
            }
            Component::ParentDir => {
                return Err(PathValidationError::new(
                    path,
                    PathValidationReason::ParentTraversal,
                ));
            }
            Component::CurDir => {}
            Component::Normal(part) => {
                validate_component(path, part)?;
                normalized.push(part);
            }
        }
    }
    if normalized.as_os_str().is_empty() && !allow_empty {
        return Err(PathValidationError::new(path, PathValidationReason::Empty));
    }
    Ok(normalized)
}

/// Computes UTF-8 byte selection offsets for the first and second F2 presses.
#[must_use]
pub fn rename_stem_selection(name: &str, select_all: bool) -> (usize, usize) {
    if select_all {
        return (0, name.len());
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => (0, dot),
        Some(_) if name.len() > 1 => (1, name.len()),
        _ => (0, name.len()),
    }
}

/// Rejects portable-dangerous ASCII forms without converting native names to UTF-8.
fn validate_component(path: &Path, component: &OsStr) -> Result<(), PathValidationError> {
    let bytes = component.as_encoded_bytes();
    if bytes.contains(&0) {
        return Err(PathValidationError::new(
            path,
            PathValidationReason::InvalidComponent,
        ));
    }
    if bytes
        .last()
        .is_some_and(|byte| matches!(*byte, b'.' | b' '))
    {
        return Err(PathValidationError::new(
            path,
            PathValidationReason::TrailingDotOrSpace,
        ));
    }
    if is_drive_relative(component) {
        return Err(PathValidationError::new(
            path,
            PathValidationReason::DriveRelative,
        ));
    }
    if bytes.contains(&b':') {
        return Err(PathValidationError::new(
            path,
            PathValidationReason::AlternateDataStream,
        ));
    }
    if is_reserved_device_name(bytes) {
        return Err(PathValidationError::new(
            path,
            PathValidationReason::ReservedDeviceName,
        ));
    }
    Ok(())
}

/// Detects UNC and device prefixes even when Unix would treat backslashes as ordinary bytes.
fn has_unc_prefix(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.starts_with(b"\\\\") || bytes.starts_with(b"//")
}

/// Detects drive-relative input on hosts whose native `Component` parser is Unix.
fn is_drive_relative(component: &OsStr) -> bool {
    let bytes = component.as_encoded_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Matches Windows device names case-insensitively, including names with extensions.
fn is_reserved_device_name(bytes: &[u8]) -> bool {
    let end = bytes
        .iter()
        .position(|byte| *byte == b'.')
        .unwrap_or(bytes.len());
    let base = &bytes[..end];
    const RESERVED: &[&[u8]] = &[
        b"CON",
        b"PRN",
        b"AUX",
        b"NUL",
        b"CONIN$",
        b"CONOUT$",
        b"COM1",
        b"COM2",
        b"COM3",
        b"COM4",
        b"COM5",
        b"COM6",
        b"COM7",
        b"COM8",
        b"COM9",
        b"LPT1",
        b"LPT2",
        b"LPT3",
        b"LPT4",
        b"LPT5",
        b"LPT6",
        b"LPT7",
        b"LPT8",
        b"LPT9",
        b"COM\xc2\xb9",
        b"COM\xc2\xb2",
        b"COM\xc2\xb3",
        b"LPT\xc2\xb9",
        b"LPT\xc2\xb2",
        b"LPT\xc2\xb3",
    ];
    RESERVED
        .iter()
        .any(|reserved| base.eq_ignore_ascii_case(reserved))
}
