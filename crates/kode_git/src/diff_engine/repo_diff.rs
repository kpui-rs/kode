// @author kongweiguang

//! Repository-backed content loading for all four `DiffCompareMode` variants.

use std::ffi::OsString;

use kode_buffer::DocumentRevision;

use super::{DiffCompareMode, DiffDocument, DiffEngineError, DiffWhitespacePolicy};
use crate::RepositoryRevision;
use crate::git::{GitCliRepo, GitError, GitObjectId};

/// Request parameters for computing a repository-backed diff document including optional renames.
#[derive(Clone, Debug)]
pub struct RepoDiffRequest<'a> {
    /// Snapshot identifier used to mint stable row IDs.
    pub snapshot_id: u64,
    /// Repository-relative target path (new path for rename/copy entries).
    pub relative_path: &'a str,
    /// Optional original repository-relative path for reading the parent blob on rename/copy.
    pub old_relative_path: Option<&'a str>,
    /// Comparison mode selecting both source sides and hunk mutation guards.
    pub mode: DiffCompareMode,
    /// View-only whitespace policy.
    pub whitespace_policy: DiffWhitespacePolicy,
    /// Optimistic repository revision bound to this snapshot.
    pub repository_revision: RepositoryRevision,
    /// Optimistic document revision bound to this snapshot.
    pub document_revision: DocumentRevision,
}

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
    compute_repo_diff_document_with_request(
        repo,
        RepoDiffRequest {
            snapshot_id,
            relative_path,
            old_relative_path: None,
            mode,
            whitespace_policy,
            repository_revision,
            document_revision,
        },
    )
}

/// Computes a diff document from `request`, reading the parent blob from `old_relative_path` when set.
pub fn compute_repo_diff_document_with_request(
    repo: &GitCliRepo,
    request: RepoDiffRequest<'_>,
) -> Result<DiffDocument, DiffEngineError> {
    let RepoDiffRequest {
        snapshot_id,
        relative_path,
        old_relative_path,
        mode,
        whitespace_policy,
        repository_revision,
        document_revision,
    } = request;
    let normalized = normalize_rel_path(relative_path)?;
    let normalized_old = match old_relative_path {
        Some(old) => Some(normalize_rel_path(old)?),
        None => None,
    };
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
        DiffCompareMode::Conflict => (
            read_optional_git_text(repo, &format!(":2:{normalized}"))?,
            read_optional_git_text(repo, &format!(":3:{normalized}"))?,
        ),
        DiffCompareMode::CommitVsParent { commit, parent } => {
            let parent_path = normalized_old.as_deref().unwrap_or(normalized.as_str());
            (
                read_commit_file_text(repo, parent.as_ref(), parent_path)?,
                read_commit_file_text(repo, Some(commit), &normalized)?,
            )
        }
        DiffCompareMode::RefVsWorktree { git_ref } => (
            read_optional_git_text(repo, &format!("{git_ref}:{normalized}"))?,
            read_optional_worktree_text(repo, &normalized)?,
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
    if output.status.success() {
        return Ok(decode_lossy_binary_safe(output.stdout));
    }
    if is_confirmed_absent_git_path(repo, spec) {
        return Ok(String::new());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(DiffEngineError::Git(GitError::CommandFailed {
        command: "git show",
        status: output.status.code(),
        stderr,
    }))
}

/// Returns `true` only when Git confirms the path does not exist at the target index or commit.
fn is_confirmed_absent_git_path(repo: &GitCliRepo, spec: &str) -> bool {
    let Some((rev, path)) = spec.split_once(':') else {
        return false;
    };
    if rev.is_empty() {
        let args = [
            OsString::from("ls-files"),
            OsString::from("--stage"),
            OsString::from("-z"),
            OsString::from("--"),
            OsString::from(path),
        ];
        return repo
            .run_readonly_output(&args, "git ls-files --stage")
            .ok()
            .is_some_and(|out| out.status.success() && out.stdout.is_empty());
    }
    if rev == "HEAD" && matches!(repo.head_oid(), Ok(None)) {
        return true;
    }
    let verify_args = [
        OsString::from("rev-parse"),
        OsString::from("--verify"),
        OsString::from("--quiet"),
        OsString::from(format!("{rev}^{{commit}}")),
    ];
    let commit_exists = repo
        .run_readonly_output(&verify_args, "git rev-parse --verify")
        .ok()
        .is_some_and(|out| out.status.success());
    if !commit_exists {
        return false;
    }
    let ls_tree_args = [
        OsString::from("-c"),
        OsString::from("core.quotepath=false"),
        OsString::from("ls-tree"),
        OsString::from("-z"),
        OsString::from(rev),
        OsString::from("--"),
        OsString::from(path),
    ];
    repo.run_readonly_output(&ls_tree_args, "git ls-tree")
        .ok()
        .is_some_and(|out| out.status.success() && out.stdout.is_empty())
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
