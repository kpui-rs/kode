// @author kongweiguang

//! Repository-backed content loading for all four `DiffCompareMode` variants.

use std::ffi::OsString;

use kode_buffer::DocumentRevision;

use super::{DiffCompareMode, DiffDocument, DiffEngineError, DiffWhitespacePolicy};
use crate::RepositoryRevision;
use crate::git::{GitCliRepo, GitError, GitObjectId};

/// Computes a diff document directly from a real `GitCliRepo` for any supported comparison mode.
pub fn compute_repo_diff_document(
    repo: &GitCliRepo,
    snapshot_id: u64,
    relative_path: &str,
    mode: DiffCompareMode,
    whitespace_policy: DiffWhitespacePolicy,
    repository_revision: RepositoryRevision,
    document_revision: DocumentRevision,
) -> Result<DiffDocument, DiffEngineError> {
    let normalized = normalize_rel_path(relative_path)?;
    let (old_text, new_text) = match &mode {
        DiffCompareMode::IndexVsWorktree => (
            read_optional_git_text(repo, &format!(":{normalized}"))?,
            read_optional_worktree_text(repo, &normalized)?,
        ),
        DiffCompareMode::HeadVsIndex => (
            read_optional_git_text(repo, &format!("HEAD:{normalized}"))?,
            read_optional_git_text(repo, &format!(":{normalized}"))?,
        ),
        DiffCompareMode::HeadVsWorktree => (
            read_optional_git_text(repo, &format!("HEAD:{normalized}"))?,
            read_optional_worktree_text(repo, &normalized)?,
        ),
        DiffCompareMode::CommitVsParent { commit, parent } => (
            read_commit_file_text(repo, parent.as_ref(), &normalized)?,
            read_commit_file_text(repo, Some(commit), &normalized)?,
        ),
    };
    let mut doc = DiffDocument::compute(
        snapshot_id,
        normalized,
        mode,
        &old_text,
        &new_text,
        repository_revision,
        document_revision,
    )?;
    doc.set_whitespace_policy(whitespace_policy);
    Ok(doc)
}

fn read_commit_file_text(
    repo: &GitCliRepo,
    commit: Option<&GitObjectId>,
    normalized_path: &str,
) -> Result<String, DiffEngineError> {
    let Some(oid) = commit else {
        return Ok(String::new());
    };
    read_optional_git_text(repo, &format!("{}:{normalized_path}", oid.as_str()))
}

fn read_optional_git_text(repo: &GitCliRepo, spec: &str) -> Result<String, DiffEngineError> {
    let args = [OsString::from("show"), OsString::from(spec)];
    let output = repo.run_readonly_output(&args, "git show")?;
    if !output.status.success() {
        return Ok(String::new());
    }
    Ok(decode_lossy_binary_safe(output.stdout))
}

fn read_optional_worktree_text(
    repo: &GitCliRepo,
    normalized_path: &str,
) -> Result<String, DiffEngineError> {
    let full = repo.worktree_dir().join(normalized_path);
    match std::fs::read(&full) {
        Ok(bytes) => Ok(decode_lossy_binary_safe(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(DiffEngineError::Git(GitError::Io {
            operation: "read worktree diff file",
            path: full,
            message: error.to_string(),
        })),
    }
}

/// Preserves NUL bytes for binary detection while decoding non-UTF-8 bytes safely.
fn decode_lossy_binary_safe(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            let raw = error.into_bytes();
            if raw.contains(&0) {
                String::from("\0")
            } else {
                String::from_utf8_lossy(&raw).into_owned()
            }
        }
    }
}

fn normalize_rel_path(path: &str) -> Result<String, DiffEngineError> {
    let normalized = path.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.split('/').any(|seg| seg == "..") {
        return Err(DiffEngineError::Git(GitError::InvalidPath));
    }
    Ok(trimmed.to_owned())
}
