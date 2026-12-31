// @author kongweiguang
#![deny(unsafe_code)]

//! Pure line-level LCS and linear fallback diff builders for the Git gutter.

use std::collections::BTreeMap;

use super::super::gutter_bars::{GitHunkInfo, GitLineStatus};

pub(super) fn diff_lines_lcs(
    base: &[&str],
    cur: &[&str],
) -> (BTreeMap<u64, GitLineStatus>, Vec<GitHunkInfo>) {
    let (m, n, cols) = (base.len(), cur.len(), cur.len() + 1);
    let mut dp = vec![0_u32; (m + 1) * cols];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i * cols + j] = if base[i] == cur[j] {
                dp[(i + 1) * cols + (j + 1)] + 1
            } else {
                dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
            };
        }
    }
    let (mut i, mut j, mut statuses, mut hunks) = (0_usize, 0_usize, BTreeMap::new(), Vec::new());
    while i < m || j < n {
        if i < m && j < n && base[i] == cur[j] {
            i += 1;
            j += 1;
            continue;
        }
        let (bi0, cj0) = (i, j);
        while (i < m || j < n) && !(i < m && j < n && base[i] == cur[j]) {
            if i < m && (j == n || dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)]) {
                i += 1;
            } else {
                j += 1;
            }
        }
        push_hunk(&base[bi0..i], &cur[cj0..j], cj0, &mut statuses, &mut hunks);
    }
    (statuses, hunks)
}

pub(super) fn diff_lines_linear(
    base: &[&str],
    cur: &[&str],
) -> (BTreeMap<u64, GitLineStatus>, Vec<GitHunkInfo>) {
    let (mut statuses, mut hunks, common) = (BTreeMap::new(), Vec::new(), base.len().min(cur.len()));
    for idx in 0..common {
        if base[idx] != cur[idx] {
            let line = (idx + 1) as u64;
            statuses.insert(line, GitLineStatus::Modified);
            hunks.push(GitHunkInfo {
                start_line: line,
                end_line: line,
                status: GitLineStatus::Modified,
                removed_lines: vec![base[idx].to_owned()],
                added_lines: vec![cur[idx].to_owned()],
            });
        }
    }
    if cur.len() > base.len() {
        push_hunk(&[], &cur[common..], common, &mut statuses, &mut hunks);
    } else if base.len() > cur.len() {
        push_hunk(&base[common..], &[], common, &mut statuses, &mut hunks);
    }
    (statuses, hunks)
}

fn push_hunk(
    removed: &[&str],
    added: &[&str],
    cur_start_0: usize,
    statuses: &mut BTreeMap<u64, GitLineStatus>,
    hunks: &mut Vec<GitHunkInfo>,
) {
    let status = match (removed.is_empty(), added.is_empty()) {
        (true, false) => GitLineStatus::Added,
        (false, true) => GitLineStatus::Deleted,
        _ => GitLineStatus::Modified,
    };
    let start_line = (cur_start_0 + 1) as u64;
    let end_line = if added.is_empty() {
        start_line
    } else {
        (cur_start_0 + added.len()) as u64
    };
    for line in start_line..=end_line {
        statuses.insert(line, status);
    }
    hunks.push(GitHunkInfo {
        start_line,
        end_line,
        status,
        removed_lines: removed.iter().map(|s| (*s).to_owned()).collect(),
        added_lines: added.iter().map(|s| (*s).to_owned()).collect(),
    });
}
