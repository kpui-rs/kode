// @author kongweiguang
#![deny(unsafe_code)]

//! Graded per-operation timeouts and safe child-process termination for Git CLI calls.
//!
//! Prevents hung credential helpers, locked filesystems, or huge status scans from
//! stalling background worker threads indefinitely.

use std::path::Path;
use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

use super::super::error::GitError;

/// Maximum runtime for `git status` and general read queries (`30 s`).
pub const GIT_STATUS_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum runtime for fast object/ref reads (`show`, `diff-tree`, `rev-parse`, `for-each-ref`).
pub const GIT_SHOW_TIMEOUT: Duration = Duration::from_secs(10);
/// Maximum runtime for `git commit` because user hooks may execute tests or linters (`10 min`).
pub const GIT_COMMIT_TIMEOUT: Duration = Duration::from_secs(600);
/// Maximum runtime for network or multi-step operations (`fetch`, `pull`, `push`, `merge`, `rebase`).
pub const GIT_OPERATION_TIMEOUT: Duration = Duration::from_secs(600);

/// Selects the graded timeout matching a Git command label.
#[must_use]
pub fn timeout_for_command(command_name: &str) -> Duration {
    let lower = command_name.to_ascii_lowercase();
    if lower.contains("commit") {
        GIT_COMMIT_TIMEOUT
    } else if lower.contains("fetch")
        || lower.contains("pull")
        || lower.contains("push")
        || lower.contains("merge")
        || lower.contains("rebase")
    {
        GIT_OPERATION_TIMEOUT
    } else if lower.contains("show")
        || lower.contains("diff-tree")
        || lower.contains("rev-parse")
        || lower.contains("for-each-ref")
        || lower.contains("cat-file")
    {
        GIT_SHOW_TIMEOUT
    } else {
        GIT_STATUS_TIMEOUT
    }
}

/// Waits for `child` up to `timeout`, killing and reaping it if the deadline expires.
pub(super) fn wait_with_timeout(
    child: &mut Child,
    directory: &Path,
    timeout: Duration,
    command_name: &'static str,
) -> Result<ExitStatus, GitError> {
    let started = Instant::now();
    let mut sleep_ms = 2_u64;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(GitError::CommandFailed {
                        command: command_name,
                        status: None,
                        stderr: format!(
                            "Git command timed out after {:.1}s",
                            timeout.as_secs_f64()
                        ),
                    });
                }
                std::thread::sleep(Duration::from_millis(sleep_ms));
                sleep_ms = (sleep_ms * 2).min(10);
            }
            Err(error) => {
                return Err(GitError::Io {
                    operation: "wait for Git",
                    path: directory.to_path_buf(),
                    message: error.to_string(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn graded_timeouts_match_command_categories() {
        assert_eq!(timeout_for_command("git status --porcelain=v2"), GIT_STATUS_TIMEOUT);
        assert_eq!(timeout_for_command("git show --no-patch"), GIT_SHOW_TIMEOUT);
        assert_eq!(timeout_for_command("git diff-tree --numstat"), GIT_SHOW_TIMEOUT);
        assert_eq!(timeout_for_command("git commit"), GIT_COMMIT_TIMEOUT);
        assert_eq!(timeout_for_command("git fetch --prune"), GIT_OPERATION_TIMEOUT);
    }

    #[test]
    fn wait_with_timeout_kills_stalled_child_process() {
        #[cfg(windows)]
        let mut cmd = {
            let mut c = Command::new("cmd");
            c.args(["/C", "ping -n 6 127.0.0.1 >nul"]);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = Command::new("sleep");
            c.arg("5");
            c
        };
        let mut child = cmd.spawn().unwrap_or_else(|e| panic!("spawn failed: {e}"));
        let err = wait_with_timeout(
            &mut child,
            Path::new("."),
            Duration::from_millis(80),
            "git status",
        )
        .expect_err("stalled child must time out");
        match err {
            GitError::CommandFailed { stderr, .. } => {
                assert!(stderr.contains("timed out"), "unexpected stderr: {stderr}");
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }
}
