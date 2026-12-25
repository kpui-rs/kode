// @author kongweiguang

//! Inline Commit quick-actions, discard-with-backup, and non-clobbering Amend state machine.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_BACKUP_SEQ: AtomicU64 = AtomicU64::new(1);

use kode_git::{GitCliRepo, StageCheckState};
#[cfg(test)]
use kode_git::{stage_whole_files, unstage_whole_files};

use super::super::KodeWorkbench;

/// Recovery metadata recorded whenever a working-tree file is discarded with backup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiscardBackupRecord {
    pub(crate) path: String,
    pub(crate) backup_path: PathBuf,
    pub(crate) was_untracked: bool,
    pub(crate) timestamp_secs: u64,
}

/// Non-clobbering Amend toggle state keeping user-authored draft text safe.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AmendDraftState {
    pub(crate) amend_enabled: bool,
    pub(crate) last_loaded_head_message: Option<String>,
    pub(crate) draft_edited_by_user: bool,
}

/// Structured outcome returned when toggling the Commit panel's Amend checkbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AmendToggleResult {
    /// Amend enabled and HEAD's message was loaded into an empty/unmodified draft.
    EnabledLoadedHead { message: String },
    /// Amend enabled, but the user's edited draft was preserved verbatim.
    EnabledKeptUserDraft { head_message: String },
    /// Amend enabled on an unborn branch with no HEAD commit message available.
    EnabledNoHeadCommit,
    /// Amend disabled while leaving the current draft text untouched.
    DisabledKeptDraft,
}

impl AmendDraftState {
    /// Records that the user typed or edited the commit message draft manually.
    pub(crate) fn mark_draft_edited(&mut self, current_draft: &str) {
        let matches_auto = self.last_loaded_head_message.as_deref() == Some(current_draft);
        self.draft_edited_by_user = !current_draft.trim().is_empty() && !matches_auto;
    }

    /// Toggles Amend without ever silently clobbering a user-edited commit message draft.
    pub(crate) fn toggle(
        &mut self,
        current_draft: &str,
        head_message: Option<&str>,
    ) -> (String, AmendToggleResult) {
        if self.amend_enabled {
            self.amend_enabled = false;
            return (
                current_draft.to_owned(),
                AmendToggleResult::DisabledKeptDraft,
            );
        }
        self.amend_enabled = true;
        let Some(head_msg) = head_message.map(str::trim).filter(|s| !s.is_empty()) else {
            return (
                current_draft.to_owned(),
                AmendToggleResult::EnabledNoHeadCommit,
            );
        };
        let can_autofill = current_draft.trim().is_empty()
            || (!self.draft_edited_by_user
                && self.last_loaded_head_message.as_deref() == Some(current_draft));
        if can_autofill {
            self.last_loaded_head_message = Some(head_msg.to_owned());
            self.draft_edited_by_user = false;
            (
                head_msg.to_owned(),
                AmendToggleResult::EnabledLoadedHead {
                    message: head_msg.to_owned(),
                },
            )
        } else {
            (
                current_draft.to_owned(),
                AmendToggleResult::EnabledKeptUserDraft {
                    head_message: head_msg.to_owned(),
                },
            )
        }
    }
}

/// Validates a relative worktree path against traversal or empty input before file operations.
fn validate_relative_path(relative_path: &str) -> Result<String, String> {
    let normalized = relative_path.replace('\\', "/").trim().to_owned();
    if normalized.is_empty() {
        return Err("文件路径不能为空".to_owned());
    }
    if normalized.starts_with('/') || normalized.split('/').any(|seg| seg == "..") {
        return Err(format!("非法文件路径: {relative_path}"));
    }
    Ok(normalized)
}

/// Copies the current working-tree file bytes into `<git_dir>/kode-discard-backups/`.
fn write_discard_backup(repo: &GitCliRepo, normalized_rel: &str) -> Result<(PathBuf, u64), String> {
    let src = repo.worktree_dir().join(normalized_rel);
    if !src.is_file() {
        return Err(format!("文件不存在或不是常规文件: {normalized_rel}"));
    }
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let ts = dur.as_secs();
    let nanos = dur.subsec_nanos();
    let seq = NEXT_BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
    let safe_name = normalized_rel.replace('/', "__");
    let backup_dir = repo.git_dir().join("kode-discard-backups");
    std::fs::create_dir_all(&backup_dir).map_err(|error| format!("无法创建备份目录: {error}"))?;
    let backup_path = backup_dir.join(format!("{ts}-{nanos:09}-{seq}-{safe_name}.bak"));
    std::fs::copy(&src, &backup_path).map_err(|error| format!("备份文件失败: {error}"))?;
    Ok((backup_path, ts))
}

/// Reads the full commit message of `HEAD`, or `None` for unborn/missing `HEAD`.
pub(crate) fn read_head_commit_message(repo: &GitCliRepo) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo.worktree_dir())
        .args(["log", "-1", "--format=%B", "HEAD"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let msg = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!msg.is_empty()).then_some(msg)
}

impl KodeWorkbench {
    /// Inline quick-action wrapper to stage one relative file path.
    #[cfg(test)]
    pub(crate) fn stage_file_quick(&mut self, relative_path: &str) -> Result<(), String> {
        let normalized = validate_relative_path(relative_path)?;
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        stage_whole_files(repo, &[normalized.as_str()])
            .map_err(|error| format!("stage failed: {error}"))?;
        self.refresh_git_state();
        Ok(())
    }

    /// Inline quick-action wrapper to unstage one relative file path.
    #[cfg(test)]
    pub(crate) fn unstage_file_quick(&mut self, relative_path: &str) -> Result<(), String> {
        let normalized = validate_relative_path(relative_path)?;
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        unstage_whole_files(repo, &[normalized.as_str()])
            .map_err(|error| format!("unstage failed: {error}"))?;
        self.refresh_git_state();
        Ok(())
    }

    /// Discards working-tree edits for one file ONLY after saving a recoverable backup copy.
    pub(crate) fn discard_file_with_backup(
        &mut self,
        relative_path: &str,
    ) -> Result<DiscardBackupRecord, String> {
        let normalized = validate_relative_path(relative_path)?;
        let entry = self
            .git
            .commit_entries()
            .iter()
            .find(|item| item.path() == normalized)
            .cloned()
            .ok_or_else(|| format!("文件当前没有可还原的更改: {normalized}"))?;
        if entry.stage_state() == StageCheckState::Conflict {
            return Err(format!("冲突文件需先解决冲突后再还原: {normalized}"));
        }
        if entry.stage_state() == StageCheckState::FullyStaged && !entry.is_untracked() {
            return Err(format!("文件仅在暂存区有更改，请先取消暂存: {normalized}"));
        }
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        let was_untracked = entry.is_untracked();
        let worktree_exists = repo.worktree_dir().join(Path::new(&normalized)).is_file();
        let (backup_path, timestamp_secs) = if !was_untracked && !worktree_exists {
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            (repo.git_dir().to_owned(), ts)
        } else {
            write_discard_backup(repo, &normalized)?
        };
        if was_untracked {
            let target: PathBuf = repo.worktree_dir().join(Path::new(&normalized));
            std::fs::remove_file(&target).map_err(|error| {
                format!(
                    "移除未跟踪文件失败（备份保留在 {}）: {error}",
                    backup_path.display()
                )
            })?;
        } else {
            let out = Command::new("git")
                .env("GIT_LITERAL_PATHSPECS", "1")
                .arg("-C")
                .arg(repo.worktree_dir())
                .args(["restore", "--worktree", "--", &normalized])
                .output()
                .map_err(|error| format!("git restore failed to start: {error}"))?;
            if !out.status.success() {
                let stderr =
                    kode_git::redact_sensitive_text(String::from_utf8_lossy(&out.stderr).trim());
                return Err(format!(
                    "还原文件失败（备份保留在 {}）: {stderr}",
                    backup_path.display()
                ));
            }
        }
        self.refresh_git_state();
        Ok(DiscardBackupRecord {
            path: normalized,
            backup_path,
            was_untracked,
            timestamp_secs,
        })
    }

    /// Reads the active `HEAD` commit message for non-clobbering Amend toggles.
    pub(crate) fn head_commit_message(&self) -> Option<String> {
        self.git.repo().and_then(read_head_commit_message)
    }
}

/// Toggles Amend without overwriting a user-authored commit message draft.
pub(super) fn toggle_amend(state: &mut crate::workbench_app::messages::WorkbenchState) {
    let head = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.head_commit_message());
    let (draft, outcome) = state
        .amend_draft
        .toggle(&state.shell.commit_message, head.as_deref());
    state.shell.commit_message = draft;
    state.shell.commit_amend = state.amend_draft.amend_enabled;
    if matches!(outcome, AmendToggleResult::EnabledKeptUserDraft { .. }) {
        state.shell.notice = Some("已启用 Amend，并保留你编辑的提交信息".to_owned());
    }
}
