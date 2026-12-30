// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded `git reflog` reader and parser supporting recovery checkout and branch creation.

use crate::git::isolation::{GitCommandIsolation, GitOpKind};
use crate::git::{GitCliRepo, GitError};
use crate::redact_sensitive_text;

/// Default maximum number of reflog entries displayed in the recovery tab.
pub const DEFAULT_REFLOG_LIMIT: usize = 50;

/// One parsed entry from `git reflog show --format=%H%x1f%h%x1f%gd%x1f%gs%x1f%ci`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReflogEntry {
    pub oid: String,
    pub short_oid: String,
    pub selector: String,
    pub action: String,
    pub subject: String,
    pub timestamp: String,
}

/// Parses unit-separator-delimited `git reflog show` stdout into typed recovery rows.
///
/// Uses ASCII `\x1f` between fields so subjects containing pipes, colons, spaces, or Unicode
/// text are preserved verbatim without fragile delimiter splitting.
#[must_use]
pub fn parse_reflog_output(stdout: &str) -> Vec<ReflogEntry> {
    let mut entries = Vec::new();
    for raw_line in stdout.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(5, '\u{1f}');
        let (Some(oid), Some(short_oid), Some(selector), Some(gs), Some(raw_time)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            continue;
        };
        if oid.trim().is_empty() {
            continue;
        }
        let (action, subject) = match gs.split_once(": ") {
            Some((act, msg)) => (act.trim().to_owned(), msg.trim().to_owned()),
            None => (gs.trim().to_owned(), String::new()),
        };
        entries.push(ReflogEntry {
            oid: oid.trim().to_owned(),
            short_oid: short_oid.trim().to_owned(),
            selector: selector.trim().to_owned(),
            action,
            subject,
            timestamp: compact_timestamp(raw_time.trim()),
        });
    }
    entries
}

/// Loads up to `limit` (clamped to `1..=500`) real `HEAD` reflog entries from `repo`.
///
/// Unborn repositories with no commits yet return an empty list instead of an error.
pub fn load_reflog(repo: &GitCliRepo, limit: usize) -> Result<Vec<ReflogEntry>, GitError> {
    let count = limit.clamp(1, 500);
    let count_arg = format!("-n{count}");
    let output = GitCommandIsolation::build_command(
        GitOpKind::ReadOnly,
        repo,
        false,
        [
            "reflog",
            "show",
            &count_arg,
            "--format=%H%x1f%h%x1f%gd%x1f%gs%x1f%ci",
            "HEAD",
        ],
    )?
    .env("GIT_OPTIONAL_LOCKS", "0")
    .env("GIT_TERMINAL_PROMPT", "0")
    .output()
    .map_err(|err| GitError::CommandFailed {
        command: "git reflog",
        status: None,
        stderr: redact_sensitive_text(&err.to_string()),
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("does not have any commits")
            || lower.contains("unknown revision")
            || lower.contains("bad default revision")
        {
            return Ok(Vec::new());
        }
        return Err(GitError::CommandFailed {
            command: "git reflog",
            status: output.status.code(),
            stderr: redact_sensitive_text(stderr.trim()),
        });
    }
    Ok(parse_reflog_output(&String::from_utf8_lossy(&output.stdout)))
}

/// Formats `%ci` (`YYYY-MM-DD HH:MM:SS +0800`) into compact `YYYY-MM-DD HH:MM`.
fn compact_timestamp(raw: &str) -> String {
    let mut tokens = raw.split_whitespace();
    let date = tokens.next().unwrap_or(raw);
    let time = tokens.next().unwrap_or("");
    let hhmm = time.get(0..5).unwrap_or("");
    if date.len() >= 10 && !hhmm.is_empty() {
        format!("{} {hhmm}", &date[0..10])
    } else if date.len() >= 10 {
        date[0..10].to_owned()
    } else {
        date.to_owned()
    }
}
