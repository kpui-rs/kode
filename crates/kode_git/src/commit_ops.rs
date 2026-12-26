// @author kongweiguang
#![deny(unsafe_code)]

//! History mutation & inspection operations (`cherry-pick`, `revert`, `compare`, `file_history`)
//! plus untrusted-repository isolated read helper using `trust::safe_readonly_git_args`.

use std::path::Path;
use std::process::Command;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::{GitCliRepo, GitError, redact_sensitive_text, trust::safe_readonly_git_args};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Suppresses console-window flashing when GUI apps spawn `git.exe` on Windows.
fn hide_console_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Structured outcome of a `cherry-pick` or `revert` operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryMutationOutcome {
    /// Operation applied cleanly and recorded a new commit.
    Applied { output: String },
    /// Operation hit merge conflicts; caller should resolve or invoke the matching abort helper.
    Conflict { conflict_paths: Vec<String> },
}

/// One commit touching a tracked file (following renames via `git log --follow`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHistoryEntry {
    pub oid: String,
    pub short_oid: String,
    pub author: String,
    pub author_time_secs: i64,
    pub subject: String,
}

/// Applies `oid` onto `HEAD` via `git cherry-pick` without invoking interactive editors.
pub fn cherry_pick_commit(repo: &GitCliRepo, oid: &str) -> Result<HistoryMutationOutcome, GitError> {
    let target = validate_oid_arg(oid, "git cherry-pick")?;
    run_mutation(repo, &["cherry-pick", "--no-edit", target], "git cherry-pick")
}

/// Aborts an in-progress `cherry-pick`, restoring `HEAD` and the index cleanly.
pub fn abort_cherry_pick(repo: &GitCliRepo) -> Result<(), GitError> {
    let _ = run_git(repo, &["cherry-pick", "--abort"], "git cherry-pick --abort")?;
    Ok(())
}

/// Records a new commit reverting `oid` via `git revert --no-edit`.
pub fn revert_commit(repo: &GitCliRepo, oid: &str) -> Result<HistoryMutationOutcome, GitError> {
    let target = validate_oid_arg(oid, "git revert")?;
    run_mutation(repo, &["revert", "--no-edit", target], "git revert")
}

/// Aborts an in-progress `revert`, restoring `HEAD` and the index cleanly.
pub fn abort_revert(repo: &GitCliRepo) -> Result<(), GitError> {
    let _ = run_git(repo, &["revert", "--abort"], "git revert --abort")?;
    Ok(())
}

/// Produces a plain unified diff between two commit OIDs without running external diff drivers.
pub fn compare_commits_diff(
    repo: &GitCliRepo,
    from_oid: &str,
    to_oid: &str,
    path_filter: Option<&str>,
) -> Result<String, GitError> {
    let from = validate_oid_arg(from_oid, "git diff")?;
    let to = validate_oid_arg(to_oid, "git diff")?;
    let mut args = vec!["diff", "--no-ext-diff", "--no-color", from, to];
    if let Some(path) = path_filter
        && !path.trim().is_empty()
    {
        args.push("--");
        args.push(path.trim());
    }
    run_git(repo, &args, "git diff compare")
}

/// Produces a plain unified diff comparing two branch/ref names without external diff drivers.
pub fn diff_branches(
    repo: &GitCliRepo,
    base_branch: &str,
    target_branch: &str,
) -> Result<String, GitError> {
    let base = validate_oid_arg(base_branch, "git diff branches")?;
    let target = validate_oid_arg(target_branch, "git diff branches")?;
    let range = format!("{base}...{target}");
    run_git(repo, &["diff", "--no-ext-diff", "--no-color", &range], "git diff branches")
}

/// Resolves the repository's default comparison branch (`origin/HEAD`, `main`, `master`, or `HEAD`).
pub fn resolve_default_base_branch(repo: &GitCliRepo) -> String {
    if let Ok(sym) = run_git(repo, &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"], "git symbolic-ref") {
        let trimmed = sym.trim();
        if let Some(short) = trimmed.strip_prefix("refs/remotes/origin/")
            && !short.is_empty()
        {
            return short.to_owned();
        }
    }
    for candidate in ["main", "master"] {
        let ref_name = format!("refs/heads/{candidate}");
        if run_git(repo, &["rev-parse", "--verify", "--quiet", &ref_name], "git rev-parse").is_ok() {
            return candidate.to_owned();
        }
    }
    "HEAD".to_owned()
}

/// Returns bounded per-file commit history following renames (`git log --follow`).
pub fn file_history(
    repo: &GitCliRepo,
    rel_path: &str,
    max_count: usize,
) -> Result<Vec<FileHistoryEntry>, GitError> {
    let limit = max_count.clamp(1, 500);
    let limit_arg = format!("-n{limit}");
    let out = run_git(
        repo,
        &[
            "log",
            "--follow",
            &limit_arg,
            "--format=%H%x1f%h%x1f%an%x1f%at%x1f%s",
            "--",
            rel_path,
        ],
        "git log --follow",
    )?;
    let mut entries = Vec::new();
    for line in out.lines() {
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\u{1f}').collect();
        if parts.len() < 5 {
            continue;
        }
        entries.push(FileHistoryEntry {
            oid: parts[0].to_owned(),
            short_oid: parts[1].to_owned(),
            author: parts[2].to_owned(),
            author_time_secs: parts[3].parse::<i64>().unwrap_or(0),
            subject: parts[4].to_owned(),
        });
    }
    Ok(entries)
}

/// Runs `git status --porcelain=v1` inside an untrusted repo with hooks, fsmonitor, and external
/// diff drivers neutralized via [`safe_readonly_git_args`].
pub fn safe_repo_status_isolated(
    repo: &GitCliRepo,
    empty_hooks_dir: &Path,
) -> Result<String, GitError> {
    let mut cmd = Command::new("git");
    hide_console_window(&mut cmd);
    cmd.current_dir(repo.worktree_dir());
    cmd.args(safe_readonly_git_args(empty_hooks_dir));
    cmd.args(["status", "--porcelain=v1"]);
    let output = cmd.output().map_err(|err| GitError::CommandFailed {
        command: "git status (isolated)",
        status: None,
        stderr: redact_sensitive_text(&err.to_string()),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: "git status (isolated)",
            status: output.status.code(),
            stderr: redact_sensitive_text(&String::from_utf8_lossy(&output.stderr)),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn validate_oid_arg<'a>(raw: &'a str, command: &'static str) -> Result<&'a str, GitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(GitError::CommandFailed {
            command,
            status: None,
            stderr: "invalid commit reference".to_owned(),
        });
    }
    Ok(trimmed)
}

fn repo_requires_safe_isolation(repo: &GitCliRepo) -> bool {
    crate::resolve_git_dirs(repo.worktree_dir()).is_ok_and(|dirs| {
        crate::audit_common_dir_config(&dirs.common_dir).requires_safe_isolation()
    })
}

fn inject_safe_isolation(cmd: &mut Command, repo: &GitCliRepo) {
    if repo_requires_safe_isolation(repo) {
        let empty_hooks = std::env::temp_dir().join("kode-empty-hooks");
        let _ = std::fs::create_dir_all(&empty_hooks);
        cmd.args(safe_readonly_git_args(&empty_hooks));
    }
}

fn run_mutation(
    repo: &GitCliRepo,
    args: &[&str],
    label: &'static str,
) -> Result<HistoryMutationOutcome, GitError> {
    if repo_requires_safe_isolation(repo) {
        return Err(GitError::CommandFailed {
            command: label,
            status: None,
            stderr: "mutation blocked on untrusted repository config".to_owned(),
        });
    }
    let mut cmd = Command::new("git");
    hide_console_window(&mut cmd);
    let output = cmd
        .current_dir(repo.worktree_dir())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .args(args)
        .output()
        .map_err(|err| GitError::CommandFailed {
            command: label,
            status: None,
            stderr: redact_sensitive_text(&err.to_string()),
        })?;
    if output.status.success() {
        return Ok(HistoryMutationOutcome::Applied {
            output: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        });
    }
    let conflicts = unmerged_paths(repo)?;
    if !conflicts.is_empty() {
        return Ok(HistoryMutationOutcome::Conflict {
            conflict_paths: conflicts,
        });
    }
    Err(GitError::CommandFailed {
        command: label,
        status: output.status.code(),
        stderr: redact_sensitive_text(&String::from_utf8_lossy(&output.stderr)),
    })
}

fn unmerged_paths(repo: &GitCliRepo) -> Result<Vec<String>, GitError> {
    let out = run_git(repo, &["diff", "--name-only", "--diff-filter=U"], "git diff -U")?;
    Ok(out
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

fn run_git(repo: &GitCliRepo, args: &[&str], label: &'static str) -> Result<String, GitError> {
    let mut cmd = Command::new("git");
    hide_console_window(&mut cmd);
    inject_safe_isolation(&mut cmd, repo);
    let output = cmd
        .current_dir(repo.worktree_dir())
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .map_err(|err| GitError::CommandFailed {
            command: label,
            status: None,
            stderr: redact_sensitive_text(&err.to_string()),
        })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: label,
            status: output.status.code(),
            stderr: redact_sensitive_text(&String::from_utf8_lossy(&output.stderr)),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Stages exactly one diff hunk into the Git index without touching sibling hunks in the same file.
///
/// Generates a zero-context unified diff (`-U0`) so `git apply --cached --unidiff-zero` applies
/// only the selected hunk, matching first by `(removed_lines, added_lines)` and falling back to
/// `hunk_index`.
pub fn stage_single_hunk(
    repo: &GitCliRepo,
    rel_path: &str,
    hunk_index: usize,
    removed_lines: &[String],
    added_lines: &[String],
) -> Result<(), GitError> {
    let trimmed = rel_path.trim().replace('\\', "/");
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.starts_with('-') {
        return Err(GitError::CommandFailed {
            command: "git stage hunk",
            status: None,
            stderr: "invalid relative path".to_owned(),
        });
    }
    let full_diff = run_git(
        repo,
        &["diff", "-U0", "--no-ext-diff", "--no-color", "--", &trimmed],
        "git diff -U0",
    )?;
    let patch = extract_matching_hunk_patch(&full_diff, hunk_index, removed_lines, added_lines)
        .ok_or_else(|| GitError::CommandFailed {
            command: "git stage hunk",
            status: None,
            stderr: "requested hunk not found in working tree diff".to_owned(),
        })?;
    apply_cached_patch(repo, &patch)
}

fn extract_matching_hunk_patch(
    full_diff: &str,
    hunk_index: usize,
    removed_lines: &[String],
    added_lines: &[String],
) -> Option<String> {
    let mut header = Vec::new();
    let mut hunks: Vec<Vec<&str>> = Vec::new();
    for line in full_diff.lines() {
        if line.starts_with("@@ ") {
            hunks.push(vec![line]);
        } else if let Some(current) = hunks.last_mut() {
            current.push(line);
        } else {
            header.push(line);
        }
    }
    if hunks.is_empty() {
        return None;
    }
    let selected = hunks
        .iter()
        .find(|lines| hunk_body_matches(lines, removed_lines, added_lines))
        .or_else(|| hunks.get(hunk_index))?;
    let mut out = String::new();
    for line in header.iter().chain(selected.iter()) {
        out.push_str(line);
        out.push('\n');
    }
    Some(out)
}

fn hunk_body_matches(hunk: &[&str], removed_lines: &[String], added_lines: &[String]) -> bool {
    let mut rem = Vec::new();
    let mut add = Vec::new();
    for line in hunk.iter().skip(1) {
        if let Some(rest) = line.strip_prefix('-') {
            rem.push(rest);
        } else if let Some(rest) = line.strip_prefix('+') {
            add.push(rest);
        }
    }
    let rem_eq = rem.len() == removed_lines.len()
        && rem.iter().zip(removed_lines).all(|(a, b)| *a == b.as_str());
    let add_eq = add.len() == added_lines.len()
        && add.iter().zip(added_lines).all(|(a, b)| *a == b.as_str());
    rem_eq && add_eq
}

fn apply_cached_patch(repo: &GitCliRepo, patch: &str) -> Result<(), GitError> {
    use std::io::Write;
    use std::process::Stdio;

    let mut cmd = Command::new("git");
    hide_console_window(&mut cmd);
    let mut child = cmd
        .current_dir(repo.worktree_dir())
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["apply", "--cached", "--unidiff-zero", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| GitError::CommandFailed {
            command: "git apply --cached",
            status: None,
            stderr: redact_sensitive_text(&err.to_string()),
        })?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(patch.as_bytes())
            .map_err(|err| GitError::CommandFailed {
                command: "git apply --cached",
                status: None,
                stderr: redact_sensitive_text(&err.to_string()),
            })?;
    }
    let output = child.wait_with_output().map_err(|err| GitError::CommandFailed {
        command: "git apply --cached",
        status: None,
        stderr: redact_sensitive_text(&err.to_string()),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: "git apply --cached",
            status: output.status.code(),
            stderr: redact_sensitive_text(&String::from_utf8_lossy(&output.stderr)),
        });
    }
    Ok(())
}
