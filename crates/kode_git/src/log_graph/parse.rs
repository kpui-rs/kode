// @author kongweiguang

//! Log record parsing and pinned traversal tip resolution for stable cross-page pagination.

use std::collections::BTreeSet;
use std::ffi::OsString;

use super::{GitLogFilter, GitOid};
use crate::git::{GitCliRepo, GitError, GitObjectId, ObjectFormat};

/// Raw parsed commit record before lane layout assignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawCommitRecord {
    /// Full validated commit OID.
    pub oid: GitOid,
    /// Full validated parent OIDs.
    pub parents: Vec<GitOid>,
    /// Author name.
    pub author: String,
    /// Author email.
    pub author_email: String,
    /// Unix timestamp in seconds.
    pub timestamp: i64,
    /// Display date string.
    pub date: String,
    /// Commit subject line.
    pub subject: String,
    /// Decorated refs attached to the commit.
    pub refs: Vec<String>,
}

/// Resolves immutable traversal tip commit OIDs so concurrent commits cannot shift `--skip`.
pub(super) fn resolve_pinned_tips(
    repo: &GitCliRepo,
    filter: &GitLogFilter,
) -> Result<Vec<GitOid>, GitError> {
    if let Some(branch) = filter
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let args = [
            OsString::from("rev-parse"),
            OsString::from("--verify"),
            OsString::from(format!("{branch}^{{commit}}")),
        ];
        let raw = repo.run_readonly_checked(&args, "git rev-parse --verify")?;
        let text = String::from_utf8_lossy(&raw).trim().to_owned();
        let oid = GitObjectId::parse(text, repo.object_format())?;
        return Ok(vec![oid]);
    }

    let format =
        "--format=%(refname)%1f%(objecttype)%1f%(objectname)%1f%(*objecttype)%1f%(*objectname)";
    let args = [OsString::from("for-each-ref"), OsString::from(format)];
    let raw = repo.run_readonly_checked(&args, "git for-each-ref")?;
    let text = String::from_utf8_lossy(&raw);
    let mut unique = parse_pinned_tip_lines(&text, repo.object_format())?;
    if let Some(head) = repo.head_oid()? {
        unique.insert(head);
    }
    Ok(unique.into_iter().collect())
}

/// Parses unit-separator delimited `git for-each-ref` lines and fails closed on malformed rows.
pub(super) fn parse_pinned_tip_lines(
    text: &str,
    format: ObjectFormat,
) -> Result<BTreeSet<GitOid>, GitError> {
    let mut unique = BTreeSet::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\x1f').collect();
        if fields.len() != 5 {
            return Err(GitError::InvalidGitOutput {
                command: "git for-each-ref",
            });
        }
        let ref_name = fields[0];
        if ref_name.starts_with("refs/notes/") || ref_name.starts_with("refs/bisect/") {
            continue;
        }
        let oid_str = if fields[1] == "commit" {
            Some(fields[2].trim())
        } else if fields[3] == "commit" {
            Some(fields[4].trim())
        } else {
            None
        };
        if let Some(raw_oid) = oid_str {
            if raw_oid.is_empty() {
                return Err(GitError::InvalidGitOutput {
                    command: "git for-each-ref",
                });
            }
            let oid = GitObjectId::parse(raw_oid.to_owned(), format)?;
            unique.insert(oid);
        }
    }
    Ok(unique)
}

/// Parses unit-separator/record-separator delimited `git log` output safely.
pub(super) fn parse_log_records(
    raw: &str,
    format: ObjectFormat,
) -> Result<Vec<RawCommitRecord>, GitError> {
    let mut records = Vec::new();
    for entry in raw.split('\x1e') {
        let trimmed = entry.trim_start_matches(['\r', '\n']);
        if trimmed.is_empty() {
            continue;
        }
        let fields: Vec<&str> = trimmed.split('\x1f').collect();
        if fields.len() < 8 {
            return Err(GitError::InvalidGitOutput { command: "git log" });
        }
        let oid = GitObjectId::parse(fields[0].trim().to_owned(), format)?;
        let parents = fields[1]
            .split_whitespace()
            .filter(|part| !part.is_empty())
            .map(|part| GitObjectId::parse(part.to_owned(), format))
            .collect::<Result<Vec<_>, _>>()?;
        let timestamp = fields[4].trim().parse::<i64>().unwrap_or(0);
        let refs = fields[7]
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        records.push(RawCommitRecord {
            oid,
            parents,
            author: fields[2].to_owned(),
            author_email: fields[3].to_owned(),
            timestamp,
            date: fields[5].to_owned(),
            subject: fields[6].to_owned(),
            refs,
        });
    }
    Ok(records)
}
