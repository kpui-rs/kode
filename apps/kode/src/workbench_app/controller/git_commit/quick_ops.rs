// @author kongweiguang

//! Inline Commit quick-actions, discard-with-backup, and non-clobbering Amend state machine.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_BACKUP_SEQ: AtomicU64 = AtomicU64::new(1);

use kode_core::i18n::ArgValue;
use kode_git::{GitCliRepo, StageCheckState};
#[cfg(test)]
use kode_git::{stage_whole_files, unstage_whole_files};

use super::super::KodeWorkbench;
use crate::workbench_app::i18n::{tr, tr_args};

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
#[cfg(test)]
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
    #[cfg(test)]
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
        return Err(tr("git-err-empty-path"));
    }
    if normalized.starts_with('/') || normalized.split('/').any(|seg| seg == "..") {
        return Err(tr_args("git-err-invalid-path", &[("path", ArgValue::Str(relative_path))]));
    }
    Ok(normalized)
}

/// Copies the current working-tree file bytes into `<git_dir>/kode-discard-backups/`.
fn write_discard_backup(repo: &GitCliRepo, normalized_rel: &str) -> Result<(PathBuf, u64), String> {
    let src = repo.worktree_dir().join(normalized_rel);
    if !src.is_file() {
        return Err(tr_args("git-err-not-regular-file", &[("path", ArgValue::Str(normalized_rel))]));
    }
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let ts = dur.as_secs();
    let nanos = dur.subsec_nanos();
    let seq = NEXT_BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
    let safe_name = normalized_rel.replace('/', "__");
    let backup_dir = repo.git_dir().join("kode-discard-backups");
    std::fs::create_dir_all(&backup_dir).map_err(|error| {
        let msg = error.to_string();
        tr_args("git-err-create-backup-dir", &[("err", ArgValue::Str(&msg))])
    })?;
    let backup_path = backup_dir.join(format!("{ts}-{nanos:09}-{seq}-{safe_name}.bak"));
    std::fs::copy(&src, &backup_path).map_err(|error| {
        let msg = error.to_string();
        tr_args("git-err-backup-file", &[("err", ArgValue::Str(&msg))])
    })?;
    Ok((backup_path, ts))
}

impl KodeWorkbench {
    /// Inline quick-action wrapper to stage one relative file path.
    #[cfg(test)]
    pub(crate) fn stage_file_quick(&mut self, relative_path: &str) -> Result<(), String> {
        let normalized = validate_relative_path(relative_path)?;
        let repo = self
            .git
            .repo()
            .ok_or_else(|| tr("git-repo-unavailable"))?;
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
            .ok_or_else(|| tr("git-repo-unavailable"))?;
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
        self.ensure_head_fresh()?;
        let normalized = validate_relative_path(relative_path)?;
        let entry = self
            .git
            .commit_entries()
            .iter()
            .find(|item| item.path() == normalized)
            .cloned()
            .ok_or_else(|| tr_args("git-err-no-restore-changes", &[("path", ArgValue::Str(&normalized))]))?;
        if entry.stage_state() == StageCheckState::Conflict {
            return Err(tr_args("git-err-conflict-before-restore", &[("path", ArgValue::Str(&normalized))]));
        }
        if entry.stage_state() == StageCheckState::FullyStaged && !entry.is_untracked() {
            return Err(tr_args("git-err-unstage-before-restore", &[("path", ArgValue::Str(&normalized))]));
        }
        let repo = self
            .git
            .repo()
            .ok_or_else(|| tr("git-repo-unavailable"))?;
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
                let bak = kode_core::format_display_path(&backup_path);
                let msg = error.to_string();
                tr_args("git-err-remove-untracked", &[("path", ArgValue::Str(&bak)), ("err", ArgValue::Str(&msg))])
            })?;
            self.refresh_git_state();
        } else {
            let args = [
                std::ffi::OsString::from("restore"),
                std::ffi::OsString::from("--worktree"),
                std::ffi::OsString::from("--"),
                std::ffi::OsString::from(&normalized),
            ];
            let output = kode_git::GitCommandIsolation::build_command(
                kode_git::GitOpKind::WorktreeMutating,
                repo,
                true,
                &args,
            )
            .map_err(|err| err.to_string())?
            .output()
            .map_err(|err| err.to_string())?;
            let cmd_summary = format!("git restore --worktree -- {normalized}");
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                self.git_log.record_git_console_now(&cmd_summary, output.status.code().or(Some(1)), &stderr);
                return Err(tr_args(
                    "git-notice-restore-label",
                    &[("path", ArgValue::Str(&format!("{normalized}: {stderr}")))],
                ));
            }
            self.git_log.record_git_console_now(&cmd_summary, Some(0), "");
            let _ = self.reload_open_buffers_after_checkout();
            self.refresh_git_state();
        }
        Ok(DiscardBackupRecord {
            path: normalized,
            backup_path,
            was_untracked,
            timestamp_secs,
        })
    }

    /// Reads the cached `HEAD` commit message without blocking the UI thread.
    pub(crate) fn head_commit_message(&self) -> Option<String> {
        let meta = self.git_log.cached_head_meta();
        meta.full_message.clone().or_else(|| meta.subject.clone())
    }

    /// Returns whether cached `HEAD` exists (non-blocking in-memory check).
    pub(crate) const fn has_head_cached(&self) -> bool {
        self.git_log.cached_head_meta().has_head
    }

    /// Returns whether cached `HEAD` has at least one parent commit (non-blocking).
    pub(crate) const fn has_head_parent_cached(&self) -> bool {
        self.git_log.cached_head_meta().has_parent
    }

    /// Returns the active repository multi-step operation state (Normal/Rebase/Merge/...).
    pub(crate) const fn commit_repo_op_state(&self) -> kode_git::RepoOpState {
        self.git.repo_op_state()
    }

    /// Dispatches a non-blocking redacted Git subcommand bound to the active worktree.
    pub(crate) fn spawn_commit_git_op(
        &mut self,
        args: Vec<String>,
        label: String,
        ok_notice: String,
    ) -> Result<(), String> {
        if self.git.repo().is_none() {
            return Err(tr("git-repo-unavailable"));
        }
        self.git_log.spawn_commit_op(args, false, label, ok_notice)
    }

    /// Appends `normalized` to `<worktree>/.gitignore` with exact/anchored deduplication.
    ///
    /// Returns `Ok(true)` when added, `Ok(false)` when already present.
    pub(crate) fn append_to_gitignore_file(&self, normalized: &str) -> Result<bool, String> {
        let repo = self
            .git
            .repo()
            .ok_or_else(|| tr("git-repo-unavailable"))?;
        let gitignore_path = repo.worktree_dir().join(Path::new(".gitignore"));
        let existing = match std::fs::read_to_string(&gitignore_path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => {
                let msg = err.to_string();
                return Err(tr_args("git-err-read-gitignore", &[("err", ArgValue::Str(&msg))]));
            }
        };
        let anchored = format!("/{normalized}");
        let already_present = existing.lines().any(|line| {
            let trimmed = line.trim_end_matches('\r');
            trimmed == normalized || trimmed == anchored
        });
        if already_present {
            return Ok(false);
        }
        let mut updated = existing;
        if !updated.is_empty() && !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push_str(normalized);
        updated.push('\n');
        std::fs::write(&gitignore_path, updated).map_err(|err| {
            let msg = err.to_string();
            tr_args("git-err-write-gitignore", &[("err", ArgValue::Str(&msg))])
        })?;
        Ok(true)
    }

    /// Resolves the default push `(remote, branch)` pair for the current repository.
    pub(crate) fn resolve_commit_push_target(&self) -> Result<(String, String), String> {
        let repo = self
            .git
            .repo()
            .ok_or_else(|| tr("git-repo-unavailable"))?;
        kode_git::resolve_default_push_target(repo).map_err(|error| {
            let msg = error.to_string();
            tr_args("git-err-resolve-push-target", &[("err", ArgValue::Str(&msg))])
        })
    }

    /// Inspects cached repository state to compute Undo Last Commit guards without blocking.
    pub(crate) fn inspect_undo_last_commit(
        &self,
    ) -> Option<(
        kode_git::UndoCommitInputs,
        crate::workbench_app::emit::project::commit::composer::UndoRepoSnapshot,
    )> {
        let repo = self.git.repo()?;
        let status = repo.status().ok();
        let meta = self.git_log.cached_head_meta();
        let is_unborn = status
            .as_ref()
            .is_some_and(|s| s.branch().is_unborn())
            || !meta.has_head;
        let has_parent = !is_unborn && meta.has_parent;
        let has_upstream = status
            .as_ref()
            .is_some_and(|s| s.branch().upstream().is_some());
        let ahead_of_upstream = status
            .as_ref()
            .and_then(|s| s.branch().ahead())
            .unwrap_or(0)
            .min(u64::from(u32::MAX)) as u32;
        let has_partial_staging = self
            .git
            .commit_entries()
            .iter()
            .any(|entry| entry.stage_state() == StageCheckState::PartiallyStaged);
        let (head_short_oid, head_subject) = if is_unborn {
            (None, None)
        } else {
            (meta.short_oid.clone(), meta.subject.clone())
        };
        Some((
            kode_git::UndoCommitInputs {
                is_unborn,
                has_parent,
                ahead_of_upstream,
                has_upstream,
                has_partial_staging,
            },
            crate::workbench_app::emit::project::commit::composer::UndoRepoSnapshot {
                is_unborn,
                has_parent,
                head_short_oid,
                head_subject,
            },
        ))
    }
}

/// Reads the full multi-line `HEAD` commit message synchronously from `repo_root`.
///
/// Used as an immediate fallback when the background Git Log cache has not yet populated
/// `full_message`, ensuring `Amend (M)` always pre-populates the complete commit text.
pub(crate) fn read_head_full_message(repo_root: &Path) -> Option<String> {
    let repo = GitCliRepo::open(repo_root).ok()?;
    let args = [
        std::ffi::OsString::from("log"),
        std::ffi::OsString::from("-1"),
        std::ffi::OsString::from("--format=%B"),
        std::ffi::OsString::from("HEAD"),
    ];
    let out = kode_git::GitCommandIsolation::build_command(
        kode_git::GitOpKind::ReadOnly,
        &repo,
        false,
        &args,
    )
    .ok()?
    .output()
    .ok()?;
    if !out.status.success() {
        return None;
    }
    let msg = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!msg.is_empty()).then_some(msg)
}

/// Toggles Amend through `CommitComposerState` while preserving any unsent draft text.
pub(super) fn toggle_amend(state: &mut crate::workbench_app::messages::WorkbenchState) {
    let head = resolve_head_message_for_amend(state);
    let composer = &mut state.shell.commit_composer;
    if composer.text().is_empty() && !state.shell.commit_message.is_empty() {
        composer.replace_all(&state.shell.commit_message, 0);
    }
    let was_amend = composer.amend;
    let had_draft = !composer.text().trim().is_empty();
    composer.toggle_amend(head.as_deref(), 0);
    state.shell.commit_amend = composer.amend;
    state.shell.commit_message = composer.text().to_owned();
    state.amend_draft.amend_enabled = composer.amend;
    state.amend_draft.last_loaded_head_message = if composer.amend {
        composer.amend_auto_filled.clone()
    } else {
        None
    };
    state.amend_draft.draft_edited_by_user = !composer.amend && !composer.text().trim().is_empty();
    if !was_amend && composer.amend && had_draft {
        state.shell.notice = Some(tr("git-notice-amend-draft-kept"));
    }
}

fn resolve_head_message_for_amend(
    state: &crate::workbench_app::messages::WorkbenchState,
) -> Option<String> {
    let (cached_full, cached_any, repo_root) = state
        .controller
        .try_borrow()
        .ok()
        .map(|c| {
            (
                c.git_log().cached_head_meta().full_message.clone(),
                c.head_commit_message(),
                c.active_git_repo_root(),
            )
        })?;
    cached_full
        .or_else(|| read_head_full_message(&repo_root))
        .or(cached_any)
}

/// Formats a discard backup path for user-visible notices without Windows verbatim prefixes.
#[cfg(test)]
pub(crate) fn format_discard_backup_notice(path: &str, backup_path: &Path) -> String {
    let bak = kode_core::format_display_path(backup_path);
    tr_args(
        "git-notice-restored",
        &[("path", ArgValue::Str(path)), ("err", ArgValue::Str(&bak))],
    )
}

#[cfg(test)]
mod display_path_tests {
    use super::*;

    #[test]
    fn discard_backup_notice_strips_windows_verbatim_prefix() {
        let notice = format_discard_backup_notice(
            "discard_me.txt",
            Path::new(r"\\?\C:\Users\dev\AppData\Local\Temp\repo\.git\kode-discard-backups\a.bak"),
        );
        assert!(
            !notice.contains(r"\\?\") && !notice.contains("//?/"),
            "verbatim prefix leaked into discard notice: {notice}"
        );
        assert!(
            notice.contains(r"C:\Users\dev\AppData\Local\Temp\repo\.git\kode-discard-backups\a.bak"),
            "expected clean Windows path in notice: {notice}"
        );
    }
}
