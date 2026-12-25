// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-trim Git porcelain v1/v2 parsers and non-blocking generation-fenced refresh tickets.

use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use kode_core::workspace::GitFileStatus;

use super::GitChangedFile;

/// Monotonic ticket tagging one asynchronous Git status refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct GitRefreshTicket(pub(crate) u64);

/// Completed background Git status payload returned to the UI frame poll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AsyncGitSnapshot {
    pub(crate) ticket: GitRefreshTicket,
    pub(crate) branch: String,
    pub(crate) changed_files: Vec<GitChangedFile>,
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

/// Parses `git status --porcelain=v2 -z` NUL-delimited bytes immune to spaces and quoting.
pub(crate) fn parse_changed_files_porcelain_z(bytes: &[u8]) -> Vec<GitChangedFile> {
    let mut files = Vec::new();
    let mut records = bytes.split(|&b| b == 0).filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        let Ok(text) = std::str::from_utf8(record) else {
            continue;
        };
        let mut chars = text.chars();
        match chars.next() {
            Some('1') => {
                // `1 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>`
                if let Some((xy, path)) = parse_v2_fields(text, 8) {
                    files.push(GitChangedFile {
                        path: path.to_string(),
                        status: status_from_xy(xy),
                    });
                }
            }
            Some('2') => {
                // `2 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <X><score> <path>\0<origPath>\0`
                let _orig = records.next();
                if let Some((xy, path)) = parse_v2_fields(text, 9) {
                    files.push(GitChangedFile {
                        path: path.to_string(),
                        status: status_from_xy(xy),
                    });
                }
            }
            Some('u') => {
                // `u <XY> <sub> <m1> <m2> <m3> <mW> <h1> <h2> <h3> <path>`
                if let Some((_, path)) = parse_v2_fields(text, 10) {
                    files.push(GitChangedFile {
                        path: path.to_string(),
                        status: GitFileStatus::Conflict,
                    });
                }
            }
            Some('?') => {
                if let Some(path) = text.get(2..) {
                    files.push(GitChangedFile {
                        path: path.to_string(),
                        status: GitFileStatus::Untracked,
                    });
                }
            }
            Some('!') => {
                if let Some(path) = text.get(2..) {
                    files.push(GitChangedFile {
                        path: path.to_string(),
                        status: GitFileStatus::Ignored,
                    });
                }
            }
            _ => {}
        }
    }
    files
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

/// Spawns a single non-blocking background Git status worker tagged with `ticket`.
pub(crate) fn spawn_async_status(
    root: PathBuf,
    ticket: GitRefreshTicket,
    on_done: impl Fn() + Send + 'static,
) -> Option<Receiver<Result<AsyncGitSnapshot, (GitRefreshTicket, String)>>> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("kode-git-status".to_owned())
        .spawn(move || {
            let result = fetch_status_v2(&root, ticket).map_err(|err| (ticket, err));
            let _ = tx.send(result);
            on_done();
        })
        .ok()?;
    Some(rx)
}

fn fetch_status_v2(root: &PathBuf, ticket: GitRefreshTicket) -> Result<AsyncGitSnapshot, String> {
    let branch_out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["branch", "--show-current"])
        .output()
        .map_err(|e| format!("git branch spawn failed: {e}"))?;
    let branch = if branch_out.status.success() {
        let raw = String::from_utf8_lossy(&branch_out.stdout);
        let trimmed = raw.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            String::from("detached")
        } else {
            trimmed.to_string()
        }
    } else {
        return Err(String::from("Git branch refresh failed"));
    };

    let status_out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain=v2", "-z", "--untracked-files=all"])
        .output()
        .map_err(|e| format!("git status spawn failed: {e}"))?;
    if !status_out.status.success() {
        return Err(String::from("Git status refresh failed"));
    }
    Ok(AsyncGitSnapshot {
        ticket,
        branch,
        changed_files: parse_changed_files_porcelain_z(&status_out.stdout),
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
    fn porcelain_v2_z_parses_modified_untracked_and_rename() {
        let raw = b"1 .M N... 100644 100644 100644 aaa bbb src/hello world.rs\0\
2 R. N... 100644 100644 100644 aaa bbb R100 src/new.rs\0src/old.rs\0\
? untracked.txt\0";
        let files = parse_changed_files_porcelain_z(raw);
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].path, "src/hello world.rs");
        assert_eq!(files[0].status, GitFileStatus::Modified);
        assert_eq!(files[1].path, "src/new.rs");
        assert_eq!(files[1].status, GitFileStatus::Modified);
        assert_eq!(files[2].path, "untracked.txt");
        assert_eq!(files[2].status, GitFileStatus::Untracked);
    }
}
