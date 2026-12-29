// @author kongweiguang

//! Unit tests for Winc Branches pane grouping (no HEAD section, folder indentation,
//! Favorites/Recent/Other/Remote/Tags, filtering, and collapse bits).

use std::collections::{BTreeSet, VecDeque};

use kode_git::{GitRefEntry, GitRefKind};

use super::{RefRow, collect_ref_rows_winc, ref_matches, refs_row_count};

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
fn refs_pane_omits_head_group_and_splits_slashes_into_folders() {
    let refs = fixture_refs();
    let empty_favs = BTreeSet::new();
    let empty_recent = VecDeque::new();
    let rows = collect_ref_rows_winc(&refs, "", 0, &empty_favs, &empty_recent);
    assert!(
        !rows
            .iter()
            .any(|row| matches!(row, RefRow::Header { kind: GitRefKind::Head, .. })),
        "Winc branches pane must NOT emit a HEAD (Current Branch) group"
    );
    assert!(
        rows.iter()
            .any(|row| matches!(row, RefRow::Folder { label, depth: 0, .. } if label == "feature")),
        "feature/log must create a compact folder node"
    );
    assert!(
        rows.iter()
            .any(|row| matches!(row, RefRow::Entry { label, depth: 1, .. } if label == "log")),
        "nested leaf must indent to depth 1"
    );
}

#[test]
fn refs_pane_groups_favorites_recent_other_remote_and_tags() {
    let refs = fixture_refs();
    let mut favs = BTreeSet::new();
    favs.insert("refs/heads/feature/log".to_owned());
    let recent = VecDeque::from(["main".to_owned()]);
    let rows = collect_ref_rows_winc(&refs, "", 0, &favs, &recent);
    let titles: Vec<&str> = rows
        .iter()
        .filter_map(|row| match row {
            RefRow::Header { title, .. } => Some(*title),
            _ => None,
        })
        .collect();
    assert_eq!(titles, vec!["Favorites", "Recent", "Remote", "Tags"]);
}

#[test]
fn refs_pane_live_filter_matches_local_remote_and_tags_case_insensitively() {
    let refs = fixture_refs();
    let empty_favs = BTreeSet::new();
    let empty_recent = VecDeque::new();
    let rows = collect_ref_rows_winc(&refs, "FEATURE", 0, &empty_favs, &empty_recent);
    let headers: Vec<(&str, usize)> = rows
        .iter()
        .filter_map(|row| match row {
            RefRow::Header { title, count, .. } => Some((*title, *count)),
            _ => None,
        })
        .collect();
    assert_eq!(headers, vec![("Local", 1), ("Remote", 1)]);

    let entries: Vec<&str> = rows
        .iter()
        .filter_map(|row| match row {
            RefRow::Entry { entry, .. } => Some(entry.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(entries, vec!["feature/log", "origin/feature/log"]);
    assert!(ref_matches(&refs[0], "mai"));
    assert!(!ref_matches(&refs[0], "feature"));
}

#[test]
fn refs_pane_collapsed_group_hides_entries_but_keeps_header_and_count() {
    let refs = fixture_refs();
    let empty_favs = BTreeSet::new();
    let local_bit =
        crate::workbench_app::controller::GitLogController::ref_group_bit(GitRefKind::Local);
    let empty_recent = VecDeque::new();
    let rows = collect_ref_rows_winc(&refs, "", local_bit, &empty_favs, &empty_recent);
    assert!(rows.len() < refs_row_count(&refs));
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
    let empty_favs = BTreeSet::new();
    let empty_recent = VecDeque::new();
    assert!(collect_ref_rows_winc(&refs, "missing-branch", 0, &empty_favs, &empty_recent).is_empty());
    assert!(!collect_ref_rows_winc(&refs, "", 0, &empty_favs, &empty_recent).is_empty());
    let placeholder = crate::workbench_app::i18n::tr("git-log-refs-search-placeholder");
    assert_eq!(placeholder, "Search branches or tags");
}
