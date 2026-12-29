// @author kongweiguang
#![deny(unsafe_code)]

//! Non-interactive `git rebase <target>` wrapper with structured conflict detection.

use crate::git::isolation::{GitCommandIsolation, GitOpKind};
use crate::git::{GitCliRepo, GitError};
use crate::rebase::detect_rebase_paused;
use crate::redact_sensitive_text;

/// Outcome of executing `git rebase <target>` onto the current branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RebaseOntoOutcome {
    /// Already up to date with target.
    UpToDate,
    /// Rebase completed cleanly without conflicts.
    Completed { summary: String },
    /// Rebase paused on merge conflicts that can be resolved in 3-Pane Merge.
    Conflict {
        conflict_paths: Vec<String>,
        stderr: String,
    },
}

/// Rebases the current branch onto `target_ref` under the repository isolation policy.
pub fn rebase_branch_onto(
    repo: &GitCliRepo,
    target_ref: &str,
) -> Result<RebaseOntoOutcome, GitError> {
    let target = target_ref.trim();
    if target.is_empty() || target.starts_with('-') {
        return Err(GitError::CommandFailed {
            command: "git rebase",
            status: None,
            stderr: "invalid rebase target ref".to_owned(),
        });
    }
    let output = GitCommandIsolation::build_command(
        GitOpKind::WorktreeMutating,
        repo,
        false,
        ["rebase", target],
    )?
    .output()
    .map_err(|e| GitError::GitUnavailable {
        message: e.to_string(),
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let stderr = redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim());
    if output.status.success() {
        if stdout.contains("is up to date") || stderr.contains("is up to date") {
            return Ok(RebaseOntoOutcome::UpToDate);
        }
        let summary = if stdout.is_empty() { stderr } else { stdout };
        return Ok(RebaseOntoOutcome::Completed { summary });
    }
    if detect_rebase_paused(repo) {
        let conflict_paths = unmerged_conflict_paths(repo);
        return Ok(RebaseOntoOutcome::Conflict {
            conflict_paths,
            stderr,
        });
    }
    Err(GitError::CommandFailed {
        command: "git rebase",
        status: output.status.code(),
        stderr,
    })
}

/// Aborts an in-progress rebase cleanly (`git rebase --abort`).
pub fn abort_rebase(repo: &GitCliRepo) -> Result<(), GitError> {
    let output = GitCommandIsolation::build_command(
        GitOpKind::WorktreeMutating,
        repo,
        false,
        ["rebase", "--abort"],
    )?
    .output()
    .map_err(|e| GitError::GitUnavailable {
        message: e.to_string(),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: "git rebase --abort",
            status: output.status.code(),
            stderr: redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim()),
        });
    }
    Ok(())
}

/// Returns unmerged conflicted paths currently reported by `git diff --name-only --diff-filter=U`.
pub fn unmerged_conflict_paths(repo: &GitCliRepo) -> Vec<String> {
    let Ok(output) = GitCommandIsolation::build_command(
        GitOpKind::ReadOnly,
        repo,
        false,
        ["diff", "--name-only", "--diff-filter=U"],
    )
    .and_then(|mut cmd| {
        cmd.output().map_err(|e| GitError::GitUnavailable {
            message: e.to_string(),
        })
    }) else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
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

    fn git(dir: &Path, args: &[&str]) {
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
    }

    #[test]
    fn rebase_onto_detects_conflict_and_abort_restores_clean_repo() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-dd14-rebase-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let temp = TempRepo(dir);
        git(&temp.0, &["init", "-b", "main"]);
        git(&temp.0, &["config", "user.name", "DD14"]);
        git(&temp.0, &["config", "user.email", "dd14@kode.local"]);
        git(&temp.0, &["config", "core.autocrlf", "false"]);
        std::fs::write(temp.0.join("x.txt"), "base\n").unwrap();
        git(&temp.0, &["add", "x.txt"]);
        git(&temp.0, &["commit", "-m", "base"]);

        git(&temp.0, &["checkout", "-b", "feature"]);
        std::fs::write(temp.0.join("x.txt"), "feature\n").unwrap();
        git(&temp.0, &["add", "x.txt"]);
        git(&temp.0, &["commit", "-m", "feature"]);

        git(&temp.0, &["checkout", "main"]);
        std::fs::write(temp.0.join("x.txt"), "main\n").unwrap();
        git(&temp.0, &["add", "x.txt"]);
        git(&temp.0, &["commit", "-m", "main"]);

        git(&temp.0, &["checkout", "feature"]);
        let repo = GitCliRepo::open(&temp.0).unwrap();
        let outcome = rebase_branch_onto(&repo, "main").unwrap();
        match outcome {
            RebaseOntoOutcome::Conflict { conflict_paths, .. } => {
                assert_eq!(conflict_paths, vec!["x.txt".to_owned()]);
            }
            other => panic!("expected conflict, got {other:?}"),
        }
        assert!(detect_rebase_paused(&repo));
        abort_rebase(&repo).unwrap();
        assert!(!detect_rebase_paused(&repo));
        assert_eq!(std::fs::read_to_string(temp.0.join("x.txt")).unwrap(), "feature\n");
    }
}
