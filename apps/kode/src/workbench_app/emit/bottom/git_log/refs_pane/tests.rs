// @author kongweiguang

//! Unit tests for the Wave 21 Branch / Tag filter tree (`HEAD (Current Branch)`, `Local`,
//! `Remote`, `Tags`, grouped `ref-2` mode, and per-repo `ref-3` mode with deterministic colors).

use std::collections::{BTreeSet, HashMap};

use kode_git::{GitCliRepo, GitLogFilter, GitRefEntry, GitRefKind, GraphPaginator, load_refs};

use super::{CollectRefRowsArgs, RefRow, collect_ref_rows, ref_matches, refs_row_count};
use crate::workbench_app::controller::git_multi_repo::GitRepoUiEntry;
use crate::workbench_app::emit::bottom::git_log::graph_palette::{
    GIT_REPO_BADGE_PALETTE, repo_badge_color_u32, repo_badge_color_u32_in_workspace,
};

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
        entry(GitRefKind::Local, "feature/log", "refs/heads/feature/log", false),
        entry(GitRefKind::Remote, "origin/main", "refs/remotes/origin/main", false),
        entry(GitRefKind::Tag, "v0.1.0", "refs/tags/v0.1.0", false),
    ]
}

fn fixture_repos() -> Vec<GitRepoUiEntry> {
    vec![
        GitRepoUiEntry {
            index: 0,
            name: "kpui".to_owned(),
            branch: "main".to_owned(),
            branches: vec!["main".to_owned()],
            ..GitRepoUiEntry::default()
        },
        GitRepoUiEntry {
            index: 1,
            name: "kode".to_owned(),
            branch: "main".to_owned(),
            branches: vec!["main".to_owned(), "dev".to_owned()],
            ..GitRepoUiEntry::default()
        },
    ]
}

#[test]
fn deterministic_repo_badge_color_matches_shared_palette() {
    let kpui_c = repo_badge_color_u32("kpui");
    assert_eq!(kpui_c, repo_badge_color_u32("KPUI"));
    assert!(GIT_REPO_BADGE_PALETTE.contains(&kpui_c));
    assert!(GIT_REPO_BADGE_PALETTE.contains(&repo_badge_color_u32("kode")));
    assert!(GIT_REPO_BADGE_PALETTE.contains(&repo_badge_color_u32("kpui-docs")));
    assert!(GIT_REPO_BADGE_PALETTE.contains(&repo_badge_color_u32(".github")));

    let all = vec![
        "kpui-docs".to_owned(),
        "kode".to_owned(),
        "kpui".to_owned(),
        ".github".to_owned(),
    ];
    let gh = repo_badge_color_u32_in_workspace(".github", &all);
    let kd = repo_badge_color_u32_in_workspace("kode", &all);
    let kp = repo_badge_color_u32_in_workspace("kpui", &all);
    let docs = repo_badge_color_u32_in_workspace("kpui-docs", &all);
    assert_eq!(gh, 0xFF4D8A5A);
    assert_eq!(kd, 0xFF6E63B5);
    assert_eq!(kp, 0xFF3F8E85);
    assert_eq!(docs, 0xFF8C539E);
    assert_ne!(gh, kp);
}

#[test]
fn refs_pane_emits_head_local_remote_tags_in_grouped_mode() {
    let refs = fixture_refs();
    let repos = fixture_repos();
    let expanded = BTreeSet::new();
    let owners = HashMap::new();
    let rows = collect_ref_rows(CollectRefRowsArgs {
        refs: &refs,
        repos: &repos,
        active_repo_name: None,
        commits: &[],
        commit_repo_names: &owners,
        query: "",
        collapsed_mask: 0,
        group_by_repo: true,
        origin_collapsed: false,
        expanded_repos: &expanded,
        selected_repo_section: None,
    });
    assert!(matches!(rows.first(), Some(RefRow::HeadCurrent)));
    assert!(rows.iter().any(|r| matches!(
        r,
        RefRow::GroupedEntry { name, repos_suffix, kind: GitRefKind::Local, .. }
            if name == "main" && repos_suffix == "(kpui, kode)"
    )));
    assert!(rows.iter().any(|r| matches!(
        r,
        RefRow::RemoteOriginFolder { label, collapsed: false } if label == "origin"
    )));
    assert!(rows.iter().any(|r| matches!(
        r,
        RefRow::GroupedEntry { name, is_remote_origin: true, .. } if name == "main"
    )));
    assert!(rows.iter().any(|r| matches!(
        r,
        RefRow::Entry { entry, .. } if entry.kind == GitRefKind::Tag
    )));
}

#[test]
fn refs_pane_per_repo_mode_emits_repo_headers_and_expands_branches() {
    let refs = fixture_refs();
    let repos = fixture_repos();
    let mut expanded = BTreeSet::new();
    expanded.insert(1);
    let owners = HashMap::new();
    let rows = collect_ref_rows(CollectRefRowsArgs {
        refs: &refs,
        repos: &repos,
        active_repo_name: None,
        commits: &[],
        commit_repo_names: &owners,
        query: "",
        collapsed_mask: 0,
        group_by_repo: false,
        origin_collapsed: false,
        expanded_repos: &expanded,
        selected_repo_section: Some((1, GitRefKind::Local)),
    });
    assert!(rows.iter().any(|r| matches!(
        r,
        RefRow::RepoHeader { repo_index: 0, name, expanded: false, is_selected: false, .. } if name == "kpui"
    )));
    assert!(rows.iter().any(|r| matches!(
        r,
        RefRow::RepoHeader { repo_index: 1, name, expanded: true, section: GitRefKind::Local, is_selected: true, .. } if name == "kode"
    )));
    // Only ONE RepoHeader may be highlighted at a time (never Local + Remote simultaneously).
    assert!(rows.iter().any(|r| matches!(
        r,
        RefRow::RepoHeader { repo_index: 1, section: GitRefKind::Remote, is_selected: false, .. }
    )));
    assert!(rows.iter().any(|r| matches!(
        r,
        RefRow::RepoBranchEntry { repo_index: 1, branch_name, .. } if branch_name == "dev"
    )));
}

#[test]
fn refs_pane_live_filter_and_collapse_bits_work() {
    let refs = fixture_refs();
    let expanded = BTreeSet::new();
    let owners = HashMap::new();
    let filtered = collect_ref_rows(CollectRefRowsArgs {
        refs: &refs,
        repos: &[],
        active_repo_name: None,
        commits: &[],
        commit_repo_names: &owners,
        query: "FEATURE",
        collapsed_mask: 0,
        group_by_repo: true,
        origin_collapsed: false,
        expanded_repos: &expanded,
        selected_repo_section: None,
    });
    let entries: Vec<&str> = filtered
        .iter()
        .filter_map(|row| match row {
            RefRow::Entry { entry, .. } => Some(entry.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(entries, vec!["feature/log"]);
    assert!(ref_matches(&refs[0], "mai"));
    assert!(!ref_matches(&refs[0], "feature"));

    let local_bit =
        crate::workbench_app::controller::GitLogController::ref_group_bit(GitRefKind::Local);
    let collapsed = collect_ref_rows(CollectRefRowsArgs {
        refs: &refs,
        repos: &[],
        active_repo_name: None,
        commits: &[],
        commit_repo_names: &owners,
        query: "",
        collapsed_mask: local_bit,
        group_by_repo: true,
        origin_collapsed: false,
        expanded_repos: &expanded,
        selected_repo_section: None,
    });
    assert!(collapsed.len() < refs_row_count(&refs) + 1);
    assert_eq!(
        crate::workbench_app::controller::GitLogController::ref_group_from_collapse_payload(
            crate::workbench_app::controller::GitLogController::ref_group_collapse_payload(
                GitRefKind::Local
            )
        ),
        Some(GitRefKind::Local)
    );
    assert_eq!(
        crate::workbench_app::controller::GitLogController::ref_group_from_collapse_payload(
            crate::workbench_app::controller::GitLogController::ref_group_collapse_payload(
                GitRefKind::Tag
            )
        ),
        Some(GitRefKind::Tag)
    );
}

#[test]
fn git_log_zh_cn_localizes_refs_counts_details_and_hints() {
    use crate::workbench_app::i18n::{tr_args_in, tr_count_in, tr_in};
    use kode_core::i18n::{ArgValue, LocaleId};

    let zh = |key: &str| tr_in(LocaleId::ZhCn, key);
    let zh_count = |key: &str, count: i64| tr_count_in(LocaleId::ZhCn, key, count);
    assert_eq!(zh("git-log-ref-local"), "本地");
    assert_eq!(zh("git-log-ref-remote"), "远程");
    assert_eq!(zh("git-log-ref-tag"), "标签");
    assert_eq!(zh("git-log-ref-repositories"), "仓库");
    assert_eq!(zh_count("git-log-commit-count", 1), "1 次提交");
    assert_eq!(zh_count("git-log-commit-count", 5), "5 次提交");
    assert_eq!(
        tr_args_in(LocaleId::ZhCn, "git-log-commit-count-more", &[("count", ArgValue::Int(100))]),
        "100+ 次提交"
    );
    assert_eq!(zh_count("git-log-uncommitted-count", 2), "(2 个文件)");
    assert_eq!(zh_count("git-details-files-changed", 3), "3 个文件已更改");
    assert_eq!(zh("git-w21-select-commit-changes"), "选择要查看更改的提交");
    assert_eq!(zh("git-w21-commit-details-empty"), "提交详细信息");
    assert_eq!(zh("git-w21-author-prefix"), "作者");
}

#[test]
fn group_by_repo_sentinel_toggles_between_grouped_and_per_repo_mode() {
    use crate::workbench_app::controller::GitLogController;
    let mut ctrl = GitLogController::new_lazy(std::env::temp_dir(), None);
    assert!(ctrl.is_group_by_repo());
    ctrl.select_ref_index_async(GitLogController::ref_toggle_group_by_repo_payload() as usize);
    assert!(!ctrl.is_group_by_repo());
    ctrl.select_ref_index_async(GitLogController::ref_toggle_group_by_repo_payload() as usize);
    assert!(ctrl.is_group_by_repo());
}

#[test]
fn symbolic_origin_head_is_filtered_out_of_remote_tree() {
    let refs = vec![
        entry(GitRefKind::Head, "main", "HEAD", true),
        entry(GitRefKind::Local, "main", "refs/heads/main", true),
        entry(GitRefKind::Remote, "origin", "refs/remotes/origin/HEAD", false),
        entry(GitRefKind::Remote, "origin/main", "refs/remotes/origin/main", false),
    ];
    let expanded = BTreeSet::new();
    let owners = HashMap::new();
    let rows = collect_ref_rows(CollectRefRowsArgs {
        refs: &refs,
        repos: &[],
        active_repo_name: None,
        commits: &[],
        commit_repo_names: &owners,
        query: "",
        collapsed_mask: 0,
        group_by_repo: true,
        origin_collapsed: false,
        expanded_repos: &expanded,
        selected_repo_section: None,
    });
    assert!(!rows.iter().any(|r| matches!(
        r,
        RefRow::Entry { label, .. } if label == "origin" || label == "HEAD"
    )));
    assert!(rows.iter().any(|r| matches!(
        r,
        RefRow::Entry { label, .. } if label == "main"
    )));
}

#[test]
fn en_us_files_count_uses_singular_and_plural_forms() {
    use crate::workbench_app::i18n::tr_args_in;
    use kode_core::i18n::{ArgValue, LocaleId};

    let one = tr_args_in(
        LocaleId::EnUs,
        "git-w21-files-count",
        &[("count", ArgValue::Int(1))],
    );
    let two = tr_args_in(
        LocaleId::EnUs,
        "git-w21-files-count",
        &[("count", ArgValue::Int(2))],
    );
    let zh_one = tr_args_in(
        LocaleId::ZhCn,
        "git-w21-files-count",
        &[("count", ArgValue::Int(1))],
    );
    assert_eq!(one, "1 file");
    assert_eq!(two, "2 files");
    assert_eq!(zh_one, "1 个文件");
}

#[test]
fn grouped_tags_display_exact_owning_repo_not_first_repo() {
    let dir = std::env::temp_dir().join(format!("kode-w22b-tag-owner-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let beta_dir = dir.join("repo-beta");
    std::fs::create_dir_all(&beta_dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    for args in [
        vec!["init", "--quiet", "-b", "main"],
        vec!["config", "user.name", "Kode W22b"],
        vec!["config", "user.email", "w22b@kode.local"],
    ] {
        let out = std::process::Command::new("git").current_dir(&beta_dir).args(args).output()
            .unwrap_or_else(|e| panic!("git: {e}"));
        assert!(out.status.success());
    }
    std::fs::write(beta_dir.join("beta.rs"), "fn beta() {}\n").unwrap_or_else(|e| panic!("{e}"));
    for args in [
        vec!["add", "beta.rs"],
        vec!["commit", "--quiet", "-m", "beta release"],
        vec!["tag", "v0.1"],
    ] {
        let out = std::process::Command::new("git").current_dir(&beta_dir).args(args).output()
            .unwrap_or_else(|e| panic!("git: {e}"));
        assert!(out.status.success());
    }
    let repo = GitCliRepo::open(&beta_dir).unwrap_or_else(|e| panic!("open: {e}"));
    let refs = load_refs(&repo).unwrap_or_else(|e| panic!("load_refs: {e}"));
    let mut paginator = GraphPaginator::new(GitLogFilter::default(), 20);
    paginator.load_next_page(&repo).unwrap_or_else(|e| panic!("load page: {e}"));
    let commits = paginator.commits().to_vec();
    let mut owners = HashMap::new();
    for c in &commits {
        owners.insert(c.handle, "repo-beta".to_owned());
    }
    let repos = vec![
        GitRepoUiEntry { index: 0, name: "repo-alpha".to_owned(), branch: "main".to_owned(), branches: vec!["main".to_owned()], ..GitRepoUiEntry::default() },
        GitRepoUiEntry { index: 1, name: "repo-beta".to_owned(), branch: "main".to_owned(), branches: vec!["main".to_owned()], ..GitRepoUiEntry::default() },
    ];
    let expanded = BTreeSet::new();
    // Even when active_repo_name points at repo-alpha, tag target OID resolves to repo-beta.
    let rows = collect_ref_rows(CollectRefRowsArgs {
        refs: &refs, repos: &repos, active_repo_name: Some("repo-alpha"),
        commits: &commits, commit_repo_names: &owners, query: "",
        collapsed_mask: 0, group_by_repo: true, origin_collapsed: false,
        expanded_repos: &expanded, selected_repo_section: None,
    });
    let tag_labels: Vec<&str> = rows.iter().filter_map(|r| match r {
        RefRow::Entry { entry, label, .. } if entry.kind == GitRefKind::Tag => Some(label.as_str()),
        _ => None,
    }).collect();
    assert_eq!(tag_labels, vec!["v0.1 (repo-beta)"]);

    // Even without commit match, fallback uses active_repo_name rather than repos[0].
    let empty_owners = HashMap::new();
    let fallback_rows = collect_ref_rows(CollectRefRowsArgs {
        refs: &refs, repos: &repos, active_repo_name: Some("repo-beta"),
        commits: &[], commit_repo_names: &empty_owners, query: "",
        collapsed_mask: 0, group_by_repo: true, origin_collapsed: false,
        expanded_repos: &expanded, selected_repo_section: None,
    });
    let fallback_labels: Vec<&str> = fallback_rows.iter().filter_map(|r| match r {
        RefRow::Entry { entry, label, .. } if entry.kind == GitRefKind::Tag => Some(label.as_str()),
        _ => None,
    }).collect();
    assert_eq!(fallback_labels, vec!["v0.1 (repo-beta)"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ahead_behind_formatter_omits_zeros_and_formats_all_states() {
    use super::rows::format_ahead_behind;
    assert_eq!(format_ahead_behind(0, 0), None);
    assert_eq!(format_ahead_behind(3, 0), Some("↑3".to_owned()));
    assert_eq!(format_ahead_behind(0, 4), Some("↓4".to_owned()));
    assert_eq!(format_ahead_behind(2, 5), Some("↑2 ↓5".to_owned()));
}

#[test]
fn stash_marker_entries_are_excluded_from_tag_section_in_branch_tree() {
    let mut refs = fixture_refs();
    refs.push(entry(GitRefKind::Tag, "stash@{0}", "refs/stash@{0}", false));
    let expanded = BTreeSet::new();
    let owners = HashMap::new();
    let rows = collect_ref_rows(CollectRefRowsArgs {
        refs: &refs,
        repos: &[],
        active_repo_name: None,
        commits: &[],
        commit_repo_names: &owners,
        query: "",
        collapsed_mask: 0,
        group_by_repo: true,
        origin_collapsed: false,
        expanded_repos: &expanded,
        selected_repo_section: None,
    });
    assert!(!rows.iter().any(|r| matches!(
        r,
        RefRow::Entry { entry, .. } if entry.name.starts_with("stash@{")
    )));
    assert!(rows.iter().any(|r| matches!(
        r,
        RefRow::Entry { entry, .. } if entry.name == "v0.1.0"
    )));
}
