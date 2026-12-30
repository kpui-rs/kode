// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 6 unit and integration tests for the 1:1 IDEA Commit panel polish.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_git::{ChangeTreeEntry, GitCliRepo, StageCheckState, build_change_entries};
use kpui::prelude::WindowId;
use kpui::types::{Color, VectorCommand};

use super::actions::{CommitE2Msg, reduce_commit_e2};
use super::menus::CommitMenuKind;
use super::tree::commit_tree_row_count;
use super::widgets::{
    BucketSummary, checkbox_commands, group_icon, rollback_icon_commands, split_parent_and_name,
};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::CommitGroup;
use crate::workbench_app::theme::UiTheme;

static NEXT_W6_ID: AtomicU64 = AtomicU64::new(1);

struct TempRepo(PathBuf);

impl TempRepo {
    fn new(tag: &str) -> Self {
        let id = NEXT_W6_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w6-commit-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let repo = Self(dir);
        repo.git(&["init", "--quiet", "-b", "main"]);
        repo.git(&["config", "user.name", "Kode W6"]);
        repo.git(&["config", "user.email", "w6@kode.local"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        std::fs::write(path, content).unwrap_or_else(|e| panic!("write {rel}: {e}"));
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn entries(&self) -> Vec<ChangeTreeEntry> {
        let repo = GitCliRepo::open(&self.0).unwrap_or_else(|e| panic!("open: {e}"));
        build_change_entries(
            repo.status()
                .unwrap_or_else(|e| panic!("status: {e}"))
                .entries(),
        )
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn commit_toolbar_matches_compact_w21_reference_controls() {
    let commit_src = include_str!("../commit.rs");
    assert!(!commit_src.contains("emit_toolbar_git_ops"));
    assert!(!commit_src.contains("KodeIcon::ArrowDown"));
    assert!(!commit_src.contains("KodeIcon::ArrowUp"));
    assert!(!commit_src.contains("KodeIcon::ArrowRight"));
    assert!(!commit_src.contains("KodeIcon::Info"));
    assert!(!commit_src.contains("emit_drawers("));

    for expected in [
        "KodeIcon::Refresh", "emit_rollback_button", "KodeIcon::GoToDef",
        "emit_shelve_button", "KodeIcon::Preview", "emit_toolbar_v_divider",
        "KodeIcon::Locate", "KodeIcon::ExpandAll", "KodeIcon::CollapseAll",
    ] {
        assert!(commit_src.contains(expected), "toolbar missing expected 1:1 control: {expected}");
    }
    assert_eq!(group_icon(CommitGroup::Status), KodeIcon::GroupByStatus);
    assert_eq!(group_icon(CommitGroup::Directory), KodeIcon::GroupByDir);
    assert_eq!(group_icon(CommitGroup::Flat), KodeIcon::ListFlat);
}

#[test]
fn commit_panel_replaces_raw_unicode_glyphs_and_row_button_clutter() {
    let files = [
        ("composer.rs", include_str!("composer.rs")),
        ("drawers.rs", include_str!("drawers.rs")),
        ("tree.rs", include_str!("tree.rs")),
        ("tree_rows.rs", include_str!("tree_rows.rs")),
        ("widgets.rs", include_str!("widgets.rs")),
        ("menus.rs", include_str!("menus.rs")),
    ];
    for (name, src) in files {
        for forbidden in ["\u{2611}", "\u{2610}", "\u{25B8}", "\u{25BE}"] {
            assert!(
                !src.contains(forbidden),
                "{name} must not contain raw Unicode glyph {forbidden:?}"
            );
        }
    }

    // Permanent per-row File/Plus/Trash buttons must be gone from tree_rows.rs.
    let tree_rows_src = include_str!("tree_rows.rs");
    assert!(!tree_rows_src.contains("KodeIcon::Trash"));
    assert!(!tree_rows_src.contains("KodeIcon::Plus"));
    assert!(tree_rows_src.contains("on_double_click"));
    assert!(tree_rows_src.contains("on_secondary_click"));

    // All displaced actions remain reachable inside menus.rs.
    let menus_src = include_str!("menus.rs");
    for action in [
        "CommitE2Msg::OpenDiff", "context.routes.open_file", "context.routes.toggle_stage_file",
        "CommitE2Msg::AddToGitignore", "context.routes.extra_w9.commit_discard_file",
        "CommitE2Msg::StashApply", "CommitE2Msg::StashPopAt", "CommitE2Msg::StashDiff",
        "CommitE2Msg::StashDropPrompt", "CommitE2Msg::StashSave", "CommitE2Msg::StashPop",
        "CommitE2Msg::ToggleBlame", "CommitE2Msg::ToggleMode", "Command::UpdateProject",
        "CommitE2Msg::OpenPushPreview", "G3Command::GitLogFetch", "CommitE2Msg::SetGroupBy",
    ] {
        assert!(menus_src.contains(action), "menus.rs lost reachable action: {action}");
    }

    // Composer keeps flex spacer before the far-right gear icon and omits the legacy counter.
    let composer_src = include_str!("composer.rs");
    assert!(composer_src.contains("emit_checkbox"));
    assert!(composer_src.contains("spacer(writer, context"));
    assert!(!composer_src.contains("{len}/50"));
    assert!(!tree_rows_src.contains("entry.badge()"));
}

#[test]
fn vector_checkbox_and_rollback_icon_are_distinct_in_dark_and_light() {
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let colors = theme.colors();

        let unchecked = checkbox_commands(StageCheckState::Unstaged, colors);
        assert_eq!(unchecked.len(), 1);
        match &unchecked[0] {
            VectorCommand::FillPolygon { points, color } => {
                assert_ne!(
                    *color, colors.dock,
                    "unchecked border must remain visible in {theme:?}"
                );
                let min_x = points.iter().map(|p| p.x.0).fold(f32::INFINITY, f32::min);
                let max_x = points.iter().map(|p| p.x.0).fold(f32::NEG_INFINITY, f32::max);
                let min_y = points.iter().map(|p| p.y.0).fold(f32::INFINITY, f32::min);
                let max_y = points.iter().map(|p| p.y.0).fold(f32::NEG_INFINITY, f32::max);
                assert!(
                    min_x >= 0.0 && max_x <= 14.0 && min_y >= 0.0 && max_y <= 14.0,
                    "unchecked checkbox ring must fit inside 14x14 canvas: ({min_x},{min_y})..({max_x},{max_y})"
                );
                assert!(
                    (max_x - min_x) >= 11.5 && (max_y - min_y) >= 11.5,
                    "unchecked checkbox ring must close all 4 sides: ({min_x},{min_y})..({max_x},{max_y})"
                );
                assert!(
                    points.iter().filter(|p| (p.y.0 - max_y).abs() < 0.05).count() >= 2,
                    "unchecked checkbox ring must contain a full bottom horizontal edge"
                );
            }
            other => panic!("expected hollow FillPolygon checkbox ring, got {other:?}"),
        }

        let checked = checkbox_commands(StageCheckState::FullyStaged, colors);
        assert_eq!(checked.len(), 2);
        assert!(matches!(
            checked[0],
            VectorCommand::FillPolygon { color, .. } if color == colors.accent_fill
        ));
        assert!(matches!(
            checked[1],
            VectorCommand::StrokePolyline { ref points, color, .. }
                if points.len() == 3 && color == Color::WHITE
        ));

        let partial = checkbox_commands(StageCheckState::PartiallyStaged, colors);
        assert_eq!(partial.len(), 2);
        assert!(matches!(
            partial[0],
            VectorCommand::FillPolygon { color, .. } if color == colors.accent_fill
        ));
        assert!(matches!(
            partial[1],
            VectorCommand::Line { color, .. } if color == Color::WHITE
        ));

        let conflict = checkbox_commands(StageCheckState::Conflict, colors);
        assert_eq!(conflict.len(), 3);
        assert!(matches!(
            conflict[0],
            VectorCommand::FillPolygon { color, .. } if color == colors.err
        ));

        let rollback = rollback_icon_commands(colors.text_muted);
        assert_eq!(rollback.len(), 2);
        for cmd in rollback {
            if let VectorCommand::StrokePolyline { points, .. } = cmd {
                for pt in points {
                    assert!((0.0..=16.0).contains(&pt.x.0) && (0.0..=16.0).contains(&pt.y.0));
                }
            }
        }
    }
}

#[test]
fn dual_root_buckets_partition_and_stage_independently() {
    let repo = TempRepo::new("dual-roots");
    repo.write("src/tracked.rs", "fn a() {}\n");
    repo.git(&["add", "src/tracked.rs"]);
    repo.git(&["commit", "--quiet", "-m", "init"]);

    repo.write("src/tracked.rs", "fn a() { 1; }\n");
    repo.write("notes/todo.txt", "todo\n");

    let entries = repo.entries();
    assert_eq!(entries.len(), 2);
    // Flat: Changes root + tracked.rs + Unversioned Files root + todo.txt = 4 rows.
    assert_eq!(
        commit_tree_row_count(&entries, CommitGroup::Flat, &BTreeSet::new(), false),
        4
    );
    // Directory: Changes root + src/ + tracked.rs + Unversioned Files root + notes/ + todo.txt = 6.
    assert_eq!(
        commit_tree_row_count(&entries, CommitGroup::Directory, &BTreeSet::new(), false),
        6
    );
    // Status in Changelist mode drops redundant Unstaged header and matches hierarchical Directory = 6.
    assert_eq!(
        commit_tree_row_count(&entries, CommitGroup::Status, &BTreeSet::new(), false),
        6
    );
    // Status in Staging mode keeps Unstaged header: Changes root + Unstaged + tracked.rs + Unversioned + todo.txt = 5.
    assert_eq!(
        commit_tree_row_count(&entries, CommitGroup::Status, &BTreeSet::new(), true),
        5
    );

    let tracked_refs: Vec<&ChangeTreeEntry> = entries.iter().filter(|e| !e.is_untracked()).collect();
    let untracked_refs: Vec<&ChangeTreeEntry> = entries.iter().filter(|e| e.is_untracked()).collect();
    assert_eq!(
        BucketSummary::from_entries(&tracked_refs),
        BucketSummary {
            total: 1,
            state: StageCheckState::Unstaged,
        }
    );
    assert_eq!(
        BucketSummary::from_entries(&untracked_refs),
        BucketSummary {
            total: 1,
            state: StageCheckState::Unstaged,
        }
    );

    let wb = KodeWorkbench::new(&repo.0).unwrap_or_else(|e| panic!("wb: {e}"));
    let mut state = WorkbenchState::new(
        Rc::new(RefCell::new(wb)),
        WindowId::new(1, NonZeroU32::MIN),
    );
    // Staging Unversioned Files must NOT touch tracked Changes.
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleStageUnversionedRoot)
        .unwrap_or_else(|e| panic!("stage unversioned: {e}"));
    {
        let ctrl = state.controller.borrow();
        assert_eq!(
            ctrl.stage_state_for("notes/todo.txt"),
            Some(StageCheckState::FullyStaged)
        );
        assert_eq!(
            ctrl.stage_state_for("src/tracked.rs"),
            Some(StageCheckState::Unstaged)
        );
    }

    // Group menu toggles and sets commit_group cleanly.
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleGroupMenu).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_drawers.active_menu, CommitMenuKind::GroupBy);
    reduce_commit_e2(&mut state, CommitE2Msg::SetGroupBy(2)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_group, CommitGroup::Flat);
    assert_eq!(state.shell.commit_drawers.active_menu, CommitMenuKind::None);
}

#[test]
fn new_commit_e2_messages_round_trip_and_split_paths() {
    for msg in [
        CommitE2Msg::ToggleGroupMenu,
        CommitE2Msg::ToggleMoreMenu,
        CommitE2Msg::CloseMenu,
        CommitE2Msg::SetGroupBy(0),
        CommitE2Msg::SetGroupBy(1),
        CommitE2Msg::SetGroupBy(2),
        CommitE2Msg::OpenRowContextMenu(17),
        CommitE2Msg::OpenStashContextMenu(3),
        CommitE2Msg::RequestDiscardPath(9),
        CommitE2Msg::RollbackSelected,
        CommitE2Msg::OpenSelectedDiff,
        CommitE2Msg::ToggleChangesRoot,
        CommitE2Msg::ToggleUnversionedRoot,
        CommitE2Msg::ToggleStageChangesRoot,
        CommitE2Msg::ToggleStageUnversionedRoot,
    ] {
        assert_eq!(CommitE2Msg::decode(msg.encode()), msg);
    }

    assert_eq!(split_parent_and_name("Cargo.toml"), ("", "Cargo.toml"));
    assert_eq!(split_parent_and_name("src/main.rs"), ("src", "main.rs"));
    assert_eq!(
        split_parent_and_name("apps/kode/src/ui/commit.rs"),
        ("apps/kode/src/ui", "commit.rs")
    );
}

#[derive(Debug)]
struct MrCommitHost {
    window_id: WindowId,
    viewport: kpui::prelude::Size<kpui::prelude::Px>,
    platform: kpui::platform::MockPlatformHost,
}

impl kpui::host::RuntimeHost for MrCommitHost {
    fn window_id(&self) -> Option<WindowId> { Some(self.window_id) }
    fn viewport(&self) -> kpui::prelude::Size<kpui::prelude::Px> { self.viewport }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor { kpui::prelude::ScaleFactor::STANDARD_1X }
    fn platform_host(&mut self) -> Option<&mut dyn kpui::platform::PlatformHost> { Some(&mut self.platform) }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities { platform_events: true, text_shaping: false, frame_presentation: false }
    }
}

impl crate::fixture::host::HitTestHostExt for MrCommitHost {}

fn init_dirty_sub_repo(dir: &std::path::Path, file: &str, init_body: &str, dirty_body: &str, untracked: &str) {
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    for args in [&["init", "--quiet", "-b", "main"][..], &["config", "user.name", "Kode W8"][..], &["config", "user.email", "w8@kode.local"][..]] {
        let out = Command::new("git").current_dir(dir).args(args).output().unwrap_or_else(|e| panic!("{e}"));
        assert!(out.status.success(), "git {args:?} failed");
    }
    std::fs::write(dir.join(file), init_body).unwrap_or_else(|e| panic!("{e}"));
    for args in [&["add", file][..], &["commit", "--quiet", "-m", "init"][..]] {
        let out = Command::new("git").current_dir(dir).args(args).output().unwrap_or_else(|e| panic!("{e}"));
        assert!(out.status.success(), "git {args:?} failed");
    }
    std::fs::write(dir.join(file), dirty_body).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(dir.join(untracked), "new\n").unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn multi_repo_commit_panel_renders_checkboxes_icons_and_accurate_footer_for_all_repos() {
    use std::time::{Duration, Instant};
    use kode_git::{DEFAULT_REPO_SCAN_DEPTH, discover_workspace_repos};
    use kpui::platform::{MockPlatformHost, PlatformHost, WindowConfig};
    use kpui::prelude::{NodeKey, Px, Size};
    use crate::fixture::create_workbench_runtime_with_settings;
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::shell_state::SettingsState;

    let root = std::env::temp_dir().join(format!("kode-w6-mr-commit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    init_dirty_sub_repo(&root.join("repo-alpha"), "modified_alpha.rs", "fn a() {}\n", "fn a() { 1; }\n", "untracked_alpha.rs");
    init_dirty_sub_repo(&root.join("repo-beta"), "modified_beta.ts", "export const a = 1;\n", "export const a = 2;\n", "untracked_beta.md");

    let viewport = Size::new(Px(1280.0), Px(820.0));
    let mut platform = MockPlatformHost::new();
    let window_id = platform.create_window(WindowConfig::new("mr-commit", viewport)).unwrap_or_else(|e| panic!("{e}"));
    let host = MrCommitHost { window_id, viewport, platform };
    let mut session = create_workbench_runtime_with_settings(
        &crate::workbench_app::WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &root,
        window_id,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"));
    let repos = discover_workspace_repos(&root, DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 2);
    session.controller.borrow_mut().apply_discovered_repos(repos, Some(0), None, None);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let _ = session.controller.borrow_mut().poll_async_services();
        if session.controller.borrow().git_multi_status_rev() > 0 { break; }
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::SelectGitLogRepo(0)));
    let _ = session.dispatch_message(WorkbenchMsg::OpenCommit);
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild failed: {e}"));
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let tree_root = NodeKey::from_str("kode/commit").child(10).child(2);
    for repo_idx in 0_u64..2 {
        let group = tree_root.child(100 + repo_idx * 1_000);
        for row_idx in 0_u64..2 {
            let row = group.child(100 + row_idx);
            assert!(slots.iter().any(|slot| slot.key == row.child(1)), "repo {repo_idx} row {row_idx} missing checkbox");
            assert!(slots.iter().any(|slot| slot.key == row.child(2)), "repo {repo_idx} row {row_idx} missing icon");
        }
    }
    let texts: Vec<&str> = slots.iter().filter_map(|s| session.runtime.kernel().committed_text(session.scopes.left, s)).collect();
    assert!(texts.contains(&"Changes"), "texts={texts:?}");
    assert!(texts.contains(&"4 files"), "texts={texts:?}");
    assert!(texts.contains(&"Commit"), "texts={texts:?}");
    assert!(texts.contains(&"Commit and Push..."), "texts={texts:?}");
    assert!(!texts.contains(&"No changes"));
    assert!(!texts.iter().any(|t| t.starts_with("Commit (")), "texts={texts:?}");
    assert!(!texts.iter().any(|t| *t == "M" || *t == "U" || *t == "D"), "badges leaked: {texts:?}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn single_repo_dirty_footer_summarizes_changes_instead_of_no_changes() {
    use super::composer::hints::dirty_changes_summary;
    use crate::workbench_app::controller::git_multi_repo::GitMultiRepoUi;
    use crate::workbench_app::i18n::{tr_args_in, tr_count_in, tr_in};
    use kode_core::i18n::{ArgValue, LocaleId};

    let multi = GitMultiRepoUi::default();
    assert_eq!(dirty_changes_summary(&multi, 0), None);
    assert_eq!(dirty_changes_summary(&multi, 1).as_deref(), Some("1 change"));
    assert_eq!(dirty_changes_summary(&multi, 2).as_deref(), Some("2 changes"));

    assert_eq!(tr_in(LocaleId::ZhCn, "git-commit-bucket-changes"), "更改");
    assert_eq!(tr_in(LocaleId::ZhCn, "git-commit-bucket-unversioned"), "未跟踪文件");
    assert_eq!(tr_count_in(LocaleId::ZhCn, "git-commit-dirty-count", 2), "2 处更改");
    let changes = tr_count_in(LocaleId::ZhCn, "git-commit-dirty-count", 3);
    let repos = tr_count_in(LocaleId::ZhCn, "git-commit-dirty-repos-count", 2);
    assert_eq!(
        tr_args_in(
            LocaleId::ZhCn,
            "git-commit-dirty-multi",
            &[("changes", ArgValue::Str(&changes)), ("repos", ArgValue::Str(&repos))]
        ),
        "2 个仓库共 3 处更改"
    );
}

#[test]
fn clean_commit_panel_does_not_duplicate_no_changes_in_footer() {
    use kpui::platform::{MockPlatformHost, PlatformHost, WindowConfig};
    use kpui::prelude::{Px, Size};
    use crate::fixture::create_workbench_runtime_with_settings;
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::shell_state::SettingsState;

    let repo = TempRepo::new("clean-footer");
    repo.write("tracked.txt", "clean\n");
    repo.git(&["add", "tracked.txt"]);
    repo.git(&["commit", "--quiet", "-m", "initial"]);

    let viewport = Size::new(Px(1280.0), Px(820.0));
    let mut platform = MockPlatformHost::new();
    let window_id = platform.create_window(WindowConfig::new("clean-commit", viewport)).unwrap_or_else(|e| panic!("{e}"));
    let host = MrCommitHost { window_id, viewport, platform };
    let mut session = create_workbench_runtime_with_settings(&crate::workbench_app::WorkbenchSettings::new(), SettingsState::default(), host, &repo.0, window_id).unwrap_or_else(|e| panic!("runtime init: {e}"));
    let repos = kode_git::discover_workspace_repos(&repo.0, kode_git::DEFAULT_REPO_SCAN_DEPTH);
    session.controller.borrow_mut().apply_discovered_repos(repos, Some(0), None, None);
    let dl = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::time::Instant::now() < dl && session.controller.borrow().git_multi_status_rev() == 0 { let _ = session.controller.borrow_mut().poll_async_services(); std::thread::sleep(std::time::Duration::from_millis(5)); }
    let _ = session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::SelectGitLogRepo(0)));
    let _ = session.dispatch_message(WorkbenchMsg::OpenCommit);
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild failed: {e}"));
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let texts: Vec<&str> = slots.iter().filter_map(|s| session.runtime.kernel().committed_text(session.scopes.left, s)).collect();
    assert_eq!(texts.iter().filter(|&&t| t == "No changes").count(), 1, "texts={texts:?}");
    assert!(texts.contains(&"Commit"), "texts={texts:?}");
    assert!(texts.contains(&"Commit and Push..."), "texts={texts:?}");
    assert!(!texts.iter().any(|t| t.starts_with("Commit (")), "texts={texts:?}");
}
