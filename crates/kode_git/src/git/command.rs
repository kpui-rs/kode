// @author kongweiguang

//! Git subprocess execution with literal pathspecs and byte-preserving output handling.

use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};

use super::error::GitError;
use super::identity::{GitObjectId, ObjectFormat};

/// Runs Git with repository-local discovery and literal pathspec interpretation enforced.
pub(super) fn run(
    directory: &Path,
    arguments: &[OsString],
    index_file: Option<&Path>,
    input: Option<&[u8]>,
    command_name: &'static str,
) -> Result<Output, GitError> {
    let mut command = Command::new("git");
    command
        .current_dir(directory)
        .args(arguments)
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(index_file) = index_file {
        command.env("GIT_INDEX_FILE", index_file);
    }
    let mut child = command.spawn().map_err(|error| GitError::GitUnavailable {
        message: error.to_string(),
    })?;
    if let Some(input) = input {
        let Some(mut stdin) = child.stdin.take() else {
            return Err(GitError::InvalidGitOutput {
                command: command_name,
            });
        };
        stdin.write_all(input).map_err(|error| GitError::Io {
            operation: "write Git stdin",
            path: directory.to_path_buf(),
            message: error.to_string(),
        })?;
    }
    child.wait_with_output().map_err(|error| GitError::Io {
        operation: "wait for Git",
        path: directory.to_path_buf(),
        message: error.to_string(),
    })
}

/// Runs a Git command and converts a nonzero exit into a structured error.
pub(super) fn checked(
    directory: &Path,
    arguments: &[OsString],
    index_file: Option<&Path>,
    input: Option<&[u8]>,
    command_name: &'static str,
) -> Result<Vec<u8>, GitError> {
    let output = run(directory, arguments, index_file, input, command_name)?;
    if !output.status.success() {
        return Err(command_error(command_name, &output));
    }
    Ok(output.stdout)
}

/// Converts failed Git process output into a structured error without parsing human text.
pub(super) fn command_error(command: &'static str, output: &Output) -> GitError {
    GitError::CommandFailed {
        command,
        status: output.status.code(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// Builds a checked command argument vector from static strings.
pub(super) fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

/// Parses a single Git line while removing exactly its protocol newline, not path whitespace.
pub(super) fn single_line(output: &[u8], command_name: &'static str) -> Result<String, GitError> {
    let Some(value) = output.strip_suffix(b"\n") else {
        return Err(GitError::InvalidGitOutput {
            command: command_name,
        });
    };
    String::from_utf8(value.to_vec()).map_err(|_| GitError::InvalidGitOutput {
        command: command_name,
    })
}

/// Hashes arbitrary bytes using Git's active object format without interpreting their contents.
pub(super) fn hash_bytes(
    directory: &Path,
    bytes: &[u8],
    format: ObjectFormat,
) -> Result<GitObjectId, GitError> {
    let output = checked(
        directory,
        &args(&["hash-object", "--stdin", "--no-filters"]),
        None,
        Some(bytes),
        "hash-object",
    )?;
    GitObjectId::parse(single_line(&output, "hash-object")?, format)
}

/// Converts a worktree-relative path to Git's slash-separated byte path representation.
pub(super) fn normalize_repo_path(path: &Path) -> Result<String, GitError> {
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

/// Appends a suffix to a filesystem path without converting its platform encoding.
pub(super) fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(OsStr::new(suffix));
    PathBuf::from(value)
}

/// Removes one Git protocol newline while preserving any newline inside the path itself.
pub(super) fn output_path(
    output: &[u8],
    command_name: &'static str,
    base: &Path,
) -> Result<PathBuf, GitError> {
    let value = single_line(output, command_name)?;
    let path = PathBuf::from(value);
    let resolved = if path.is_absolute() {
        path
    } else {
        base.join(path)
    };
    Ok(resolved)
}

/// Reads a file only when present, preserving the distinction between missing and empty files.
pub(super) fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, GitError> {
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
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(GitError::Io {
            operation: "read",
            path: path.to_path_buf(),
            message: error.to_string(),
        }),
    }
}
