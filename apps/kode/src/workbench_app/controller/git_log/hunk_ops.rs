// @author kongweiguang

//! Revision-checked real `Stage Hunk` and `Revert Hunk` execution against `GitCliRepo`.

use std::path::PathBuf;

use kode_buffer::DocumentRevision;
use kode_git::{DiffCompareMode, DiffDocument, DiffEngineError, DiffHunk, GitCliRepo, revert_hunk};

/// Validates `IndexVsWorktree`, matches the exact active hunk, and stages it atomically.
pub(super) fn execute_stage_hunk(
    repo: &GitCliRepo,
    doc: &DiffDocument,
    active_hunk_index: usize,
) -> Result<(), String> {
    doc.mode()
        .validate_stage_allowed()
        .map_err(|error| error.to_string())?;
    let expected_hunk = doc
        .exact_snapshot()
        .hunks()
        .get(active_hunk_index)
        .ok_or_else(|| "no active hunk to stage".to_owned())?;
    let path = normalize_worktree_path(doc.path())?;
    let worktree_text = read_worktree_text_exact(repo, &path)?;
    let doc_rev = doc.exact_snapshot().document_revision();
    let live_snapshot = repo
        .diff_worktree(&path, &worktree_text, doc_rev)
        .map_err(|error| error.to_string())?;
    let live_hunk = find_matching_live_hunk(
        live_snapshot.snapshot().hunks(),
        expected_hunk,
        active_hunk_index,
    )?;
    let tx = live_snapshot
        .stage_hunk(live_hunk.header().id())
        .map_err(|error| error.to_string())?;
    tx.execute(repo, || doc_rev)
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Reverts the active hunk for `IndexVsWorktree` (worktree) or `HeadVsIndex` (unstage).
pub(super) fn execute_revert_hunk(
    repo: &GitCliRepo,
    doc: &DiffDocument,
    active_hunk_index: usize,
) -> Result<(), String> {
    match doc.mode() {
        DiffCompareMode::IndexVsWorktree => revert_worktree_hunk(repo, doc, active_hunk_index),
        DiffCompareMode::HeadVsIndex => unstage_index_hunk(repo, doc, active_hunk_index),
        other => Err(DiffEngineError::RevertForbiddenForMode {
            mode: other.label().to_owned(),
        }
        .to_string()),
    }
}

fn revert_worktree_hunk(
    repo: &GitCliRepo,
    doc: &DiffDocument,
    active_hunk_index: usize,
) -> Result<(), String> {
    let expected_hunk = doc
        .exact_snapshot()
        .hunks()
        .get(active_hunk_index)
        .ok_or_else(|| "no active hunk to revert".to_owned())?;
    let path = normalize_worktree_path(doc.path())?;
    let worktree_text = read_worktree_text_exact(repo, &path)?;
    let doc_rev = doc.exact_snapshot().document_revision();
    let live_snapshot = repo
        .diff_worktree(&path, &worktree_text, doc_rev)
        .map_err(|error| error.to_string())?;
    let live_hunk = find_matching_live_hunk(
        live_snapshot.snapshot().hunks(),
        expected_hunk,
        active_hunk_index,
    )?;
    let live_identity = live_snapshot
        .identity_for_hunk(live_hunk.header().id())
        .map_err(|error| error.to_string())?;
    let live_repo_rev = live_identity.repository_revision();
    let restored = revert_hunk(
        live_hunk,
        &worktree_text,
        live_repo_rev,
        live_repo_rev,
        doc_rev,
        doc_rev,
        false,
    )
    .map_err(|error| error.to_string())?;
    let remove_if_empty = restored.is_empty() && live_identity.staged_blob().is_none();
    write_worktree_atomic(repo, &path, restored.as_bytes(), remove_if_empty)
}

fn unstage_index_hunk(
    repo: &GitCliRepo,
    doc: &DiffDocument,
    active_hunk_index: usize,
) -> Result<(), String> {
    let expected_hunk = doc
        .exact_snapshot()
        .hunks()
        .get(active_hunk_index)
        .ok_or_else(|| "no active hunk to unstage".to_owned())?;
    let path = normalize_worktree_path(doc.path())?;
    let doc_rev: DocumentRevision = doc.exact_snapshot().document_revision();
    let live_snapshot = repo
        .diff_staged(&path, doc_rev)
        .map_err(|error| error.to_string())?;
    let live_hunk = find_matching_live_hunk(
        live_snapshot.snapshot().hunks(),
        expected_hunk,
        active_hunk_index,
    )?;
    let tx = live_snapshot
        .unstage_hunk(live_hunk.header().id())
        .map_err(|error| error.to_string())?;
    tx.execute(repo, || doc_rev)
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Rejects stale UI hunks if the live file or index diverged since the diff was opened.
fn find_matching_live_hunk<'a>(
    live_hunks: &'a [DiffHunk],
    expected: &DiffHunk,
    preferred_index: usize,
) -> Result<&'a DiffHunk, String> {
    let matches = |candidate: &DiffHunk| {
        let a = candidate.header();
        let b = expected.header();
        a.old_start() == b.old_start()
            && a.old_lines() == b.old_lines()
            && a.new_start() == b.new_start()
            && a.new_lines() == b.new_lines()
            && candidate.rows() == expected.rows()
    };
    if let Some(candidate) = live_hunks.get(preferred_index).filter(|h| matches(h)) {
        return Ok(candidate);
    }
    live_hunks
        .iter()
        .find(|h| matches(h))
        .ok_or_else(|| "active hunk is stale; refresh the diff and try again".to_owned())
}

fn normalize_worktree_path(raw: &str) -> Result<String, String> {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.split('/').any(|seg| seg == "..") {
        return Err("invalid repository-relative diff path".to_owned());
    }
    Ok(trimmed.to_owned())
}

fn read_worktree_text_exact(repo: &GitCliRepo, rel_path: &str) -> Result<String, String> {
    let full = repo.worktree_dir().join(rel_path);
    match std::fs::read(&full) {
        Ok(bytes) => {
            if bytes.contains(&0) {
                return Err(
                    "binary file cannot be staged or reverted via text hunk transactions"
                        .to_owned(),
                );
            }
            String::from_utf8(bytes).map_err(|_| {
                "non-UTF-8 file cannot be patched via text hunk transactions".to_owned()
            })
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("failed to read worktree file: {error}")),
    }
}

fn write_worktree_atomic(
    repo: &GitCliRepo,
    rel_path: &str,
    bytes: &[u8],
    remove_if_empty: bool,
) -> Result<(), String> {
    let target = repo.worktree_dir().join(rel_path);
    if remove_if_empty {
        match std::fs::remove_file(&target) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("failed to remove reverted file: {error}")),
        }
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("failed to create parent directory: {error}"))?;
    }
    let tmp_path = temp_sibling_path(&target);
    std::fs::write(&tmp_path, bytes)
        .map_err(|error| format!("failed to write temporary revert file: {error}"))?;
    if let Err(error) = std::fs::rename(&tmp_path, &target) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("failed to replace worktree file: {error}"));
    }
    Ok(())
}

fn temp_sibling_path(target: &std::path::Path) -> PathBuf {
    let name = target
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("diff_revert");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    target.with_file_name(format!(".{name}.kode-tmp-{}-{nanos}", std::process::id()))
}
