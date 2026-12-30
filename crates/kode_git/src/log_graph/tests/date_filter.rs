// @author kongweiguang
#![deny(unsafe_code)]

//! Real-repository regression tests verifying ISO-8601 UTC `--since` date filtering.

use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use super::TempGitRepo;
use crate::git::GitCliRepo;
use crate::log_graph::{GitLogFilter, GraphPaginator, load_merged_log};
use crate::multi_repo::{DiscoveredRepo, resolve_git_dirs};

fn format_iso_utc(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    let secs = epoch_secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!(
        "{year:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3_600,
        (secs % 3_600) / 60,
        secs % 60
    )
}

#[test]
fn date_since_filter_works_across_single_and_merged_real_repos() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().min(i64::MAX as u64) as i64);
    let repo_dir = TempGitRepo::new("date-since-real");
    let commit_at = |file: &str, msg: &str, ts: i64| {
        let iso = format_iso_utc(ts);
        repo_dir.write(file, msg);
        repo_dir.git(&["add", "-A"]);
        let out = Command::new("git")
            .arg("-C")
            .arg(&repo_dir.dir)
            .env("GIT_AUTHOR_DATE", &iso)
            .env("GIT_COMMITTER_DATE", &iso)
            .args(["commit", "-m", msg])
            .output()
            .unwrap_or_else(|e| panic!("dated commit failed: {e}"));
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    commit_at("d60.txt", "60d", now - 60 * 86_400);
    commit_at("d15.txt", "15d", now - 15 * 86_400);
    commit_at("d3.txt", "3d", now - 3 * 86_400);
    commit_at("s2.txt", "2s", now - 2);

    let repo = GitCliRepo::open(&repo_dir.dir).unwrap_or_else(|e| panic!("open: {e}"));
    let discovered = vec![DiscoveredRepo {
        dirs: resolve_git_dirs(&repo_dir.dir).unwrap_or_else(|e| panic!("resolve: {e}")),
        name: "single".to_owned(),
        relative_path: "single".to_owned(),
        branch_hint: Some("main".to_owned()),
    }];
    for (days_back, expected_len) in [(Some(1), 1), (Some(7), 2), (Some(30), 3), (None, 4)] {
        let filter = GitLogFilter {
            date_from: days_back.map(|d| format_iso_utc(now - d * 86_400)),
            ..GitLogFilter::default()
        };
        let mut paginator = GraphPaginator::new(filter.clone(), 50);
        let loaded = paginator
            .load_next_page(&repo)
            .unwrap_or_else(|e| panic!("load_next_page failed for {days_back:?}: {e}"));
        assert_eq!(loaded, expected_len, "GraphPaginator mismatch for {days_back:?}");
        let merged = load_merged_log(&discovered, &filter, 50, 200);
        assert_eq!(merged.len(), expected_len, "load_merged_log mismatch for {days_back:?}");
    }
}
