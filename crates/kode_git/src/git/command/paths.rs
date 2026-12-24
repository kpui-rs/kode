// @author kongweiguang

//! Repository-local Git environment isolation, path normalization, and Windows boundary checks.

use std::ffi::{OsStr, OsString};
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use super::super::error::GitError;

/// Repository-local and pathspec Git environment variables cleared before explicit overrides.
const LOCAL_GIT_ENV_VARS: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GLOB_PATHSPECS",
    "GIT_GRAFT_FILE",
    "GIT_ICASE_PATHSPECS",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_LITERAL_PATHSPECS",
    "GIT_NAMESPACE",
    "GIT_NOGLOB_PATHSPECS",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_SUPER_PREFIX",
    "GIT_WORK_TREE",
];

/// Clears inherited repository-local, inline config-injection, and pathspec Git variables.
///
/// `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`, and `GIT_CONFIG_NOSYSTEM` are intentionally
/// preserved so user and system Git configuration (identity, filters, credentials) stays intact.
pub(in crate::git) fn clear_inherited_git_env(command: &mut Command) {
    for name in LOCAL_GIT_ENV_VARS {
        command.env_remove(name);
    }
    let mut dynamic_keys = Vec::new();
    for (key, _) in std::env::vars_os() {
        if key.to_str().is_some_and(is_dynamic_local_git_var) {
            dynamic_keys.push(key);
        }
    }
    for (key, value) in command.get_envs() {
        if value.is_some() && key.to_str().is_some_and(is_dynamic_local_git_var) {
            dynamic_keys.push(key.to_os_string());
        }
    }
    for key in dynamic_keys {
        command.env_remove(key);
    }
}

/// Matches dynamic `GIT_*_PATHSPECS` and `GIT_CONFIG_{KEY,VALUE}_*` environment variables.
fn is_dynamic_local_git_var(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    (upper.starts_with("GIT_") && upper.ends_with("_PATHSPECS"))
        || upper.starts_with("GIT_CONFIG_KEY_")
        || upper.starts_with("GIT_CONFIG_VALUE_")
}

/// Converts a canonical native path to a Git-subprocess-compatible path only at the CLI boundary.
///
/// On Windows, Git for Windows misparses `\\?\` verbatim prefixes in `GIT_INDEX_FILE` and
/// worktree paths. Stripping is allowed only when it cannot change filesystem semantics or
/// exceed the legacy `MAX_PATH` limit.
pub(in crate::git) fn git_compatible_path(path: &Path) -> Result<OsString, GitError> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;

        let Some(text) = path.to_str() else {
            let mut units = path.as_os_str().encode_wide();
            let prefix: Vec<u16> = units.by_ref().take(4).collect();
            if prefix == [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16] {
                return Err(GitError::InvalidPath);
            }
            return Ok(path.as_os_str().to_os_string());
        };
        let stripped = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = text.strip_prefix(r"\\?\") {
            let bytes = rest.as_bytes();
            if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                rest.to_owned()
            } else {
                return Err(GitError::InvalidPath);
            }
        } else {
            return Ok(path.as_os_str().to_os_string());
        };
        if !is_safe_stripped_windows_path(&stripped) {
            return Err(GitError::InvalidPath);
        }
        Ok(OsString::from(stripped))
    }
    #[cfg(not(windows))]
    {
        Ok(path.as_os_str().to_os_string())
    }
}

/// Verifies that removing a Windows verbatim prefix preserves path identity and length limits.
#[cfg(windows)]
fn is_safe_stripped_windows_path(stripped: &str) -> bool {
    if stripped.encode_utf16().count() >= 260 {
        return false;
    }
    for component in Path::new(stripped).components() {
        if let Component::Normal(piece) = component {
            let Some(text) = piece.to_str() else {
                return false;
            };
            if text.is_empty() || text.ends_with('.') || text.ends_with(' ') {
                return false;
            }
            let stem = text.split('.').next().unwrap_or(text);
            if is_reserved_dos_device_name(stem) {
                return false;
            }
        }
    }
    true
}

/// Reports whether a path component stem names a reserved Windows DOS device.
#[cfg(windows)]
fn is_reserved_dos_device_name(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Converts a worktree-relative path to Git's slash-separated UTF-8 path representation.
pub(in crate::git) fn normalize_repo_path(path: &Path) -> Result<String, GitError> {
    if path.as_os_str().is_empty() || path.is_absolute() {
        return Err(GitError::InvalidPath);
    }
    let mut pieces = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(piece) => {
                let Some(piece) = piece.to_str() else {
                    return Err(GitError::InvalidPath);
                };
                if piece.is_empty() || piece.contains('\0') {
                    return Err(GitError::InvalidPath);
                }
                pieces.push(piece);
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(GitError::InvalidPath);
            }
        }
    }
    if pieces.is_empty() {
        return Err(GitError::InvalidPath);
    }
    Ok(pieces.join("/"))
}

/// Converts a worktree-relative path to Git's slash-separated representation preserving raw bytes.
pub(in crate::git) fn normalize_repo_path_os(path: &Path) -> Result<OsString, GitError> {
    if path.as_os_str().is_empty() || path.is_absolute() {
        return Err(GitError::InvalidPath);
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};

        let mut joined = Vec::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                Component::Normal(piece) => {
                    let bytes = piece.as_bytes();
                    if bytes.is_empty() || bytes.contains(&0) {
                        return Err(GitError::InvalidPath);
                    }
                    if !joined.is_empty() {
                        joined.push(b'/');
                    }
                    joined.extend_from_slice(bytes);
                }
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(GitError::InvalidPath);
                }
            }
        }
        if joined.is_empty() {
            return Err(GitError::InvalidPath);
        }
        Ok(OsString::from_vec(joined))
    }
    #[cfg(not(unix))]
    {
        normalize_repo_path(path).map(OsString::from)
    }
}

/// Appends a suffix to a filesystem path without converting its platform encoding.
pub(in crate::git) fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(OsStr::new(suffix));
    PathBuf::from(value)
}

/// Removes one Git protocol newline while preserving raw platform path bytes.
pub(in crate::git) fn output_path(
    output: &[u8],
    command_name: &'static str,
    base: &Path,
) -> Result<PathBuf, GitError> {
    let Some(value) = output.strip_suffix(b"\n") else {
        return Err(GitError::InvalidGitOutput {
            command: command_name,
        });
    };
    #[cfg(unix)]
    let path = {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(OsStr::from_bytes(value))
    };
    #[cfg(not(unix))]
    let path = {
        let text = String::from_utf8(value.to_vec()).map_err(|_| GitError::InvalidGitOutput {
            command: command_name,
        })?;
        PathBuf::from(text)
    };
    let resolved = if path.is_absolute() {
        path
    } else {
        base.join(path)
    };
    Ok(resolved)
}

/// Reads a file only when present, preserving the distinction between missing and empty files.
pub(in crate::git) fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, GitError> {
    match std::fs::File::open(path) {
        Ok(mut file) => {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).map_err(|error| GitError::Io {
                operation: "read",
                path: path.to_path_buf(),
                message: error.to_string(),
            })?;
            Ok(Some(bytes))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(GitError::Io {
            operation: "read",
            path: path.to_path_buf(),
            message: error.to_string(),
        }),
    }
}
