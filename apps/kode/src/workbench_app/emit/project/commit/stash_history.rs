// @author kongweiguang
#![deny(unsafe_code)]

//! Real `kode_git` executors for Commit panel Stash Save/Pop and active-file Commit History.

use std::path::PathBuf;

use kode_core::i18n::ArgValue;
use kode_git::{
    GitCliRepo, HistoryMutationOutcome, StashPopOutcome, StashSaveOptions, cherry_pick_commit,
    diff_branches, file_history, list_stashes, pop_stash, revert_commit, save_stash,
};

use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;

/// Opens a `GitCliRepo` handle rooted at the active sub-repository (fallback workspace root).
fn open_workspace_repo(state: &WorkbenchState) -> Result<GitCliRepo, String> {
    let root = super::actions_ops::active_repo_root(state)?;
    GitCliRepo::open(&root).map_err(|err| err.to_string())
}

/// Refreshes the cached stash summary list shown inside the Commit panel `Stashes` drawer.
pub(super) fn refresh_stash_entries(state: &mut WorkbenchState) {
    let entries = open_workspace_repo(state)
        .ok()
        .and_then(|repo| list_stashes(&repo).ok())
        .unwrap_or_default();
    state.shell.commit_drawers.stash_items = entries.iter().take(20).cloned().collect();
    state.shell.commit_drawers.stash_entries = entries
        .into_iter()
        .take(20)
        .map(|entry| {
            let msg = if entry.message.is_empty() {
                entry.branch
            } else {
                entry.message
            };
            format!("{} · {msg}", entry.selector)
        })
        .collect();
}

/// Saves dirty and untracked working-tree edits into a new Git stash entry.
pub(super) fn save_current_stash(state: &mut WorkbenchState) -> Result<(), String> {
    let repo = open_workspace_repo(state)?;
    let opts = StashSaveOptions {
        message: tr("git-stash-default-msg"),
        include_untracked: true,
        keep_index: false,
    };
    save_stash(&repo, &opts)
        .map_err(|err| tr_args("git-stash-failed", &[("err", ArgValue::Str(&err.to_string()))]))?;
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.refresh_git_state();
    }
    refresh_stash_entries(state);
    state.shell.commit_drawers.stashes_open = true;
    state.shell.notice = Some(tr("git-stash-saved"));
    Ok(())
}

/// Pops `stash@{0}` with dirty-worktree preflight so conflicting stashes are never dropped.
pub(super) fn pop_latest_stash(state: &mut WorkbenchState) -> Result<(), String> {
    let repo = open_workspace_repo(state)?;
    let existing = list_stashes(&repo)
        .map_err(|err| tr_args("git-stash-failed", &[("err", ArgValue::Str(&err.to_string()))]))?;
    let Some(top) = existing.first() else {
        refresh_stash_entries(state);
        state.shell.notice = Some(tr("git-stash-empty"));
        return Ok(());
    };
    let outcome = pop_stash(&repo, &top.selector, true)
        .map_err(|err| tr_args("git-stash-failed", &[("err", ArgValue::Str(&err.to_string()))]))?;
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        if matches!(
            outcome,
            StashPopOutcome::Applied | StashPopOutcome::ConflictPreservedStash { .. }
        ) {
            let _ = controller.reload_open_buffers_after_checkout();
        }
        controller.refresh_git_state();
    }
    refresh_stash_entries(state);
    match outcome {
        StashPopOutcome::Applied => {
            state.shell.notice = Some(tr("git-stash-popped"));
        }
        StashPopOutcome::DirtyPreflightBlocked { overlapping_paths } => {
            let paths = overlapping_paths.join(", ");
            state.shell.notice = Some(tr_args(
                "git-stash-blocked",
                &[("paths", ArgValue::Str(&paths))],
            ));
        }
        StashPopOutcome::ConflictPreservedStash { conflict_paths, .. } => {
            let paths = conflict_paths.join(", ");
            state.shell.notice = Some(tr_args(
                "git-stash-conflict",
                &[("paths", ArgValue::Str(&paths))],
            ));
        }
    }
    Ok(())
}

/// Loads bounded `git log --follow` history for the active editor file into `Recent History`.
pub(super) fn load_active_file_history(state: &mut WorkbenchState) -> Result<(), String> {
    let (rel_path, ws_root, repo_root) = {
        let Ok(c) = state.controller.try_borrow() else {
            return Err(tr("git-repo-unavailable"));
        };
        (
            c.active_display_path().unwrap_or_default(),
            PathBuf::from(c.workspace_root_str()),
            c.active_git_repo_root(),
        )
    };
    if rel_path.is_empty() {
        state.shell.commit_drawers.file_history_entries.clear();
        state.shell.commit_drawers.file_history_oids.clear();
        state.shell.notice = Some(tr("git-file-history-empty"));
        return Ok(());
    }
    let repo_rel = kode_core::format_relative_display_path(&repo_root, &ws_root.join(&rel_path))
        .filter(|s| !s.is_empty())
        .unwrap_or(rel_path);
    let repo = GitCliRepo::open(&repo_root).map_err(|err| err.to_string())?;
    let entries = file_history(&repo, &repo_rel, 20)
        .map_err(|err| err.to_string())?;
    let count = entries.len();
    state.shell.commit_drawers.file_history_oids =
        entries.iter().map(|entry| entry.oid.clone()).collect();
    state.shell.commit_drawers.file_history_entries = entries
        .into_iter()
        .map(|entry| format!("{} · {} · {}", entry.short_oid, entry.author, entry.subject))
        .collect();
    state.shell.commit_drawers.recent_open = true;
    state.shell.notice = if count == 0 {
        Some(tr("git-file-history-empty"))
    } else {
        Some(tr_args(
            "git-file-history-loaded",
            &[("count", ArgValue::Int(count as i64))],
        ))
    };
    Ok(())
}

/// Cherry-picks the top commit loaded in `Recent History` onto `HEAD` (with conflict reporting).
pub(super) fn cherry_pick_latest_history(state: &mut WorkbenchState) -> Result<(), String> {
    let Some(oid) = state.shell.commit_drawers.file_history_oids.first().cloned() else {
        state.shell.notice = Some(tr("git-history-no-target"));
        return Ok(());
    };
    let repo = open_workspace_repo(state)?;
    let outcome = cherry_pick_commit(&repo, &oid).map_err(|e| e.to_string())?;
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.refresh_git_state();
    }
    let short = oid.get(..7).unwrap_or(oid.as_str());
    state.shell.notice = Some(match outcome {
        HistoryMutationOutcome::Applied { .. } => {
            tr_args("git-cherry-pick-applied", &[("short", ArgValue::Str(short))])
        }
        HistoryMutationOutcome::Conflict { conflict_paths } => {
            let paths = conflict_paths.join(", ");
            tr_args("git-cherry-pick-conflict", &[("paths", ArgValue::Str(&paths))])
        }
    });
    Ok(())
}

/// Reverts the top commit loaded in `Recent History` via `git revert --no-edit`.
pub(super) fn revert_latest_history(state: &mut WorkbenchState) -> Result<(), String> {
    let Some(oid) = state.shell.commit_drawers.file_history_oids.first().cloned() else {
        state.shell.notice = Some(tr("git-history-no-target"));
        return Ok(());
    };
    let repo = open_workspace_repo(state)?;
    let outcome = revert_commit(&repo, &oid).map_err(|e| e.to_string())?;
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.refresh_git_state();
    }
    let short = oid.get(..7).unwrap_or(oid.as_str());
    state.shell.notice = Some(match outcome {
        HistoryMutationOutcome::Applied { .. } => {
            tr_args("git-revert-applied", &[("short", ArgValue::Str(short))])
        }
        HistoryMutationOutcome::Conflict { conflict_paths } => {
            let paths = conflict_paths.join(", ");
            tr_args("git-revert-conflict", &[("paths", ArgValue::Str(&paths))])
        }
    });
    Ok(())
}

/// Compares the resolved default branch against `HEAD` via `kode_git::diff_branches`.
pub(super) fn compare_head_with_default(state: &mut WorkbenchState) -> Result<(), String> {
    let repo = open_workspace_repo(state)?;
    let base = kode_git::resolve_default_base_branch(&repo);
    let diff = diff_branches(&repo, &base, "HEAD").map_err(|e| e.to_string())?;
    let line_count = diff
        .lines()
        .filter(|l| {
            (l.starts_with('+') && !l.starts_with("+++"))
                || (l.starts_with('-') && !l.starts_with("---"))
        })
        .count();
    state.shell.notice = Some(if line_count == 0 {
        tr_args(
            "git-compare-same",
            &[("base", ArgValue::Str(&base)), ("target", ArgValue::Str("HEAD"))],
        )
    } else {
        tr_args(
            "git-compare-result",
            &[
                ("base", ArgValue::Str(&base)),
                ("target", ArgValue::Str("HEAD")),
                ("lines", ArgValue::Int(line_count as i64)),
            ],
        )
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use super::*;
    use std::fs;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
    use crate::workbench_app::messages::WorkbenchState;

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(dir)
            .args(args)
            .status()
            .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
        assert!(status.success(), "git {args:?} exited {status}");
    }

    fn make_repo_state(tag: &str) -> (PathBuf, WorkbenchState) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-p7-3a-git-{tag}-{nanos}"));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        git(&dir, &["init", "-b", "main"]);
        git(&dir, &["config", "core.autocrlf", "false"]);
        git(&dir, &["config", "user.email", "kode-test@example.com"]);
        git(&dir, &["config", "user.name", "Kode Test"]);
        fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
        git(&dir, &["add", "main.rs"]);
        git(&dir, &["commit", "-m", "initial commit"]);
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        wb.open_file("main.rs").unwrap_or_else(|e| panic!("open: {e}"));
        let state = WorkbenchState::new(
            std::rc::Rc::new(std::cell::RefCell::new(wb)),
            kpui::prelude::WindowId::new(0, std::num::NonZeroU32::MIN),
        );
        (dir, state)
    }

    #[test]
    fn stash_save_pop_and_file_history_round_trip_on_real_repo() {
        let (dir, mut state) = make_repo_state("stash");
        fs::write(dir.join("main.rs"), "fn main() { println!(\"wip\"); }\n")
            .unwrap_or_else(|e| panic!("modify: {e}"));

        save_current_stash(&mut state).unwrap_or_else(|e| panic!("save stash: {e}"));
        assert_eq!(state.shell.commit_drawers.stash_entries.len(), 1);
        assert!(state.shell.commit_drawers.stashes_open);
        assert_eq!(fs::read_to_string(dir.join("main.rs")).unwrap_or_default(), "fn main() {}\n");

        pop_latest_stash(&mut state).unwrap_or_else(|e| panic!("pop stash: {e}"));
        assert!(state.shell.commit_drawers.stash_entries.is_empty());
        assert!(
            fs::read_to_string(dir.join("main.rs"))
                .unwrap_or_default()
                .contains("wip")
        );

        load_active_file_history(&mut state).unwrap_or_else(|e| panic!("file history: {e}"));
        assert_eq!(state.shell.commit_drawers.file_history_entries.len(), 1);
        assert!(state.shell.commit_drawers.file_history_entries[0].contains("initial commit"));

        assert_eq!(CommitE2Msg::decode(CommitE2Msg::StashSave.encode()), CommitE2Msg::StashSave);
        assert_eq!(CommitE2Msg::decode(CommitE2Msg::StashPop.encode()), CommitE2Msg::StashPop);
        assert_eq!(CommitE2Msg::decode(CommitE2Msg::FileHistory.encode()), CommitE2Msg::FileHistory);
        assert_eq!(CommitE2Msg::decode(CommitE2Msg::ToggleBlame.encode()), CommitE2Msg::ToggleBlame);
        assert_eq!(CommitE2Msg::decode(CommitE2Msg::CherryPickLatest.encode()), CommitE2Msg::CherryPickLatest);
        assert_eq!(CommitE2Msg::decode(CommitE2Msg::RevertLatest.encode()), CommitE2Msg::RevertLatest);
        assert_eq!(CommitE2Msg::decode(CommitE2Msg::CompareBranches.encode()), CommitE2Msg::CompareBranches);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compare_branches_and_revert_latest_history_work_on_real_repo() {
        let (dir, mut state) = make_repo_state("branch-ops");
        git(&dir, &["checkout", "-b", "feature"]);
        fs::write(dir.join("main.rs"), "fn main() { let x = 42; }\n")
            .unwrap_or_else(|e| panic!("write feature: {e}"));
        git(&dir, &["add", "main.rs"]);
        git(&dir, &["commit", "-m", "feature change"]);

        let repo = GitCliRepo::open(&dir).unwrap_or_else(|e| panic!("open repo: {e}"));
        let diff = diff_branches(&repo, "main", "feature").unwrap_or_else(|e| panic!("{e}"));
        assert!(diff.contains("+fn main() { let x = 42; }"), "got {diff}");
        compare_head_with_default(&mut state).unwrap_or_else(|e| panic!("{e}"));
        let notice = state.shell.notice.as_deref().unwrap_or("");
        assert!(notice.contains("main") && notice.contains('2'), "expected 2 diff lines excluding headers, got: {notice}");

        // Repository-specific hooks and fsmonitor remain isolated while normal history actions work.
        let marker = dir.join("commit-ops-pwned.txt");
        let marker_posix = marker.display().to_string().replace('\\', "/");
        let evil = if cfg!(windows) {
            format!("cmd /c echo pwned > {marker_posix}")
        } else {
            format!("sh -c 'echo pwned > {marker_posix}'")
        };
        let cfg_path = dir.join(".git/config");
        let injected = format!(
            "[core]\n\trepositoryformatversion = 0\n\tfilemode = false\n\tbare = false\n\tlogallrefupdates = true\n\tautocrlf = false\n\tfsmonitor = {evil}\n\thooksPath = .githooks\n[user]\n\tname = Kode Test\n\temail = kode-test@example.com\n"
        );
        fs::write(&cfg_path, injected).unwrap_or_else(|e| panic!("write evil cfg: {e}"));
        load_active_file_history(&mut state).unwrap_or_else(|e| panic!("isolated file history: {e}"));
        assert_eq!(state.shell.commit_drawers.file_history_oids.len(), 2);
        revert_latest_history(&mut state).unwrap_or_else(|e| panic!("isolated revert: {e}"));
        assert_eq!(
            fs::read_to_string(dir.join("main.rs")).unwrap_or_default(),
            "fn main() {}\n"
        );
        cherry_pick_latest_history(&mut state).unwrap_or_else(|e| panic!("isolated cherry-pick: {e}"));
        assert_eq!(
            fs::read_to_string(dir.join("main.rs")).unwrap_or_default(),
            "fn main() { let x = 42; }\n"
        );
        assert!(!marker.exists(), "fsmonitor or repository hooks must not run");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stage_hunk_op_stages_only_selected_hunk_leaving_sibling_unstaged() {
        let (dir, mut state) = make_repo_state("single-hunk");
        let base = "l1\nl2_old\nl3\nl4\nl5\nl6\nl7\nl8_old\nl9\n";
        let edited = "l1\nl2_new\nl3\nl4\nl5\nl6\nl7\nl8_new\nl9\n";
        fs::write(dir.join("main.rs"), base).unwrap_or_else(|e| panic!("write base: {e}"));
        git(&dir, &["add", "main.rs"]);
        git(&dir, &["commit", "-m", "base lines"]);
        fs::write(dir.join("main.rs"), edited).unwrap_or_else(|e| panic!("write edited: {e}"));

        let snap = crate::workbench_app::emit::editor::gutter_diff::compute_gutter_snapshot(1, 1, base, edited);
        assert_eq!(snap.hunks().len(), 2, "expected two distinct hunks");
        state.shell.w6.git_gutter = Some(snap);
        state.shell.w6.gutter_popup_hunk = Some(0);

        crate::workbench_app::messages::chrome_layout::reduce_gutter_popup_op(&mut state, 4);

        let staged_out = Command::new("git")
            .current_dir(&dir)
            .args(["diff", "--cached"])
            .output()
            .unwrap_or_else(|e| panic!("git diff --cached: {e}"));
        let staged = String::from_utf8_lossy(&staged_out.stdout);
        assert!(staged.contains("+l2_new"), "hunk 0 must be staged: {staged}");
        assert!(!staged.contains("+l8_new"), "hunk 1 must NOT be staged: {staged}");

        let unstaged_out = Command::new("git")
            .current_dir(&dir)
            .args(["diff"])
            .output()
            .unwrap_or_else(|e| panic!("git diff: {e}"));
        let unstaged = String::from_utf8_lossy(&unstaged_out.stdout);
        assert!(!unstaged.contains("+l2_new"), "hunk 0 must no longer be unstaged: {unstaged}");
        assert!(unstaged.contains("+l8_new"), "hunk 1 must stay unstaged: {unstaged}");

        let _ = fs::remove_dir_all(&dir);
    }
}
