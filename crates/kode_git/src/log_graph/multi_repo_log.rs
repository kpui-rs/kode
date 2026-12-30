// @author kongweiguang
#![deny(unsafe_code)]

//! Parallel bounded multi-repository commit log merging sorted by Unix timestamp descending.

use std::ffi::OsString;
use std::path::PathBuf;

use super::parse::parse_log_records;
use super::{GitLogFilter, RawCommitRecord};
use crate::git::GitCliRepo;
use crate::multi_repo::DiscoveredRepo;

/// Default maximum commits fetched per repository during a merged multi-repo log load.
pub const MERGED_LOG_PER_REPO_LIMIT: usize = 50;
/// Default maximum total commits kept across all repositories in a merged multi-repo snapshot.
pub const MERGED_LOG_TOTAL_LIMIT: usize = 200;

/// One commit record paired with the owning workspace repository metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedCommitEntry {
    /// Short display name of the owning repository.
    pub repo_name: String,
    /// Worktree root path of the owning repository.
    pub repo_root: PathBuf,
    /// Parsed commit record containing full Unix timestamp, `YYYY-MM-DD HH:mm` date, and refs.
    pub record: RawCommitRecord,
}

/// Fetches recent commits from every repository in parallel and merges them newest-first.
///
/// Unborn repositories and individual repo read failures are skipped so a single empty or
/// broken sub-repository never blanks out the rest of the workspace history.
#[must_use]
pub fn load_merged_log(
    repos: &[DiscoveredRepo],
    filter: &GitLogFilter,
    per_repo_limit: usize,
    total_limit: usize,
) -> Vec<MergedCommitEntry> {
    if repos.is_empty() || per_repo_limit == 0 || total_limit == 0 {
        return Vec::new();
    }
    let mut merged: Vec<MergedCommitEntry> = std::thread::scope(|scope| {
        let handles: Vec<_> = repos
            .iter()
            .map(|discovered| {
                let name = discovered.name.clone();
                let root = discovered.dirs.worktree_root.clone();
                scope.spawn(move || fetch_repo_entries(&name, &root, filter, per_repo_limit))
            })
            .collect();
        let mut out = Vec::new();
        for handle in handles {
            if let Ok(entries) = handle.join() {
                out.extend(entries);
            }
        }
        out
    });
    merged.sort_by(|left, right| {
        right
            .record
            .timestamp
            .cmp(&left.record.timestamp)
            .then_with(|| left.repo_name.to_lowercase().cmp(&right.repo_name.to_lowercase()))
            .then_with(|| right.record.oid.as_str().cmp(left.record.oid.as_str()))
    });
    merged.truncate(total_limit);
    merged
}

fn fetch_repo_entries(
    repo_name: &str,
    repo_root: &PathBuf,
    filter: &GitLogFilter,
    limit: usize,
) -> Vec<MergedCommitEntry> {
    let Ok(repo) = GitCliRepo::open(repo_root) else {
        return Vec::new();
    };
    let format_spec = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%ad%x1f%s%x1f%D%x1e";
    let mut args = vec![
        OsString::from("log"),
        OsString::from("--topo-order"),
        OsString::from("--date=format:%Y-%m-%d %H:%M"),
        OsString::from("--decorate-refs-exclude=refs/kode-backup/*"),
        OsString::from("--decorate-refs-exclude=refs/kode-backups/*"),
        OsString::from(format_spec),
        OsString::from(format!("--max-count={limit}")),
    ];
    if let Some(author) = filter.author.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push(OsString::from(format!("--author={}", author.trim())));
        if !filter.case_sensitive {
            args.push(OsString::from("--regexp-ignore-case"));
        }
    }
    if let Some(from) = filter.date_from.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push(OsString::from(format!("--since={}", from.trim())));
    }
    if let Some(to) = filter.date_to.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push(OsString::from(format!("--until={}", to.trim())));
    }
    if let Some(branch) = filter.branch.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push(OsString::from(branch.trim()));
    } else {
        args.push(OsString::from("--exclude=refs/kode-backup/*"));
        args.push(OsString::from("--exclude=refs/kode-backups/*"));
        args.push(OsString::from("--all"));
    }
    if let Some(path) = filter.path.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push(OsString::from("--"));
        args.push(OsString::from(path.trim()));
    }
    let Ok(output) = crate::git::command::run(repo.worktree_dir(), &args, None, None, "git log")
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let Ok(records) = parse_log_records(&text, repo.object_format()) else {
        return Vec::new();
    };
    records
        .into_iter()
        .filter(|record| filter.matches_record(record))
        .map(|record| MergedCommitEntry {
            repo_name: repo_name.to_owned(),
            repo_root: repo_root.clone(),
            record,
        })
        .collect()
}
