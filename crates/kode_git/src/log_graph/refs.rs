// @author kongweiguang

//! Searchable Git ref tree loader (HEAD, local branches with ahead/behind, remotes, and tags).

use std::ffi::OsString;

use super::GitOid;
use crate::git::{GitCliRepo, GitError, GitObjectId};

/// Category used to group refs in the left pane of the bottom Git Log view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitRefKind {
    Head,
    Local,
    Remote,
    Tag,
}

/// One branch, remote ref, tag, or `HEAD` entry with tracking divergence counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRefEntry {
    /// Classification inside the ref tree.
    pub kind: GitRefKind,
    /// Display name (for example `main`, `origin/main`, or `v1.0.0`).
    pub name: String,
    /// Full canonical ref name (for example `refs/heads/main`).
    pub full_ref: String,
    /// Target commit object identifier when resolvable.
    pub target: Option<GitOid>,
    /// Commits ahead of upstream (for local tracking branches).
    pub ahead: u32,
    /// Commits behind upstream (for local tracking branches).
    pub behind: u32,
    /// True when this ref represents the checked-out `HEAD`.
    pub is_current: bool,
}

/// Loads `HEAD`, local branches (with ahead/behind), remote branches, and tags.
pub fn load_refs(repo: &GitCliRepo) -> Result<Vec<GitRefEntry>, GitError> {
    let mut entries = Vec::new();
    let head_args = [
        OsString::from("rev-parse"),
        OsString::from("--abbrev-ref"),
        OsString::from("HEAD"),
    ];
    let head_branch = repo
        .run_readonly_output(&head_args, "rev-parse --abbrev-ref HEAD")
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_else(|| "HEAD".to_owned());

    let head_oid_args = [
        OsString::from("rev-parse"),
        OsString::from("--verify"),
        OsString::from("HEAD^{commit}"),
    ];
    let head_target = repo
        .run_readonly_output(&head_oid_args, "rev-parse HEAD^{commit}")
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            GitObjectId::parse(text, repo.object_format()).ok()
        });
    entries.push(GitRefEntry {
        kind: GitRefKind::Head,
        name: head_branch,
        full_ref: "HEAD".to_owned(),
        target: head_target,
        ahead: 0,
        behind: 0,
        is_current: true,
    });

    let fmt = "--format=%(refname)\t%(refname:short)\t%(objectname)\t%(HEAD)\t%(upstream:track,nobracket)";
    let args = [OsString::from("for-each-ref"), OsString::from(fmt)];
    let raw = repo.run_readonly_checked(&args, "git for-each-ref")?;
    let text = String::from_utf8_lossy(&raw);
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 5 {
            continue;
        }
        let full_ref = fields[0];
        let kind = if full_ref.starts_with("refs/heads/") {
            GitRefKind::Local
        } else if full_ref.starts_with("refs/remotes/") {
            // Skip symbolic remote HEAD refs (e.g. refs/remotes/origin/HEAD -> short name "origin").
            if full_ref.ends_with("/HEAD") {
                continue;
            }
            GitRefKind::Remote
        } else if full_ref.starts_with("refs/tags/") {
            GitRefKind::Tag
        } else {
            continue;
        };
        let target = GitObjectId::parse(fields[2].trim().to_owned(), repo.object_format()).ok();
        let (ahead, behind) = parse_track_counts(fields[4]);
        entries.push(GitRefEntry {
            kind,
            name: fields[1].to_owned(),
            full_ref: full_ref.to_owned(),
            target,
            ahead,
            behind,
            is_current: fields[3].trim() == "*",
        });
    }
    Ok(entries)
}

/// Parses Git's `ahead N, behind M` tracking indicator without failing on empty values.
fn parse_track_counts(raw: &str) -> (u32, u32) {
    let mut ahead = 0_u32;
    let mut behind = 0_u32;
    for part in raw.split(',') {
        let trimmed = part.trim();
        if let Some(value) = trimmed.strip_prefix("ahead ") {
            ahead = value.trim().parse::<u32>().unwrap_or(0);
        } else if let Some(value) = trimmed.strip_prefix("behind ") {
            behind = value.trim().parse::<u32>().unwrap_or(0);
        }
    }
    (ahead, behind)
}
