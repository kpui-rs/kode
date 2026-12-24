// @author kongweiguang

//! Revision-checked, identity-verified `Stage Hunk` and `Revert Hunk` execution against `GitCliRepo`.

use std::fs::{File, Permissions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use kode_buffer::DocumentRevision;
use kode_buffer::buffer::file_ownership::{
    FileFingerprint, create_exclusive_owned_file, open_for_verified_read,
    physical_identity_of_file, same_physical_identity, sync_parent_dir,
};
#[cfg(windows)]
use kode_buffer::buffer::file_ownership::{
    delete_owned_handle, open_for_owned_delete, rename_owned_handle,
};
use kode_git::{DiffCompareMode, DiffDocument, DiffEngineError, DiffHunk, GitCliRepo, revert_hunk};

use super::super::KodeWorkbench;

impl KodeWorkbench {
    /// Refuses worktree hunk revert when a matching open editor tab has unsaved edits.
    pub(crate) fn revert_active_diff_hunk(&mut self) -> Result<(), String> {
        if let Some((rel_path, DiffCompareMode::IndexVsWorktree)) =
            self.git_log.active_diff_target()
        {
            self.ensure_no_dirty_tab_for_path(&rel_path)?;
        }
        self.git_log.revert_active_hunk()?;
        self.refresh_git_state();
        Ok(())
    }

    fn ensure_no_dirty_tab_for_path(&self, rel_path: &str) -> Result<(), String> {
        let normalized_target = normalize_worktree_path(rel_path)?;
        let target_full = self.root.join(&normalized_target);
        let target_canon = std::fs::canonicalize(&target_full).ok();
        let target_id =
            kode_buffer::buffer::file_ownership::physical_identity_of_path(&target_full)
                .ok()
                .filter(is_valid_identity);

        for entry in self.registry.documents() {
            if !entry.buffer().is_dirty() {
                continue;
            }
            let display = entry
                .display_path()
                .replace('\\', "/")
                .trim_start_matches("./")
                .to_owned();
            let display_match = if cfg!(windows) {
                display.eq_ignore_ascii_case(&normalized_target)
            } else {
                display == normalized_target
            };
            let backing_match = entry.buffer().metadata().path().is_some_and(|tab_path| {
                let canon_match = target_canon
                    .as_ref()
                    .and_then(|expected| {
                        std::fs::canonicalize(tab_path)
                            .ok()
                            .map(|actual| actual == *expected)
                    })
                    .unwrap_or(false);
                if canon_match {
                    return true;
                }
                if let Some(expected_id) = target_id.as_ref()
                    && let Ok(actual_id) =
                        kode_buffer::buffer::file_ownership::physical_identity_of_path(tab_path)
                {
                    return same_physical_identity(&actual_id, expected_id);
                }
                false
            });
            if display_match || backing_match {
                return Err(format!(
                    "cannot revert worktree hunk: '{normalized_target}' has unsaved changes in an open editor tab"
                ));
            }
        }
        Ok(())
    }
}

/// Observed physical identity, exact raw bytes, and permissions captured prior to hunk revert.
#[derive(Debug)]
struct WorktreeSnapshot {
    observed: Option<ObservedFile>,
}

#[derive(Debug)]
struct ObservedFile {
    identity: FileFingerprint,
    bytes: Vec<u8>,
    permissions: Permissions,
}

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
        DiffCompareMode::IndexVsWorktree => {
            revert_worktree_hunk_with_hook(repo, doc, active_hunk_index, || {})
        }
        DiffCompareMode::HeadVsIndex => unstage_index_hunk(repo, doc, active_hunk_index),
        other => Err(DiffEngineError::RevertForbiddenForMode {
            mode: other.label().to_owned(),
        }
        .to_string()),
    }
}

/// Executes a concurrent-safe worktree hunk revert with a hook between snapshot capture and publish.
pub(super) fn revert_worktree_hunk_with_hook(
    repo: &GitCliRepo,
    doc: &DiffDocument,
    active_hunk_index: usize,
    before_publish: impl FnOnce(),
) -> Result<(), String> {
    let expected_hunk = doc
        .exact_snapshot()
        .hunks()
        .get(active_hunk_index)
        .ok_or_else(|| "no active hunk to revert".to_owned())?;
    let path = normalize_worktree_path(doc.path())?;
    let target = repo.worktree_dir().join(&path);
    let (snapshot, worktree_text) = capture_worktree_snapshot(&target)?;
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
    before_publish();
    publish_worktree_atomic(&target, &snapshot, restored.as_bytes(), remove_if_empty)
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

fn is_valid_identity(identity: &FileFingerprint) -> bool {
    identity.volume_serial != 0 || identity.file_index != 0
}

fn read_handle_exact_with_identity(
    file: &mut File,
) -> Result<(FileFingerprint, Vec<u8>, Permissions), String> {
    let before = physical_identity_of_file(file)
        .map_err(|error| format!("failed to capture worktree file identity: {error}"))?;
    if !is_valid_identity(&before) {
        return Err("filesystem did not report a stable physical file identity".to_owned());
    }
    let permissions = file
        .metadata()
        .map_err(|error| format!("failed to read worktree file metadata: {error}"))?
        .permissions();
    file.seek(SeekFrom::Start(0))
        .map_err(|error| format!("failed to seek worktree file: {error}"))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| format!("failed to read worktree file: {error}"))?;
    let after = physical_identity_of_file(file)
        .map_err(|error| format!("failed to re-verify worktree file identity: {error}"))?;
    if !same_physical_identity(&after, &before) {
        return Err("worktree file identity changed while reading; refresh and retry".to_owned());
    }
    Ok((before, bytes, permissions))
}

fn decode_exact_text(bytes: &[u8]) -> Result<String, String> {
    if bytes.contains(&0) {
        return Err(
            "binary file cannot be staged or reverted via text hunk transactions".to_owned(),
        );
    }
    std::str::from_utf8(bytes)
        .map(ToOwned::to_owned)
        .map_err(|_| "non-UTF-8 file cannot be patched via text hunk transactions".to_owned())
}

fn read_worktree_text_exact(repo: &GitCliRepo, rel_path: &str) -> Result<String, String> {
    let full = repo.worktree_dir().join(rel_path);
    match open_for_verified_read(&full) {
        Ok(mut file) => {
            let (_id, bytes, _perms) = read_handle_exact_with_identity(&mut file)?;
            decode_exact_text(&bytes)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("failed to read worktree file: {error}")),
    }
}

fn capture_worktree_snapshot(target: &Path) -> Result<(WorktreeSnapshot, String), String> {
    match open_for_verified_read(target) {
        Ok(mut file) => {
            let (identity, bytes, permissions) = read_handle_exact_with_identity(&mut file)?;
            let text = decode_exact_text(&bytes)?;
            Ok((
                WorktreeSnapshot {
                    observed: Some(ObservedFile {
                        identity,
                        bytes,
                        permissions,
                    }),
                },
                text,
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok((WorktreeSnapshot { observed: None }, String::new()))
        }
        Err(error) => Err(format!("failed to read worktree file: {error}")),
    }
}

fn verify_snapshot_unchanged(target: &Path, snapshot: &WorktreeSnapshot) -> Result<(), String> {
    let Some(expected) = snapshot.observed.as_ref() else {
        return match std::fs::symlink_metadata(target) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Ok(_) => Err("worktree file was created concurrently; refresh and retry".to_owned()),
            Err(error) => Err(format!("failed to inspect worktree file: {error}")),
        };
    };
    let mut file = match open_for_verified_read(target) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("worktree file was deleted concurrently; refresh and retry".to_owned());
        }
        Err(error) => return Err(format!("failed to re-open worktree file: {error}")),
    };
    let (actual_id, actual_bytes, _perms) = read_handle_exact_with_identity(&mut file)?;
    if !same_physical_identity(&actual_id, &expected.identity) {
        return Err("worktree file identity changed concurrently; refresh and retry".to_owned());
    }
    if actual_bytes != expected.bytes {
        return Err("worktree file was modified concurrently; refresh and retry".to_owned());
    }
    Ok(())
}

fn publish_worktree_atomic(
    target: &Path,
    snapshot: &WorktreeSnapshot,
    bytes: &[u8],
    remove_if_empty: bool,
) -> Result<(), String> {
    if remove_if_empty {
        return remove_worktree_verified(target, snapshot);
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("failed to create parent directory: {error}"))?;
    }
    let tmp_path = temp_sibling_path(target);
    let mut tmp_file = create_exclusive_owned_file(&tmp_path)
        .map_err(|error| format!("failed to create temporary revert file: {error}"))?;
    let write_res = (|| -> Result<(), String> {
        tmp_file
            .write_all(bytes)
            .map_err(|error| format!("failed to write temporary revert file: {error}"))?;
        if let Some(expected) = snapshot.observed.as_ref() {
            tmp_file
                .set_permissions(expected.permissions.clone())
                .map_err(|error| format!("failed to preserve file permissions: {error}"))?;
        }
        tmp_file
            .sync_all()
            .map_err(|error| format!("failed to sync temporary revert file: {error}"))?;
        Ok(())
    })();
    if let Err(error) = write_res {
        drop(tmp_file);
        let _ = std::fs::remove_file(&tmp_path);
        return Err(error);
    }

    if let Err(error) = verify_snapshot_unchanged(target, snapshot) {
        drop(tmp_file);
        let _ = std::fs::remove_file(&tmp_path);
        return Err(error);
    }

    #[cfg(windows)]
    let publish_res = rename_owned_handle(&tmp_file, target, true);
    #[cfg(not(windows))]
    let publish_res = {
        drop(tmp_file);
        std::fs::rename(&tmp_path, target)
    };
    if let Err(error) = publish_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("failed to replace worktree file: {error}"));
    }
    let _ = sync_parent_dir(target);
    Ok(())
}

fn remove_worktree_verified(target: &Path, snapshot: &WorktreeSnapshot) -> Result<(), String> {
    let Some(expected) = snapshot.observed.as_ref() else {
        return Ok(());
    };
    #[cfg(windows)]
    {
        let mut file = match open_for_owned_delete(target) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err("worktree file was deleted concurrently; refresh and retry".to_owned());
            }
            Err(error) => return Err(format!("failed to open worktree file for removal: {error}")),
        };
        let (actual_id, actual_bytes, _perms) = read_handle_exact_with_identity(&mut file)?;
        if !same_physical_identity(&actual_id, &expected.identity) {
            return Err(
                "worktree file identity changed concurrently; refresh and retry".to_owned(),
            );
        }
        if actual_bytes != expected.bytes {
            return Err("worktree file was modified concurrently; refresh and retry".to_owned());
        }
        delete_owned_handle(&file)
            .map_err(|error| format!("failed to remove reverted file: {error}"))?;
        let _ = sync_parent_dir(target);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        verify_snapshot_unchanged(target, snapshot)?;
        let _ = expected;
        match std::fs::remove_file(target) {
            Ok(()) => {
                let _ = sync_parent_dir(target);
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("failed to remove reverted file: {error}")),
        }
    }
}

fn temp_sibling_path(target: &Path) -> PathBuf {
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
