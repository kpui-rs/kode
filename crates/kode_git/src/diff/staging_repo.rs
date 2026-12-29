// @author kongweiguang
#![deny(unsafe_code)]

//! Optimistic fingerprint-fenced repository executors for three-text line staging and reverting.

use std::collections::BTreeSet;
use std::io::ErrorKind;

use super::staging::{
    StageLine, drop_selected_lines, synthesize_stage_lines, synthesize_unstage_lines,
    take_selected_lines,
};
use crate::git::isolation::{GitCommandIsolation, GitOpKind};
use crate::git::{GitCliRepo, GitError, IndexFingerprint};
use crate::redact_sensitive_text;

/// Operation mode for [`apply_line_selection`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineSelectionMode {
    /// Stage selected lines from `index -> worktree` into the index.
    StageFromIndexVsWorktree,
    /// Stage selected lines from `head -> worktree` using three-text synthesis.
    StageFromHeadVsWorktree,
    /// Unstage selected lines from `head -> index` back toward `head`.
    UnstageFromHeadVsIndex,
    /// Unstage selected lines from `head -> worktree` using three-text synthesis.
    UnstageFromHeadVsWorktree,
    /// Revert selected lines in the working tree back toward `index`.
    RevertInWorktree,
}

/// Applies selected lines atomically using an optimistic `.git/index` fingerprint check.
///
/// For index mutations, the synthesized blob is written with `git hash-object -w --stdin` and
/// installed via `git update-index --cacheinfo` only after verifying the index fingerprint has not
/// drifted since the caller loaded the diff.
pub fn apply_line_selection(
    repo: &GitCliRepo,
    relative_path: &str,
    expected_fingerprint: Option<&IndexFingerprint>,
    selected: &BTreeSet<StageLine>,
    mode: LineSelectionMode,
) -> Result<(), GitError> {
    let rel = normalize_rel_path(relative_path)?;
    if selected.is_empty() {
        return Ok(());
    }
    let live_fp = repo.index_fingerprint()?;
    if let Some(expected) = expected_fingerprint
        && &live_fp != expected
    {
        return Err(GitError::CommandFailed {
            command: "line-stage",
            status: None,
            stderr: "Git index changed externally; refresh diff before staging lines".to_owned(),
        });
    }
    match mode {
        LineSelectionMode::RevertInWorktree => apply_worktree_revert(repo, &rel, selected),
        LineSelectionMode::StageFromIndexVsWorktree
        | LineSelectionMode::StageFromHeadVsWorktree
        | LineSelectionMode::UnstageFromHeadVsIndex
        | LineSelectionMode::UnstageFromHeadVsWorktree => {
            apply_index_synthesis(repo, &rel, &live_fp, selected, mode)
        }
    }
}

fn apply_worktree_revert(
    repo: &GitCliRepo,
    rel: &str,
    selected: &BTreeSet<StageLine>,
) -> Result<(), GitError> {
    let index_text = read_git_blob_text(repo, &format!(":{rel}"))?;
    let full = repo.worktree_dir().join(rel);
    let work_text = read_worktree_text(&full)?;
    let next = drop_selected_lines(&index_text, &work_text, selected);
    if next == work_text {
        return Ok(());
    }
    let tmp_name = format!(
        ".kode-line-revert-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let tmp_path = full.parent().map_or_else(
        || repo.worktree_dir().join(&tmp_name),
        |p| p.join(&tmp_name),
    );
    std::fs::write(&tmp_path, next.as_bytes()).map_err(|e| GitError::Io {
        operation: "write line revert temp",
        path: tmp_path.clone(),
        message: e.to_string(),
    })?;
    if let Err(err) = std::fs::rename(&tmp_path, &full) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(GitError::Io {
            operation: "rename line revert temp",
            path: full,
            message: err.to_string(),
        });
    }
    Ok(())
}

fn apply_index_synthesis(
    repo: &GitCliRepo,
    rel: &str,
    expected_fp: &IndexFingerprint,
    selected: &BTreeSet<StageLine>,
    mode: LineSelectionMode,
) -> Result<(), GitError> {
    let head_text = read_git_blob_text(repo, &format!("HEAD:{rel}"))?;
    let index_text = read_git_blob_text(repo, &format!(":{rel}"))?;
    let work_text = read_worktree_text(&repo.worktree_dir().join(rel))?;
    let next_index = match mode {
        LineSelectionMode::StageFromIndexVsWorktree => {
            take_selected_lines(&index_text, &work_text, selected)
        }
        LineSelectionMode::StageFromHeadVsWorktree => {
            synthesize_stage_lines(&head_text, &index_text, &work_text, selected)
        }
        LineSelectionMode::UnstageFromHeadVsIndex => {
            drop_selected_lines(&head_text, &index_text, selected)
        }
        LineSelectionMode::UnstageFromHeadVsWorktree => {
            synthesize_unstage_lines(&head_text, &index_text, &work_text, selected)
        }
        LineSelectionMode::RevertInWorktree => return apply_worktree_revert(repo, rel, selected),
    };
    if next_index == index_text {
        return Ok(());
    }
    if repo.index_fingerprint()? != *expected_fp {
        return Err(GitError::CommandFailed {
            command: "line-stage",
            status: None,
            stderr: "Git index changed externally during synthesis; retry".to_owned(),
        });
    }
    let file_mode = read_index_mode(repo, rel).unwrap_or("100644");
    let oid = hash_object_stdin(repo, next_index.as_bytes())?;
    let cacheinfo = format!("{file_mode},{oid},{rel}");
    let out = GitCommandIsolation::build_command(
        GitOpKind::WorktreeMutating,
        repo,
        false,
        ["update-index", "--cacheinfo", &cacheinfo],
    )?
    .output()
    .map_err(|e| GitError::GitUnavailable {
        message: e.to_string(),
    })?;
    if !out.status.success() {
        return Err(GitError::CommandFailed {
            command: "git update-index --cacheinfo",
            status: out.status.code(),
            stderr: redact_sensitive_text(String::from_utf8_lossy(&out.stderr).trim()),
        });
    }
    Ok(())
}

fn read_index_mode(repo: &GitCliRepo, rel: &str) -> Option<&'static str> {
    let out = GitCommandIsolation::build_command(
        GitOpKind::ReadOnly,
        repo,
        false,
        ["ls-files", "--stage", "--", rel],
    )
    .ok()?
    .output()
    .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mode = stdout.split_whitespace().next()?;
    match mode {
        "100755" => Some("100755"),
        "100644" => Some("100644"),
        _ => None,
    }
}

fn hash_object_stdin(repo: &GitCliRepo, bytes: &[u8]) -> Result<String, GitError> {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = GitCommandIsolation::build_command(
        GitOpKind::LocalWrite,
        repo,
        false,
        ["hash-object", "-w", "--stdin"],
    )?
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .map_err(|e| GitError::GitUnavailable {
        message: e.to_string(),
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(bytes).map_err(|e| GitError::Io {
            operation: "write git hash-object stdin",
            path: repo.worktree_dir().to_path_buf(),
            message: e.to_string(),
        })?;
    }
    let out = child.wait_with_output().map_err(|e| GitError::GitUnavailable {
        message: e.to_string(),
    })?;
    if !out.status.success() {
        return Err(GitError::CommandFailed {
            command: "git hash-object -w --stdin",
            status: out.status.code(),
            stderr: redact_sensitive_text(String::from_utf8_lossy(&out.stderr).trim()),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn read_git_blob_text(repo: &GitCliRepo, spec: &str) -> Result<String, GitError> {
    let out = GitCommandIsolation::build_command(GitOpKind::ReadOnly, repo, false, ["show", spec])?
        .output()
        .map_err(|e| GitError::GitUnavailable {
            message: e.to_string(),
        })?;
    if !out.status.success() {
        return Ok(String::new());
    }
    if out.stdout.contains(&0) {
        return Err(GitError::CommandFailed {
            command: "git show",
            status: None,
            stderr: "binary file cannot be line-staged".to_owned(),
        });
    }
    String::from_utf8(out.stdout).map_err(|_| GitError::CommandFailed {
        command: "git show",
        status: None,
        stderr: "non-UTF-8 file cannot be line-staged".to_owned(),
    })
}

fn read_worktree_text(path: &std::path::Path) -> Result<String, GitError> {
    match std::fs::read(path) {
        Ok(bytes) => {
            if bytes.contains(&0) {
                return Err(GitError::CommandFailed {
                    command: "read worktree",
                    status: None,
                    stderr: "binary file cannot be line-staged".to_owned(),
                });
            }
            String::from_utf8(bytes).map_err(|_| GitError::CommandFailed {
                command: "read worktree",
                status: None,
                stderr: "non-UTF-8 file cannot be line-staged".to_owned(),
            })
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(GitError::Io {
            operation: "read worktree file",
            path: path.to_path_buf(),
            message: e.to_string(),
        }),
    }
}

fn normalize_rel_path(raw: &str) -> Result<String, GitError> {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.split('/').any(|s| s == "..") {
        return Err(GitError::CommandFailed {
            command: "line-stage",
            status: None,
            stderr: "invalid repository-relative path".to_owned(),
        });
    }
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    struct TempRepo(PathBuf);

    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    #[test]
    fn real_repo_stages_only_lines_two_and_three_of_four_line_hunk() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-dd14-stage-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let temp = TempRepo(dir);
        git(&temp.0, &["init", "-b", "main"]);
        git(&temp.0, &["config", "user.name", "DD14"]);
        git(&temp.0, &["config", "user.email", "dd14@kode.local"]);
        git(&temp.0, &["config", "core.autocrlf", "false"]);
        std::fs::write(temp.0.join("f.rs"), "header\n").unwrap();
        git(&temp.0, &["add", "f.rs"]);
        git(&temp.0, &["commit", "-m", "init"]);

        std::fs::write(temp.0.join("f.rs"), "header\nline1\nline2\nline3\nline4\n").unwrap();
        let repo = GitCliRepo::open(&temp.0).unwrap();
        let fp = repo.index_fingerprint().unwrap();
        let selected = BTreeSet::from([StageLine::New(2), StageLine::New(3)]);
        apply_line_selection(
            &repo,
            "f.rs",
            Some(&fp),
            &selected,
            LineSelectionMode::StageFromIndexVsWorktree,
        )
        .unwrap();

        let cached = git(&temp.0, &["diff", "--cached"]);
        assert!(cached.contains("+line2\n") && cached.contains("+line3\n"), "got {cached}");
        assert!(!cached.contains("+line1\n") && !cached.contains("+line4\n"), "got {cached}");

        let unstaged = git(&temp.0, &["diff"]);
        assert!(unstaged.contains("+line1\n") && unstaged.contains("+line4\n"), "got {unstaged}");
        assert!(!unstaged.contains("+line2\n") && !unstaged.contains("+line3\n"), "got {unstaged}");

        // Unstage line2 only via HeadVsIndex while keeping line3 staged.
        let fp2 = repo.index_fingerprint().unwrap();
        apply_line_selection(
            &repo,
            "f.rs",
            Some(&fp2),
            &BTreeSet::from([StageLine::New(1)]),
            LineSelectionMode::UnstageFromHeadVsIndex,
        )
        .unwrap();
        let cached_after = git(&temp.0, &["diff", "--cached"]);
        assert!(!cached_after.contains("+line2\n") && cached_after.contains("+line3\n"), "got {cached_after}");

        // Stale fingerprint MUST be rejected without altering index.
        let err = apply_line_selection(
            &repo,
            "f.rs",
            Some(&fp),
            &BTreeSet::from([StageLine::New(1)]),
            LineSelectionMode::StageFromIndexVsWorktree,
        );
        assert!(err.is_err(), "stale index fingerprint must be rejected");

        // Revert only line4 (0-based index 4) in worktree, leaving line1..line3 intact.
        let fp3 = repo.index_fingerprint().unwrap();
        apply_line_selection(
            &repo,
            "f.rs",
            Some(&fp3),
            &BTreeSet::from([StageLine::New(4)]),
            LineSelectionMode::RevertInWorktree,
        )
        .unwrap();
        let work_after = std::fs::read_to_string(temp.0.join("f.rs")).unwrap();
        assert_eq!(work_after, "header\nline1\nline2\nline3\n");
    }

    #[test]
    fn real_repo_three_stashes_apply_and_drop_middle_entry() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-dd14-stash-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let temp = TempRepo(dir);
        git(&temp.0, &["init", "-b", "main"]);
        git(&temp.0, &["config", "user.name", "DD14"]);
        git(&temp.0, &["config", "user.email", "dd14@kode.local"]);
        git(&temp.0, &["config", "core.autocrlf", "false"]);
        std::fs::write(temp.0.join("s.txt"), "base\n").unwrap();
        git(&temp.0, &["add", "s.txt"]);
        git(&temp.0, &["commit", "-m", "init"]);

        let repo = GitCliRepo::open(&temp.0).unwrap();
        for name in ["first", "second", "third"] {
            std::fs::write(temp.0.join("s.txt"), format!("{name}\n")).unwrap();
            crate::save_stash(
                &repo,
                &crate::StashSaveOptions {
                    message: name.to_owned(),
                    include_untracked: false,
                    keep_index: false,
                },
            )
            .unwrap();
        }
        let list = crate::list_stashes(&repo).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].message, "third");
        assert_eq!(list[1].message, "second");
        assert_eq!(list[2].message, "first");

        // Apply middle stash@{1} -> worktree gets "second\n", all 3 stashes survive.
        let outcome = crate::apply_stash(&repo, "stash@{1}", true).unwrap();
        assert_eq!(outcome, crate::StashPopOutcome::Applied);
        assert_eq!(std::fs::read_to_string(temp.0.join("s.txt")).unwrap(), "second\n");
        assert_eq!(crate::list_stashes(&repo).unwrap().len(), 3);

        // Drop middle stash@{1} -> "third" and "first" remain intact.
        crate::drop_stash(&repo, "stash@{1}").unwrap();
        let remaining = crate::list_stashes(&repo).unwrap();
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].message, "third");
        assert_eq!(remaining[1].message, "first");
    }
}
