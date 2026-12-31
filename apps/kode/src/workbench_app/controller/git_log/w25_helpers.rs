// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 25 Git Log pure helpers: sentinel constants, real patch file creation,
//! `Undo Commit…` guard validation, and current branch label lookup.

use std::ffi::OsString;
use std::path::PathBuf;

use kode_core::i18n::ArgValue;
use kode_git::{GitCliRepo, GitCommandIsolation, GitOpKind, detect_repo_op_state};

use super::p9w4_helpers::REF_GROUP_COLLAPSE_BASE;
use super::virtual_row::capture_virtual_uncommitted;
use crate::workbench_app::emit::bottom::git_log::log_models::ResetMode;
use crate::workbench_app::i18n::{tr, tr_args};

/// Sentinel payload cancelling the unified Reset Current Branch modal.
pub(crate) const REF_CANCEL_RESET_MODAL_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 31;
/// Sentinel payload confirming the unified Reset Current Branch modal.
pub(crate) const REF_CONFIRM_RESET_MODAL_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 32;
/// Sentinel payload cancelling the `Edit Commit Message…` (`F2`) reword modal.
pub(crate) const REF_CANCEL_REWORD_PROMPT_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 33;
/// Sentinel payload confirming the `Edit Commit Message…` (`F2`) reword modal.
pub(crate) const REF_CONFIRM_REWORD_PROMPT_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 34;
/// Sentinel range selecting one `ResetMode` radio option (`base + mode_raw`).
pub(crate) const REF_SELECT_RESET_MODE_BASE: u64 = REF_GROUP_COLLAPSE_BASE + 35;

/// Encodes one `ResetMode` radio button payload.
pub(crate) const fn ref_select_reset_mode_payload(mode_raw: u64) -> u64 {
    REF_SELECT_RESET_MODE_BASE + mode_raw
}

/// Decodes a `ResetMode` radio button payload if inside the reserved sentinel range.
pub(crate) const fn ref_select_reset_mode_from_payload(raw: u64) -> Option<ResetMode> {
    if raw >= REF_SELECT_RESET_MODE_BASE && raw < REF_SELECT_RESET_MODE_BASE + 4 {
        ResetMode::from_raw(raw - REF_SELECT_RESET_MODE_BASE)
    } else {
        None
    }
}

/// Generates a real patch file under `<repo_root>/.kode/patches/` via `git format-patch -1`.
pub(crate) fn create_patch_file(
    repo: &GitCliRepo,
    oid: &str,
    has_parent: bool,
) -> Result<PathBuf, String> {
    let patch_dir = repo.worktree_dir().join(".kode").join("patches");
    std::fs::create_dir_all(&patch_dir).map_err(|err| {
        tr_args("git-w25-patch-failed", &[("err", ArgValue::Str(&err.to_string()))])
    })?;
    let mut args = vec![
        OsString::from("-C"),
        repo.worktree_dir().as_os_str().to_os_string(),
        OsString::from("format-patch"),
        OsString::from("-1"),
    ];
    if !has_parent {
        args.push(OsString::from("--root"));
    }
    args.push(OsString::from("-o"));
    args.push(OsString::from(".kode/patches"));
    args.push(OsString::from(oid));
    let output = GitCommandIsolation::build_command(GitOpKind::ReadOnly, repo, false, args)
        .map_err(|err| err.to_string())?
        .output()
        .map_err(|err| err.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(tr_args(
            "git-w25-patch-failed",
            &[("err", ArgValue::Str(&stderr))],
        ));
    }
    let rel_or_abs = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            tr_args(
                "git-w25-patch-failed",
                &[("err", ArgValue::Str("no patch generated"))],
            )
        })?;
    if rel_or_abs.is_absolute() {
        Ok(rel_or_abs)
    } else {
        Ok(repo.worktree_dir().join(rel_or_abs))
    }
}

/// Eligibility flags checked before undoing `HEAD` via `git reset --soft HEAD~1`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CommitUndoTarget {
    pub(crate) is_head: bool,
    pub(crate) has_parent: bool,
    pub(crate) repo_gen: u64,
}

/// Validates prerequisites before running `git reset --soft HEAD~1` for `Undo Commit…`.
pub(crate) fn validate_undo_head_commit(
    repo: &GitCliRepo,
    target: CommitUndoTarget,
) -> Result<(), String> {
    if !target.is_head {
        return Err(tr("git-w25-undo-not-head"));
    }
    if !target.has_parent {
        return Err(tr("git-w25-undo-root"));
    }
    let op = detect_repo_op_state(repo);
    if !op.is_normal() {
        return Err(tr_args(
            "git-w25-undo-busy",
            &[("op", ArgValue::Str(op.label()))],
        ));
    }
    if let Some(uncommitted) = capture_virtual_uncommitted(repo, target.repo_gen)
        && uncommitted.conflict_count > 0
    {
        return Err(tr("git-w25-undo-conflicts"));
    }
    Ok(())
}

/// Formats a concise, redacted `git format-patch` command summary for `Git -> Console`.
pub(crate) fn format_patch_command_summary(oid: &str, has_parent: bool) -> String {
    let mut args = vec!["format-patch".to_owned(), "-1".to_owned()];
    if !has_parent {
        args.push("--root".to_owned());
    }
    args.push("-o".to_owned());
    args.push(".kode/patches".to_owned());
    args.push(oid.to_owned());
    super::console_log::format_git_command_summary(&args)
}

/// Reads the live `HEAD` commit OID for `repo`, returning `None` for unborn or unreadable repos.
pub(crate) fn read_repo_head_oid(repo: &GitCliRepo) -> Option<String> {
    let args = [
        OsString::from("-C"),
        repo.worktree_dir().as_os_str().to_os_string(),
        OsString::from("rev-parse"),
        OsString::from("--verify"),
        OsString::from("HEAD"),
    ];
    GitCommandIsolation::build_command(GitOpKind::ReadOnly, repo, false, args)
        .ok()
        .and_then(|mut cmd| cmd.output().ok())
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|oid| !oid.is_empty())
}

/// Reads the full `HEAD` commit message for `repo` so multi-repo reword never prefills another repo.
pub(crate) fn read_repo_head_message(repo: &GitCliRepo) -> Option<String> {
    let args = [
        OsString::from("-C"),
        repo.worktree_dir().as_os_str().to_os_string(),
        OsString::from("log"),
        OsString::from("-1"),
        OsString::from("--format=%B"),
        OsString::from("HEAD"),
    ];
    GitCommandIsolation::build_command(GitOpKind::ReadOnly, repo, false, args)
        .ok()
        .and_then(|mut cmd| cmd.output().ok())
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|msg| !msg.is_empty())
}

/// Returns the `(console_label, pending_notice, success_notice)` tuple for a non-hard reset mode.
pub(crate) fn reset_mode_notices(mode: ResetMode, short_oid: &str) -> (&'static str, String, String) {
    let short = [("short", ArgValue::Str(short_oid))];
    match mode {
        ResetMode::Soft => (
            "git-w22-reset-soft-label",
            tr_args("git-w22-reset-soft-bg", &short),
            tr_args("git-w22-reset-soft-done", &short),
        ),
        ResetMode::Mixed => (
            "git-reset-mixed-label",
            tr_args("git-reset-mixed-bg", &short),
            tr_args("git-reset-mixed-done", &short),
        ),
        ResetMode::Keep => (
            "git-w25-reset-keep-label",
            tr_args("git-w25-reset-keep-bg", &short),
            tr_args("git-w25-reset-keep-done", &short),
        ),
        ResetMode::Hard => (
            "git-reset-hard-label",
            String::new(),
            String::new(),
        ),
    }
}

/// Reads the checked-out short branch name for `repo`, falling back to `HEAD` when detached.
pub(crate) fn resolve_repo_branch_label(repo: &GitCliRepo) -> String {
    let args = [
        OsString::from("-C"),
        repo.worktree_dir().as_os_str().to_os_string(),
        OsString::from("symbolic-ref"),
        OsString::from("--short"),
        OsString::from("HEAD"),
    ];
    GitCommandIsolation::build_command(GitOpKind::ReadOnly, repo, false, args)
        .ok()
        .and_then(|mut cmd| cmd.output().ok())
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "HEAD".to_owned())
}
