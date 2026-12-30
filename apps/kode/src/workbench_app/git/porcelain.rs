// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-trim Git porcelain v1/v2 parsers and non-blocking generation-fenced refresh tickets.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use kode_core::workspace::GitFileStatus;
use kode_git::SharedGitService;

use super::{CommitMetadata, GitChangedFile, WakeCallback};

/// Parsed result of a single NUL-delimited `git status --porcelain=v2 -z -b` pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ParsedPorcelainSnapshot {
    pub(crate) branch: String,
    pub(crate) upstream: Option<String>,
    pub(crate) ahead: u64,
    pub(crate) behind: u64,
    pub(crate) is_unborn: bool,
    pub(crate) changed_files: Vec<GitChangedFile>,
}

/// Monotonic ticket tagging one asynchronous Git status refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct GitRefreshTicket(pub(crate) u64);

/// Completed background Git snapshot returned to the UI frame poll.
///
/// A single worker coalesces status, branch, and commit metadata so one revision-fenced payload
/// updates the whole Git projection atomically (no interleaved half-refreshed states).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AsyncGitSnapshot {
    pub(crate) ticket: GitRefreshTicket,
    /// Worktree root captured at spawn; stale results from a previous project are discarded.
    pub(crate) repo_root: PathBuf,
    pub(crate) branch: String,
    pub(crate) changed_files: Vec<GitChangedFile>,
    pub(crate) metadata: CommitMetadata,
}

/// Parses porcelain v1 status output WITHOUT trimming leading spaces from the first line.
#[cfg(test)]
pub(crate) fn parse_changed_files_v1(status: &str) -> Vec<GitChangedFile> {
    status
        .lines()
        .filter_map(|line| {
            let line = line.trim_end_matches('\r');
            let code = line.get(..2)?;
            let raw_path = line.get(3..)?.trim_end();
            if raw_path.is_empty() {
                return None;
            }
            let path = raw_path
                .rsplit_once(" -> ")
                .map_or(raw_path, |(_, destination)| destination);
            let status = match code {
                "??" => GitFileStatus::Untracked,
                "!!" => GitFileStatus::Ignored,
                "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU" => GitFileStatus::Conflict,
                _ if code.contains('D') => GitFileStatus::Deleted,
                _ if code.contains('A') => GitFileStatus::Added,
                _ => GitFileStatus::Modified,
            };
            Some(GitChangedFile {
                path: path.to_string(),
                status,
            })
        })
        .collect()
}

/// Parses `git status --porcelain=v2 -z -b` bytes into branch headers and changed entries.
pub(crate) fn parse_porcelain_v2_z_snapshot(bytes: &[u8]) -> ParsedPorcelainSnapshot {
    let mut snapshot = ParsedPorcelainSnapshot {
        branch: String::from("detached"),
        ..ParsedPorcelainSnapshot::default()
    };
    let mut records = bytes.split(|&b| b == 0).filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        let Ok(text) = std::str::from_utf8(record) else {
            continue;
        };
        if let Some(header) = text.strip_prefix("# ") {
            parse_branch_header_v2(header, &mut snapshot);
            continue;
        }
        let mut chars = text.chars();
        match chars.next() {
            Some('1') => {
                if let Some((xy, path)) = parse_v2_fields(text, 8) {
                    snapshot.changed_files.push(GitChangedFile {
                        path: path.to_string(),
                        status: status_from_xy(xy),
                    });
                }
            }
            Some('2') => {
                let _orig = records.next();
                if let Some((xy, path)) = parse_v2_fields(text, 9) {
                    snapshot.changed_files.push(GitChangedFile {
                        path: path.to_string(),
                        status: status_from_xy(xy),
                    });
                }
            }
            Some('u') => {
                if let Some((_, path)) = parse_v2_fields(text, 10) {
                    snapshot.changed_files.push(GitChangedFile {
                        path: path.to_string(),
                        status: GitFileStatus::Conflict,
                    });
                }
            }
            Some('?') => {
                if let Some(path) = text.get(2..)
                    && !path.is_empty()
                {
                    snapshot.changed_files.push(GitChangedFile {
                        path: path.to_string(),
                        status: GitFileStatus::Untracked,
                    });
                }
            }
            Some('!') => {
                if let Some(path) = text.get(2..)
                    && !path.is_empty()
                {
                    snapshot.changed_files.push(GitChangedFile {
                        path: path.to_string(),
                        status: GitFileStatus::Ignored,
                    });
                }
            }
            _ => {}
        }
    }
    snapshot
}

fn parse_branch_header_v2(header: &str, snapshot: &mut ParsedPorcelainSnapshot) {
    if let Some(oid) = header.strip_prefix("branch.oid ") {
        snapshot.is_unborn = oid == "(initial)";
    } else if let Some(head) = header.strip_prefix("branch.head ") {
        snapshot.branch = if head == "(detached)" || head.is_empty() {
            String::from("detached")
        } else {
            head.to_owned()
        };
    } else if let Some(upstream) = header.strip_prefix("branch.upstream ") {
        snapshot.upstream = (!upstream.is_empty()).then(|| upstream.to_owned());
    } else if let Some(ab) = header.strip_prefix("branch.ab ") {
        for part in ab.split_whitespace() {
            if let Some(a) = part.strip_prefix('+') {
                snapshot.ahead = a.parse().unwrap_or(0);
            } else if let Some(b) = part.strip_prefix('-') {
                snapshot.behind = b.parse().unwrap_or(0);
            }
        }
    }
}

/// Parses `git status --porcelain=v2 -z` entries without headers (convenience helper for tests).
#[cfg(test)]
pub(crate) fn parse_changed_files_porcelain_z(bytes: &[u8]) -> Vec<GitChangedFile> {
    parse_porcelain_v2_z_snapshot(bytes).changed_files
}

fn parse_v2_fields(record: &str, path_field_index: usize) -> Option<(&str, &str)> {
    let mut parts = record.splitn(path_field_index + 1, ' ');
    let _tag = parts.next()?;
    let xy = parts.next()?;
    let mut path = "";
    for _ in 2..=path_field_index {
        path = parts.next()?;
    }
    (!path.is_empty()).then_some((xy, path))
}

fn status_from_xy(xy: &str) -> GitFileStatus {
    if matches!(xy, "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU") {
        GitFileStatus::Conflict
    } else if xy.contains('D') {
        GitFileStatus::Deleted
    } else if xy.contains('A') {
        GitFileStatus::Added
    } else {
        GitFileStatus::Modified
    }
}

/// Spawns a single non-blocking background Git snapshot worker tagged with `ticket`.
///
/// The worker computes status + branch + commit metadata together and always invokes `wake`
/// after publishing so the UI is guaranteed a repaint even for coalesced reruns.
pub(super) type AsyncSnapshotWorker = (
    Receiver<Result<AsyncGitSnapshot, (GitRefreshTicket, String)>>,
    JoinHandle<()>,
);

pub(crate) fn spawn_async_snapshot(
    root: PathBuf,
    service: Option<Arc<SharedGitService>>,
    ticket: GitRefreshTicket,
    cancel: Arc<AtomicBool>,
    wake: WakeCallback,
) -> Option<AsyncSnapshotWorker> {
    let (tx, rx) = mpsc::channel();
    let join = thread::Builder::new()
        .name("kode-git-status".to_owned())
        .spawn(move || {
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let result =
                fetch_full_snapshot(&root, service.as_deref(), ticket).map_err(|err| (ticket, err));
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let _ = tx.send(result);
            wake.call();
        })
        .ok()?;
    Some((rx, join))
}

/// Executes a single `porcelain=v2 -z -b` status command and records it to `service`.
pub(crate) fn fetch_and_record_status_v2(
    root: &std::path::Path,
    service: Option<&SharedGitService>,
) -> Result<(ParsedPorcelainSnapshot, u64), String> {
    let started = Instant::now();
    let status_out = super::exec_worker::execute_git(
        root,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "-b",
            "--untracked-files=all",
        ],
        false,
    )
    .map_err(|e| format!("git status spawn failed: {e}"))?;
    let duration_ms = started.elapsed().as_millis() as u64;
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    if let Some(svc) = service {
        svc.record_console(
            timestamp_ms,
            "git status --porcelain=v2 -z -b --untracked-files=all",
            duration_ms,
            status_out.exit_code,
            &status_out.stderr_redacted,
        );
    }
    if !status_out.success {
        return Err(String::from("Git status refresh failed"));
    }
    Ok((
        parse_porcelain_v2_z_snapshot(&status_out.stdout),
        duration_ms,
    ))
}

fn fetch_full_snapshot(
    root: &std::path::Path,
    service: Option<&SharedGitService>,
    ticket: GitRefreshTicket,
) -> Result<AsyncGitSnapshot, String> {
    // Status + branch from one porcelain pass; commit metadata from a bounded capture. Both run on
    // this worker thread so the UI thread never waits on a Git subprocess.
    let (parsed, _) = fetch_and_record_status_v2(root, service)?;
    let repo = kode_git::GitCliRepo::open(root)
        .map_err(|err| format!("Git repository open failed: {err}"))?;
    let metadata = super::async_state::capture_commit_metadata(&repo);
    let branch = metadata.branch_label.clone().unwrap_or(parsed.branch);
    Ok(AsyncGitSnapshot {
        ticket,
        repo_root: root.to_path_buf(),
        branch,
        changed_files: parsed.changed_files,
        metadata,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D6 regression: leading space on first unstaged row `" M src/a.rs"` MUST NOT be trimmed.
    #[test]
    fn porcelain_v1_preserves_leading_space_on_first_unstaged_file() {
        let sample = " M src/a.rs\n?? b.rs\n";
        let files = parse_changed_files_v1(sample);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "src/a.rs");
        assert_eq!(files[0].status, GitFileStatus::Modified);
        assert_eq!(files[1].path, "b.rs");
        assert_eq!(files[1].status, GitFileStatus::Untracked);
    }

    #[test]
    fn porcelain_v2_z_edge_paths() {
        let raw = b"# branch.oid 0123456789abcdef0123456789abcdef01234567\0\
# branch.head main\0\
# branch.upstream origin/main\0\
# branch.ab +3 -2\0\
1 .M N... 100644 100644 100644 aaa bbb  leading space.rs\0\
2 R. N... 100644 100644 100644 aaa bbb R100 src/new name.rs\0src/old name.rs\0\
u UU N... 100644 100644 100644 100644 a1 b2 c3 src/conflict.rs\0\
? src/\xe4\xb8\xad\xe6\x96\x87 \"quoted\"/file (1).rs\0\
! target/debug.log\0";
        let snap = parse_porcelain_v2_z_snapshot(raw);
        assert_eq!(snap.branch, "main");
        assert_eq!(snap.upstream.as_deref(), Some("origin/main"));
        assert_eq!(snap.ahead, 3);
        assert_eq!(snap.behind, 2);
        assert!(!snap.is_unborn);
        assert_eq!(snap.changed_files.len(), 5);
        assert_eq!(snap.changed_files[0].path, " leading space.rs");
        assert_eq!(snap.changed_files[0].status, GitFileStatus::Modified);
        assert_eq!(snap.changed_files[1].path, "src/new name.rs");
        assert_eq!(snap.changed_files[2].path, "src/conflict.rs");
        assert_eq!(snap.changed_files[2].status, GitFileStatus::Conflict);
        assert_eq!(
            snap.changed_files[3].path,
            "src/中文 \"quoted\"/file (1).rs"
        );
        assert_eq!(snap.changed_files[3].status, GitFileStatus::Untracked);
        assert_eq!(snap.changed_files[4].path, "target/debug.log");
        assert_eq!(snap.changed_files[4].status, GitFileStatus::Ignored);

        let detached = b"# branch.oid (initial)\0# branch.head (detached)\0";
        let ds = parse_porcelain_v2_z_snapshot(detached);
        assert!(ds.is_unborn);
        assert_eq!(ds.branch, "detached");
        assert!(parse_changed_files_porcelain_z(raw).len() == 5);
    }
}
