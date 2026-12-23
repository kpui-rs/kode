// @author kongweiguang

//! NUL-delimited Git CLI views of index entries and `HEAD` tree entries.

use std::ffi::OsString;
use std::path::Path;

use super::command::{args, checked};
use super::error::GitError;
use super::identity::{GitFileMode, GitObjectId, ObjectFormat};

/// One staged path entry decoded from `git ls-files --stage -z` output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct IndexEntry {
    pub(super) path: Vec<u8>,
    pub(super) mode: u32,
    pub(super) object_id: GitObjectId,
    pub(super) stage: u8,
}

/// One `HEAD` tree entry decoded from `git ls-tree -z` output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HeadEntry {
    pub(super) mode: GitFileMode,
    pub(super) object_id: GitObjectId,
}

/// Reads all staged entries through Git, leaving index encoding to the Git executable.
pub(super) fn read_index_entries(
    directory: &Path,
    index_file: Option<&Path>,
    format: ObjectFormat,
) -> Result<Vec<IndexEntry>, GitError> {
    let output = checked(
        directory,
        &args(&["ls-files", "--stage", "-z", "--"]),
        index_file,
        None,
        "ls-files --stage",
    )?;
    parse_index_records(&output, format)
}

/// Looks up one exact path in Git's staged entry stream.
pub(super) fn index_entry<'a>(entries: &'a [IndexEntry], path: &str) -> Option<&'a IndexEntry> {
    entries
        .iter()
        .find(|entry| entry.path.as_slice() == path.as_bytes() && entry.stage == 0)
}

/// Reads one `HEAD` tree entry with NUL-delimited output and a literal pathspec guard.
pub(super) fn read_head_entry(
    directory: &Path,
    head: Option<&GitObjectId>,
    path: &str,
    format: ObjectFormat,
) -> Result<Option<HeadEntry>, GitError> {
    let Some(head) = head else {
        return Ok(None);
    };
    let mut command = args(&["ls-tree", "-z", "--full-tree"]);
    command.push(OsString::from(head.as_str()));
    command.push(OsString::from("--"));
    command.push(OsString::from(path));
    let output = checked(directory, &command, None, None, "ls-tree")?;
    let Some(record) = output.strip_suffix(&[0]) else {
        if output.is_empty() {
            return Ok(None);
        }
        return Err(GitError::InvalidGitOutput { command: "ls-tree" });
    };
    let Some((metadata, record_path)) = split_once(record, b'\t') else {
        return Err(GitError::InvalidGitOutput { command: "ls-tree" });
    };
    if record_path != path.as_bytes() {
        return Err(GitError::InvalidGitOutput { command: "ls-tree" });
    }
    let mut fields = metadata.split(|byte| *byte == b' ');
    let mode = parse_octal(fields.next())?;
    let _kind = fields
        .next()
        .ok_or(GitError::InvalidGitOutput { command: "ls-tree" })?;
    let oid = parse_object_id(fields.next(), format, "ls-tree")?;
    if fields.next().is_some() {
        return Err(GitError::InvalidGitOutput { command: "ls-tree" });
    }
    let mode = GitFileMode::regular_file(mode)?;
    Ok(Some(HeadEntry {
        mode,
        object_id: oid,
    }))
}

/// Parses Git's stage records without interpreting or rewriting the binary index file.
fn parse_index_records(bytes: &[u8], format: ObjectFormat) -> Result<Vec<IndexEntry>, GitError> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let Some(records) = bytes.strip_suffix(&[0]) else {
        return Err(GitError::InvalidGitOutput {
            command: "ls-files --stage",
        });
    };
    let mut entries = Vec::new();
    for record in records.split(|byte| *byte == 0) {
        let Some((metadata, path)) = split_once(record, b'\t') else {
            return Err(GitError::InvalidGitOutput {
                command: "ls-files --stage",
            });
        };
        let mut fields = metadata.split(|byte| *byte == b' ');
        let mode = parse_octal(fields.next())?;
        let object_id = parse_object_id(fields.next(), format, "ls-files --stage")?;
        let stage = parse_decimal(fields.next())?;
        if stage > 3 || fields.next().is_some() || path.is_empty() {
            return Err(GitError::InvalidGitOutput {
                command: "ls-files --stage",
            });
        }
        entries.push(IndexEntry {
            path: path.to_vec(),
            mode,
            object_id,
            stage,
        });
    }
    Ok(entries)
}

/// Splits one record at its first metadata separator, preserving tabs and newlines in paths.
fn split_once(bytes: &[u8], separator: u8) -> Option<(&[u8], &[u8])> {
    let index = bytes.iter().position(|byte| *byte == separator)?;
    Some((&bytes[..index], &bytes[index + 1..]))
}

/// Parses an octal mode emitted by the Git index or tree listing.
fn parse_octal(value: Option<&[u8]>) -> Result<u32, GitError> {
    let value = value.ok_or(GitError::InvalidGitOutput {
        command: "Git mode",
    })?;
    let text = std::str::from_utf8(value).map_err(|_| GitError::InvalidGitOutput {
        command: "Git mode",
    })?;
    u32::from_str_radix(text, 8).map_err(|_| GitError::InvalidGitOutput {
        command: "Git mode",
    })
}

/// Parses a decimal stage number emitted by `git ls-files`.
fn parse_decimal(value: Option<&[u8]>) -> Result<u8, GitError> {
    let value = value.ok_or(GitError::InvalidGitOutput {
        command: "ls-files --stage",
    })?;
    let text = std::str::from_utf8(value).map_err(|_| GitError::InvalidGitOutput {
        command: "ls-files --stage",
    })?;
    text.parse().map_err(|_| GitError::InvalidGitOutput {
        command: "ls-files --stage",
    })
}

/// Validates an object ID against the repository's SHA-1 or SHA-256 format.
fn parse_object_id(
    value: Option<&[u8]>,
    format: ObjectFormat,
    command: &'static str,
) -> Result<GitObjectId, GitError> {
    let value = value.ok_or(GitError::InvalidGitOutput { command })?;
    let text = std::str::from_utf8(value).map_err(|_| GitError::InvalidGitOutput { command })?;
    GitObjectId::parse(text.to_owned(), format)
}
