// @author kongweiguang

//! Unit tests for live `git_log_refs_filter` matching, group collapse, and row counting.

use kode_git::{GitRefEntry, GitRefKind};

use super::{RefRow, collect_ref_rows, ref_matches, refs_row_count};

fn entry(kind: GitRefKind, name: &str, full_ref: &str, is_current: bool) -> GitRefEntry {
    GitRefEntry {
        kind,
        name: name.to_owned(),
        full_ref: full_ref.to_owned(),
        target: None,
        ahead: 0,
        behind: 0,
        is_current,
    }
}

fn fixture_refs() -> Vec<GitRefEntry> {
    vec![
        entry(GitRefKind::Head, "main", "HEAD", true),
        entry(GitRefKind::Local, "main", "refs/heads/main", true),
        entry(
            GitRefKind::Local,
            "feature/log",
            "refs/heads/feature/log",
            false,
        ),
        entry(
            GitRefKind::Remote,
            "origin/main",
            "refs/remotes/origin/main",
            false,
        ),
        entry(
            GitRefKind::Remote,
            "origin/feature/log",
            "refs/remotes/origin/feature/log",
            false,
        ),
        entry(GitRefKind::Tag, "v1.0.0", "refs/tags/v1.0.0", false),
    ]
}

#[test]
fn refs_pane_live_filter_matches_local_remote_and_tags_case_insensitively() {
    let refs = fixture_refs();
    let rows = collect_ref_rows(&refs, "FEATURE", 0);
    let headers: Vec<u64> = rows
        .iter()
        .filter_map(|row| match row {
            RefRow::Header { id, count, .. } => {
                assert_eq!(
                    *count, 1,
                    "each matched group reports its own matching entry count"
                );
                Some(*id)
            }
            RefRow::Entry { .. } => None,
        })
        .collect();
    assert_eq!(
        headers,
        vec![11, 12],
        "HEAD and Tags groups are filtered out"
    );

    let entries: Vec<&str> = rows
        .iter()
        .filter_map(|row| match row {
            RefRow::Entry { entry, .. } => Some(entry.name.as_str()),
            RefRow::Header { .. } => None,
        })
        .collect();
    assert_eq!(entries, vec!["feature/log", "origin/feature/log"]);
    assert!(ref_matches(&refs[0], "mai"));
    assert!(!ref_matches(&refs[0], "feature"));
}

#[test]
fn refs_pane_collapsed_group_hides_entries_but_keeps_header_and_count() {
    let refs = fixture_refs();
    let local_bit =
        crate::workbench_app::controller::GitLogController::ref_group_bit(GitRefKind::Local);
    let rows = collect_ref_rows(&refs, "", local_bit);
    assert_eq!(rows.len(), refs_row_count(&refs) - 2);
    let local_header = rows.iter().find_map(|row| match row {
        RefRow::Header {
            kind: GitRefKind::Local,
            count,
            collapsed,
            ..
        } => Some((*count, *collapsed)),
        _ => None,
    });
    assert_eq!(local_header, Some((2, true)));
    assert!(!rows.iter().any(|row| matches!(
        row,
        RefRow::Entry { entry, .. } if entry.kind == GitRefKind::Local
    )));
}

#[test]
fn refs_pane_empty_or_non_matching_query_keeps_clean_empty_rows() {
    let refs = fixture_refs();
    assert!(collect_ref_rows(&refs, "missing-branch", 0).is_empty());
    assert!(!collect_ref_rows(&refs, "", 0).is_empty());
    let placeholder = crate::workbench_app::i18n::tr("git-log-refs-search-placeholder");
    assert_eq!(placeholder, "Search branches or tags");
}
