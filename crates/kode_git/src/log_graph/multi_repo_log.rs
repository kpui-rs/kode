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

/// Internal wrapper retaining per-repo topological order and HEAD-tip flag during merge sort.
struct RankedCommitEntry {
    entry: MergedCommitEntry,
    repo_order_index: usize,
    is_head: bool,
}

/// Returns true when a commit carries the `HEAD` decoration (`HEAD` or `HEAD -> <branch>`).
fn record_is_head(record: &RawCommitRecord) -> bool {
    record
        .refs
        .iter()
        .any(|r| r == "HEAD" || r.starts_with("HEAD -> "))
}

/// Sorts merged commits newest-first while preserving `git log --topo-order` on equal seconds.
fn sort_ranked_entries(entries: &mut [RankedCommitEntry]) {
    entries.sort_by(|left, right| {
        right
            .entry
            .record
            .timestamp
            .cmp(&left.entry.record.timestamp)
            .then_with(|| right.is_head.cmp(&left.is_head))
            .then_with(|| {
                left.entry
                    .repo_name
                    .to_lowercase()
                    .cmp(&right.entry.repo_name.to_lowercase())
            })
            .then_with(|| left.repo_order_index.cmp(&right.repo_order_index))
            .then_with(|| {
                right
                    .entry
                    .record
                    .oid
                    .as_str()
                    .cmp(left.entry.record.oid.as_str())
            })
    });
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
    let mut ranked: Vec<RankedCommitEntry> = std::thread::scope(|scope| {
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
    sort_ranked_entries(&mut ranked);
    ranked.truncate(total_limit);
    ranked.into_iter().map(|item| item.entry).collect()
}

fn fetch_repo_entries(
    repo_name: &str,
    repo_root: &PathBuf,
    filter: &GitLogFilter,
    limit: usize,
) -> Vec<RankedCommitEntry> {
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
        .enumerate()
        .map(|(repo_order_index, record)| {
            let is_head = record_is_head(&record);
            RankedCommitEntry {
                entry: MergedCommitEntry {
                    repo_name: repo_name.to_owned(),
                    repo_root: repo_root.clone(),
                    record,
                },
                repo_order_index,
                is_head,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{GitObjectId, ObjectFormat};

    fn ranked(repo: &str, oid_hex: &str, ts: i64, order: usize, refs: Vec<&str>) -> RankedCommitEntry {
        let oid = GitObjectId::parse(oid_hex.to_owned(), ObjectFormat::Sha1)
            .unwrap_or_else(|e| panic!("invalid oid: {e}"));
        let record = RawCommitRecord {
            oid,
            parents: Vec::new(),
            author: "Dev".to_owned(),
            author_email: "dev@example.invalid".to_owned(),
            timestamp: ts,
            date: "2026-12-30 10:19".to_owned(),
            subject: format!("{repo}-{order}"),
            refs: refs.into_iter().map(ToOwned::to_owned).collect(),
        };
        let is_head = record_is_head(&record);
        RankedCommitEntry {
            entry: MergedCommitEntry {
                repo_name: repo.to_owned(),
                repo_root: PathBuf::from(repo),
                record,
            },
            repo_order_index: order,
            is_head,
        }
    }

    #[test]
    fn same_second_commits_preserve_head_first_and_topo_order() {
        let ts = 1_798_597_189;
        // Intentionally assign parent higher hex OIDs than child so OID sorting would scramble order.
        let mut entries = vec![
            ranked("kode", "6e6417392b215ee39dd49c92f0b55985010f1770", ts, 2, vec![]),
            ranked("kode", "43f2529f1f4cf570dcec10231349fccbae7b9611", ts, 1, vec![]),
            ranked(
                "kode",
                "1111111111111111111111111111111111111111",
                ts,
                0,
                vec!["HEAD -> main", "origin/main"],
            ),
            ranked("alpha", "2222222222222222222222222222222222222222", ts, 1, vec![]),
            ranked(
                "alpha",
                "0000000000000000000000000000000000000000",
                ts,
                0,
                vec!["HEAD -> main"],
            ),
        ];
        sort_ranked_entries(&mut entries);
        let ordered: Vec<(&str, usize, bool)> = entries
            .iter()
            .map(|e| (e.entry.repo_name.as_str(), e.repo_order_index, e.is_head))
            .collect();
        assert_eq!(
            ordered,
            vec![
                ("alpha", 0, true),
                ("kode", 0, true),
                ("alpha", 1, false),
                ("kode", 1, false),
                ("kode", 2, false),
            ]
        );
    }

    #[test]
    fn same_second_real_repo_keeps_head_on_row_one_above_parents() {
        let dir = std::env::temp_dir().join(format!(
            "kode-multi-log-same-sec-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let run = |args: &[&str], iso: Option<&str>| {
            let mut cmd = std::process::Command::new("git");
            cmd.arg("-C").arg(&dir).args(args);
            if let Some(date) = iso {
                cmd.env("GIT_AUTHOR_DATE", date)
                    .env("GIT_COMMITTER_DATE", date);
            }
            let out = cmd.output().unwrap_or_else(|e| panic!("git {args:?}: {e}"));
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        let same_ts = "2026-12-30T10:19:49+08:00";
        run(&["init", "-b", "main"], None);
        run(&["config", "user.name", "Test"], None);
        run(&["config", "user.email", "test@example.invalid"], None);
        std::fs::write(dir.join("a.txt"), "1").unwrap_or_else(|e| panic!("write: {e}"));
        run(&["add", "-A"], None);
        run(&["commit", "-m", "parent-one"], Some(same_ts));
        std::fs::write(dir.join("a.txt"), "2").unwrap_or_else(|e| panic!("write: {e}"));
        run(&["add", "-A"], None);
        run(&["commit", "-m", "parent-two"], Some(same_ts));
        std::fs::write(dir.join("a.txt"), "3").unwrap_or_else(|e| panic!("write: {e}"));
        run(&["add", "-A"], None);
        run(&["commit", "-m", "head-tip"], Some(same_ts));
        let head_oid = run(&["rev-parse", "HEAD"], None);

        let discovered = vec![DiscoveredRepo {
            dirs: crate::multi_repo::resolve_git_dirs(&dir)
                .unwrap_or_else(|e| panic!("resolve: {e}")),
            name: "kode".to_owned(),
            relative_path: "kode".to_owned(),
            branch_hint: Some("main".to_owned()),
        }];
        let merged = load_merged_log(&discovered, &GitLogFilter::default(), 50, 200);
        let subjects: Vec<&str> = merged.iter().map(|m| m.record.subject.as_str()).collect();
        assert_eq!(merged[0].record.oid.as_str(), head_oid);
        assert_eq!(subjects, vec!["head-tip", "parent-two", "parent-one"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
