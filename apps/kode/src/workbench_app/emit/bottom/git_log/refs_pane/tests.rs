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
            RefRow::Header { title, .. } => Some(title.as_str()),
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
            RefRow::Header { title, count, .. } => Some((title.as_str(), *count)),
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
    assert_eq!(zh("git-panel-commit"), "提交");
    assert_eq!(zh("git-details-branches"), "分支");
    assert_eq!(zh("git-details-parent"), "父提交");
    assert_eq!(zh("git-details-hint-click"), "单击");
    assert_eq!(zh("git-details-hint-diff"), "差异");
    assert_eq!(zh("git-details-hint-rclick"), "右键");
    assert_eq!(zh("git-details-hint-menu"), "菜单");
    assert_eq!(zh("git-details-hint-tab"), "Tab");
    assert_eq!(zh("git-details-hint-files"), "文件");
    assert_eq!(zh("git-details-tab-details"), "详情");
    assert_eq!(
        tr_args_in(LocaleId::ZhCn, "git-details-tab-files", &[("count", ArgValue::Int(1))]),
        "文件 (1)"
    );
    assert_eq!(tr_in(LocaleId::EnUs, "git-details-tab-details"), "Details");
    assert_eq!(
        tr_args_in(LocaleId::EnUs, "git-details-tab-files", &[("count", ArgValue::Int(1))]),
        "Files (1)"
    );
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

#[derive(Debug)]
struct GitLogTestHost {
    window_id: kpui::prelude::WindowId,
    viewport: kpui::prelude::Size<kpui::prelude::Px>,
    platform: kpui::platform::MockPlatformHost,
}

impl kpui::host::RuntimeHost for GitLogTestHost {
    fn window_id(&self) -> Option<kpui::prelude::WindowId> { Some(self.window_id) }
    fn viewport(&self) -> kpui::prelude::Size<kpui::prelude::Px> { self.viewport }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor { kpui::prelude::ScaleFactor::STANDARD_1X }
    fn platform_host(&mut self) -> Option<&mut dyn kpui::platform::PlatformHost> { Some(&mut self.platform) }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities { platform_events: true, text_shaping: false, frame_presentation: false }
    }
}

impl crate::fixture::host::HitTestHostExt for GitLogTestHost {}

fn init_sample_git_repo(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir repo: {e}"));
    let run = |args: &[&str]| {
        let out = std::process::Command::new("git").current_dir(dir).args(args).output().unwrap_or_else(|e| panic!("{e}"));
        assert!(out.status.success(), "git {args:?} failed");
    };
    run(&["init", "--quiet", "-b", "main"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "user.name", "Test"]);
    std::fs::write(dir.join("README.md"), "# repo\n").unwrap_or_else(|e| panic!("{e}"));
    run(&["add", "README.md"]);
    run(&["commit", "--quiet", "-m", "init"]);
}

#[test]
fn git_log_multi_repo_selector_emits_three_repos_without_duplicate_layout_override() {
    use std::time::{Duration, Instant};
    use kode_git::{DEFAULT_REPO_SCAN_DEPTH, discover_workspace_repos};
    use kpui::platform::{MockPlatformHost, PlatformHost, WindowConfig};
    use kpui::prelude::{NodeKey, Px, Size};
    use crate::fixture::create_workbench_runtime_with_settings;
    use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::shell_state::SettingsState;

    let dir = std::env::temp_dir().join(format!("kode-gitlog-3repo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for name in ["kpui", "kode", "kpui-docs"] {
        init_sample_git_repo(&dir.join("code").join(name));
    }
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let mut platform = MockPlatformHost::new();
    let window_id = platform.create_window(WindowConfig::new("git-log-3repo", viewport)).unwrap_or_else(|e| panic!("{e}"));
    let host = GitLogTestHost { window_id, viewport, platform };
    let mut session = create_workbench_runtime_with_settings(
        &crate::workbench_app::WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir,
        window_id,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));

    let repos = discover_workspace_repos(&dir, DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 3);
    session.controller.borrow_mut().apply_discovered_repos(repos, Some(0), None, None);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let _ = session.controller.borrow_mut().poll_async_services();
        if session.controller.borrow().git_multi_status_rev() > 0 { break; }
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::SelectGitLogRepo(0)));
    let _ = session.dispatch_message(WorkbenchMsg::OpenGitLog);
    let rebuild = session.runtime.rebuild_frame();
    assert!(rebuild.is_ok(), "multi-repo Git Log emit must succeed without DuplicateLayoutOverride: {rebuild:?}");
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.bottom).unwrap_or(&[]);
    let repo_root = NodeKey::from_str("kode/git_log/root").child(3).child(5);
    for idx in 0..3_u64 {
        let swatch = repo_root.child(10 + idx).child(2);
        assert!(slots.iter().any(|slot| slot.key == swatch), "missing swatch slot for repo {idx}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
