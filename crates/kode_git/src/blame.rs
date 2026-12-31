// @author kongweiguang
#![deny(unsafe_code)]

//! Live `git blame --porcelain --contents -` parsing and `O(affected)` line-shift interpolation.

use std::collections::BTreeMap;
use std::io::Write;
use std::process::Stdio;
use std::sync::Arc;

use crate::{GitCliRepo, GitError, GitObjectId, ObjectFormat, redact_sensitive_text};

/// Automatic inline EOL blame file-size guard (`4 MiB`).
pub const MAX_BLAME_FILE_BYTES: usize = 4 * 1024 * 1024;
/// Automatic inline EOL blame line-count guard (`20,000` lines).
pub const MAX_BLAME_LINES: usize = 20_000;
/// Idle debounce window before recomputing full blame asynchronously (`1,000 ms`).
pub const BLAME_IDLE_REFRESH_MS: u64 = 1_000;
/// All-zero SHA-1 OID marking uncommitted local edits.
const ZERO_OID_HEX: &str = "0000000000000000000000000000000000000000";

/// Blame attribution for one 1-based physical line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameLineInfo {
    pub oid: GitObjectId,
    pub author: Arc<str>,
    pub author_time_secs: i64,
    pub summary: Arc<str>,
}

impl BlameLineInfo {
    /// Constructs a synthetic uncommitted placeholder for freshly inserted lines.
    #[must_use]
    pub fn uncommitted() -> Self {
        let oid =
            GitObjectId::parse(ZERO_OID_HEX.to_owned(), ObjectFormat::Sha1).unwrap_or_else(|_| {
                // Static constant is guaranteed valid 40-hex SHA-1.
                unreachable!("invalid static zero OID")
            });
        Self {
            oid,
            author: Arc::from("You (uncommitted)"),
            author_time_secs: 0,
            summary: Arc::from("Not Committed Yet"),
        }
    }

    /// Returns `true` when the line represents unsaved or uncommitted local edits.
    #[must_use]
    pub fn is_uncommitted(&self) -> bool {
        self.oid.as_str().bytes().all(|b| b == b'0')
    }
}

/// Revision- and generation-gated blame cache supporting instant line-shift interpolation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveBlameCache {
    pub base_doc_rev: u64,
    pub base_repo_gen: u64,
    pub lines: Vec<BlameLineInfo>,
    pub idle_timer_gen: u64,
}

impl LiveBlameCache {
    /// Creates a new live blame cache from a fresh porcelain computation.
    #[must_use]
    pub fn new(base_doc_rev: u64, base_repo_gen: u64, lines: Vec<BlameLineInfo>) -> Self {
        Self {
            base_doc_rev,
            base_repo_gen,
            lines,
            idle_timer_gen: 1,
        }
    }

    /// Returns attribution for a 1-based line number.
    #[must_use]
    pub fn line(&self, line_1based: usize) -> Option<&BlameLineInfo> {
        line_1based
            .checked_sub(1)
            .and_then(|idx| self.lines.get(idx))
    }

    /// Performs immediate `O(affected)` line-shift interpolation when lines are inserted/deleted.
    ///
    /// Inserted lines are marked `You (uncommitted)` and `idle_timer_gen` advances so any
    /// in-flight background blame computation targeting an older edit generation is dropped.
    pub fn apply_line_edit(
        &mut self,
        edit_line_1based: usize,
        deleted_lines: usize,
        inserted_lines: usize,
    ) {
        let start_idx = edit_line_1based.saturating_sub(1).min(self.lines.len());
        let end_idx = start_idx
            .saturating_add(deleted_lines)
            .min(self.lines.len());
        let replacements = std::iter::repeat_with(BlameLineInfo::uncommitted).take(inserted_lines);
        self.lines.splice(start_idx..end_idx, replacements);
        self.idle_timer_gen = self.idle_timer_gen.saturating_add(1);
    }

    /// Swaps in an async recomputed blame result only if `expected_gen` still matches `idle_timer_gen`.
    pub fn replace_if_current(
        &mut self,
        expected_gen: u64,
        new_doc_rev: u64,
        new_repo_gen: u64,
        new_lines: Vec<BlameLineInfo>,
    ) -> bool {
        if expected_gen != self.idle_timer_gen {
            return false;
        }
        self.base_doc_rev = new_doc_rev;
        self.base_repo_gen = new_repo_gen;
        self.lines = new_lines;
        true
    }
}

/// Checks whether a document is within automatic blame size and line bounds.
#[must_use]
pub fn within_auto_blame_limits(contents: &str) -> bool {
    contents.len() <= MAX_BLAME_FILE_BYTES && contents.lines().count() <= MAX_BLAME_LINES
}

/// Runs `git blame --porcelain --contents -` feeding live unsaved editor bytes via stdin.
pub fn compute_blame_with_contents(
    repo: &GitCliRepo,
    rel_path: &str,
    contents: &str,
    use_ignore_revs: bool,
) -> Result<Vec<BlameLineInfo>, GitError> {
    if !within_auto_blame_limits(contents) {
        return Err(GitError::OutputTooLarge {
            command: "blame",
            stream: "stdin",
            limit: MAX_BLAME_FILE_BYTES as u64,
            status: None,
            stderr: "file exceeds automatic blame limits (4 MiB / 20,000 lines)".to_owned(),
        });
    }
    let mut cmd = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::ReadOnly,
        repo,
        false,
        ["blame", "--porcelain"],
    )?;
    let ignore_file = repo.worktree_dir().join(".git-blame-ignore-revs");
    if use_ignore_revs && ignore_file.is_file() {
        cmd.arg("--ignore-revs-file").arg(&ignore_file);
    }
    cmd.args(["--contents", "-", "--", rel_path])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|err| GitError::GitUnavailable {
        message: err.to_string(),
    })?;
    // Stream stdin on a dedicated writer thread so large inputs (> OS pipe buffer)
    // never deadlock waiting on child stdout/stderr draining in wait_with_output().
    let writer_handle = child.stdin.take().map(|mut stdin| {
        let payload = contents.as_bytes().to_vec();
        std::thread::Builder::new()
            .name("kode-blame-stdin".to_owned())
            .spawn(move || {
                let _ = stdin.write_all(&payload);
                drop(stdin);
            })
            .ok()
    });
    let output = child
        .wait_with_output()
        .map_err(|err| GitError::GitUnavailable {
            message: err.to_string(),
        })?;
    if let Some(Some(handle)) = writer_handle {
        let _ = handle.join();
    }
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: "blame",
            status: output.status.code(),
            stderr: redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim()),
        });
    }
    Ok(parse_blame_porcelain(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

/// Parses `git blame --porcelain` stdout into ordered 1-based [`BlameLineInfo`] entries.
#[must_use]
pub fn parse_blame_porcelain(raw: &str) -> Vec<BlameLineInfo> {
    let mut meta: BTreeMap<String, (Arc<str>, i64, Arc<str>)> = BTreeMap::new();
    let mut out = Vec::new();
    let mut active_oid = String::new();
    let mut active_author: Arc<str> = Arc::from("");
    let mut active_time = 0_i64;
    let mut active_summary: Arc<str> = Arc::from("");

    for line in raw.lines() {
        if let Some(content) = line.strip_prefix('\t') {
            let _ = content;
            if let Ok(oid) = parse_blame_oid(&active_oid) {
                let entry = meta.entry(active_oid.clone()).or_insert_with(|| {
                    (
                        Arc::clone(&active_author),
                        active_time,
                        Arc::clone(&active_summary),
                    )
                });
                out.push(BlameLineInfo {
                    oid,
                    author: Arc::clone(&entry.0),
                    author_time_secs: entry.1,
                    summary: Arc::clone(&entry.2),
                });
            }
            continue;
        }
        if let Some(val) = line.strip_prefix("author ") {
            active_author = Arc::from(val);
        } else if let Some(val) = line.strip_prefix("author-time ") {
            active_time = val.parse::<i64>().unwrap_or(0);
        } else if let Some(val) = line.strip_prefix("summary ") {
            active_summary = Arc::from(val);
        } else if let Some(first) = line.split_whitespace().next()
            && (first.len() == 40 || first.len() == 64)
            && first.bytes().all(|b| b.is_ascii_hexdigit())
        {
            active_oid = first.to_ascii_lowercase();
            if let Some(cached) = meta.get(&active_oid) {
                active_author = Arc::clone(&cached.0);
                active_time = cached.1;
                active_summary = Arc::clone(&cached.2);
            } else {
                active_author = Arc::from("");
                active_time = 0;
                active_summary = Arc::from("");
            }
        }
    }
    out
}

/// Parses a 40-char SHA-1 or 64-char SHA-256 hex string into a validated [`GitObjectId`].
pub fn parse_commit_oid(hex: &str) -> Result<GitObjectId, GitError> {
    parse_blame_oid(hex)
}

fn parse_blame_oid(hex: &str) -> Result<GitObjectId, GitError> {
    let format = if hex.len() == 64 {
        ObjectFormat::Sha256
    } else {
        ObjectFormat::Sha1
    };
    GitObjectId::parse(hex.to_owned(), format)
}

/// Resolves the first parent OID of `oid` (`None` for root commits with no parents).
///
/// Uses `git rev-list --parents -n 1` so root, standard, and merge commits resolve uniformly
/// without invoking `<oid>^`, which errors on initial commits.
pub fn resolve_commit_first_parent(
    repo: &GitCliRepo,
    oid: &str,
) -> Result<Option<GitObjectId>, GitError> {
    let trimmed = oid.trim().to_ascii_lowercase();
    let parsed = parse_blame_oid(&trimmed)?;
    if parsed.as_str().bytes().all(|b| b == b'0') {
        return Err(GitError::CommandFailed {
            command: "rev-list",
            status: None,
            stderr: format!("invalid or zero commit OID: {trimmed}"),
        });
    }
    let mut cmd = crate::git::isolation::GitCommandIsolation::build_command(
        crate::git::isolation::GitOpKind::ReadOnly,
        repo,
        false,
        ["rev-list", "--parents", "-n", "1", parsed.as_str()],
    )?;
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let output = cmd.output().map_err(|err| GitError::GitUnavailable {
        message: err.to_string(),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: "rev-list",
            status: output.status.code(),
            stderr: redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim()),
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut parts = stdout.split_whitespace();
    let _commit = parts.next().ok_or_else(|| GitError::CommandFailed {
        command: "rev-list",
        status: output.status.code(),
        stderr: format!("commit {trimmed} produced no rev-list output"),
    })?;
    match parts.next() {
        Some(parent_hex) => parse_blame_oid(&parent_hex.to_ascii_lowercase()).map(Some),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn resolve_commit_first_parent_handles_root_child_and_invalid_oids() {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("kode-blame-parent-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let git = |args: &[&str]| -> String {
            let out = std::process::Command::new("git")
                .current_dir(&dir)
                .args(args)
                .output()
                .unwrap_or_else(|e| panic!("git: {e}"));
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        git(&["init", "-b", "main"]);
        git(&["config", "user.email", "t@example.com"]);
        git(&["config", "user.name", "Tester"]);
        fs::write(dir.join("a.rs"), "fn a() {}\n").unwrap_or_else(|e| panic!("write1: {e}"));
        git(&["add", "a.rs"]);
        git(&["commit", "--quiet", "-m", "root"]);
        let root_oid = git(&["rev-parse", "HEAD"]);
        fs::write(dir.join("a.rs"), "fn a() { let _ = 1; }\n").unwrap_or_else(|e| panic!("write2: {e}"));
        git(&["add", "a.rs"]);
        git(&["commit", "--quiet", "-m", "child"]);
        let child_oid = git(&["rev-parse", "HEAD"]);

        let repo = GitCliRepo::open(&dir).unwrap_or_else(|e| panic!("open repo: {e}"));
        assert_eq!(
            resolve_commit_first_parent(&repo, &root_oid).unwrap_or_else(|e| panic!("root: {e}")),
            None
        );
        let parent = resolve_commit_first_parent(&repo, &child_oid)
            .unwrap_or_else(|e| panic!("child: {e}"))
            .unwrap_or_else(|| panic!("expected parent"));
        assert_eq!(parent.as_str(), root_oid);
        assert!(resolve_commit_first_parent(&repo, ZERO_OID_HEX).is_err());
        assert!(resolve_commit_first_parent(&repo, "not-an-oid").is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
