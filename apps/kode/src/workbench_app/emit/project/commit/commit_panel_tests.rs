// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated Commit panel tests: toolbar parity, glyphs, vector checkbox/rollback,
//! dual-root buckets, multi-repo stage/checkbox/diff/a11y, and stash reload.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use kode_git::{
    ChangeTreeEntry, DEFAULT_REPO_SCAN_DEPTH, DiffCompareMode, GitCliRepo, StageCheckState,
    build_change_entries, discover_workspace_repos,
};
use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};
use kpui::prelude::{NodeKey, Px, ScaleFactor, SemanticRole, Size, WindowId};
use kpui::types::{Color, VectorCommand};

use super::actions::{CommitE2Msg, reduce_commit_e2};
use super::actions_ops::preferred_diff_mode_for_entry;
use super::composer::hints::{CommitBlocker, format_blocker_hint};
use super::menus::CommitMenuKind;
use super::staged_commit_count;
use super::tree::commit_tree_row_count;
use super::widgets::{
    BucketSummary, checkbox_commands, group_icon, rollback_icon_commands, split_parent_and_name,
};
use crate::fixture::{WorkbenchSession, create_workbench_runtime_with_settings};
use crate::icons::KodeIcon;
use crate::test_support::{TempWorkspace, run_git};
use crate::workbench_app::WorkbenchSettings;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{ActiveInput, CommitGroup, PanelId, SettingsState};
use crate::workbench_app::theme::UiTheme;

#[derive(Debug)]
struct CommitTestHost {
    window_id: WindowId,
    viewport: Size<Px>,
    platform: MockPlatformHost,
}

impl kpui::host::RuntimeHost for CommitTestHost {
    fn window_id(&self) -> Option<WindowId> { Some(self.window_id) }
    fn viewport(&self) -> Size<Px> { self.viewport }
    fn scale_factor(&self) -> ScaleFactor { ScaleFactor::STANDARD_1X }
    fn platform_host(&mut self) -> Option<&mut dyn PlatformHost> { Some(&mut self.platform) }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities { platform_events: true, text_shaping: false, frame_presentation: false }
    }
}

impl crate::fixture::host::HitTestHostExt for CommitTestHost {}

fn init_commit_repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    run_git(dir, &["init", "--quiet", "-b", "main"]);
    run_git(dir, &["config", "user.name", "kongweiguang"]);
    run_git(dir, &["config", "user.email", "240524885@qq.com"]);
    run_git(dir, &["config", "core.autocrlf", "false"]);
}

fn init_dirty_repo(dir: &Path, file: &str, init_body: &str, dirty_body: &str, untracked: Option<&str>) {
    init_commit_repo(dir);
    std::fs::write(dir.join(file), init_body).unwrap_or_else(|e| panic!("write init: {e}"));
    run_git(dir, &["add", file]);
    run_git(dir, &["commit", "--quiet", "-m", "initial"]);
    std::fs::write(dir.join(file), dirty_body).unwrap_or_else(|e| panic!("write dirty: {e}"));
    if let Some(u) = untracked {
        std::fs::write(dir.join(u), "new\n").unwrap_or_else(|e| panic!("write untracked: {e}"));
    }
}

fn new_session(root: &Path) -> WorkbenchSession<CommitTestHost> {
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let mut platform = MockPlatformHost::new();
    let window_id = platform.create_window(WindowConfig::new("commit-panel", viewport)).unwrap_or_else(|e| panic!("{e}"));
    create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default(), CommitTestHost { window_id, viewport, platform }, root, window_id)
        .unwrap_or_else(|e| panic!("runtime init: {e}"))
}

fn wait_multi_rev(session: &WorkbenchSession<CommitTestHost>) {
    let dl = Instant::now() + Duration::from_secs(10);
    while Instant::now() < dl && session.controller.borrow().git_multi_status_rev() == 0 {
        let _ = session.controller.borrow_mut().poll_async_services();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn commit_toolbar_matches_compact_reference_controls_and_replaces_glyphs() {
    let commit_src = include_str!("../commit.rs");
    for absent in ["emit_toolbar_git_ops", "KodeIcon::ArrowDown", "KodeIcon::ArrowUp", "KodeIcon::ArrowRight", "KodeIcon::Info", "emit_drawers("] {
        assert!(!commit_src.contains(absent), "unexpected {absent}");
    }
    for present in ["KodeIcon::Refresh", "emit_rollback_button", "KodeIcon::GoToDef", "emit_shelve_button", "KodeIcon::Preview", "emit_toolbar_v_divider", "KodeIcon::Locate", "KodeIcon::ExpandAll", "KodeIcon::CollapseAll"] {
        assert!(commit_src.contains(present), "missing {present}");
    }
    assert_eq!(group_icon(CommitGroup::Status), KodeIcon::GroupByStatus);
    assert_eq!(group_icon(CommitGroup::Directory), KodeIcon::GroupByDir);
    assert_eq!(group_icon(CommitGroup::Flat), KodeIcon::ListFlat);

    for (name, src) in [("composer.rs", include_str!("composer.rs")), ("drawers.rs", include_str!("drawers.rs")), ("tree.rs", include_str!("tree.rs")), ("tree_rows.rs", include_str!("tree_rows.rs")), ("widgets.rs", include_str!("widgets.rs")), ("menus.rs", include_str!("menus.rs"))] {
        for forbidden in ["\u{2611}", "\u{2610}", "\u{25B8}", "\u{25BE}"] {
            assert!(!src.contains(forbidden), "{name} contains raw glyph {forbidden:?}");
        }
    }
    let tree_rows_src = include_str!("tree_rows.rs");
    assert!(!tree_rows_src.contains("KodeIcon::Trash") && !tree_rows_src.contains("KodeIcon::Plus") && !tree_rows_src.contains("entry.badge()"));
    assert!(tree_rows_src.contains("on_double_click") && tree_rows_src.contains("on_secondary_click"));
    let menus_src = include_str!("menus.rs");
    for action in ["CommitE2Msg::OpenDiff", "CommitE2Msg::JumpToSourcePath", "context.routes.toggle_stage_file", "CommitE2Msg::AddToGitignore", "context.routes.extra_w9.commit_discard_file", "CommitE2Msg::StashApply", "CommitE2Msg::StashPopAt", "CommitE2Msg::StashDiff", "CommitE2Msg::StashDropPrompt", "CommitE2Msg::StashSave", "CommitE2Msg::StashPop", "CommitE2Msg::ToggleBlame", "CommitE2Msg::ToggleMode", "Command::UpdateProject", "CommitE2Msg::OpenPushPreview", "G3Command::GitLogFetch", "CommitE2Msg::SetGroupBy"] {
        assert!(menus_src.contains(action), "menus.rs lost {action}");
    }
    let composer_src = include_str!("composer.rs");
    assert!(composer_src.contains("emit_checkbox") && composer_src.contains("spacer(writer, context") && !composer_src.contains("{len}/50"));
}

#[test]
fn vector_checkbox_and_rollback_icon_are_distinct_in_dark_and_light() {
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let colors = theme.colors();
        let unchecked = checkbox_commands(StageCheckState::Unstaged, colors);
        assert_eq!(unchecked.len(), 1);
        match &unchecked[0] {
            VectorCommand::FillPolygon { points, color } => {
                assert_ne!(*color, colors.dock);
                let (min_x, max_x) = points.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| (a.min(p.x.0), b.max(p.x.0)));
                let (min_y, max_y) = points.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| (a.min(p.y.0), b.max(p.y.0)));
                assert!(min_x >= 0.0 && max_x <= 14.0 && min_y >= 0.0 && max_y <= 14.0);
                assert!((max_x - min_x) >= 11.5 && (max_y - min_y) >= 11.5);
                assert!(points.iter().filter(|p| (p.y.0 - max_y).abs() < 0.05).count() >= 2);
            }
            other => panic!("expected FillPolygon checkbox ring, got {other:?}"),
        }
        let checked = checkbox_commands(StageCheckState::FullyStaged, colors);
        assert!(checked.len() == 2 && matches!(checked[0], VectorCommand::FillPolygon { color, .. } if color == colors.accent_fill) && matches!(checked[1], VectorCommand::StrokePolyline { ref points, color, .. } if points.len() == 3 && color == Color::WHITE));
        let partial = checkbox_commands(StageCheckState::PartiallyStaged, colors);
        assert!(partial.len() == 2 && matches!(partial[0], VectorCommand::FillPolygon { color, .. } if color == colors.accent_fill) && matches!(partial[1], VectorCommand::Line { color, .. } if color == Color::WHITE));
        let conflict = checkbox_commands(StageCheckState::Conflict, colors);
        assert!(conflict.len() == 3 && matches!(conflict[0], VectorCommand::FillPolygon { color, .. } if color == colors.err));
        for cmd in rollback_icon_commands(colors.text_muted) {
            if let VectorCommand::StrokePolyline { points, .. } = cmd {
                assert!(points.iter().all(|pt| (0.0..=16.0).contains(&pt.x.0) && (0.0..=16.0).contains(&pt.y.0)));
            }
        }
    }
}

#[test]
fn dual_root_buckets_partition_stage_independently_and_round_trip_codec() {
    let ws = TempWorkspace::new("dual-roots");
    init_commit_repo(ws.path());
    ws.write("src/tracked.rs", "fn a() {}\n");
    run_git(ws.path(), &["add", "src/tracked.rs"]);
    run_git(ws.path(), &["commit", "--quiet", "-m", "init"]);
    ws.write("src/tracked.rs", "fn a() { 1; }\n");
    ws.write("notes/todo.txt", "todo\n");

    let repo = GitCliRepo::open(ws.path()).unwrap_or_else(|e| panic!("open: {e}"));
    let entries = build_change_entries(repo.status().unwrap_or_else(|e| panic!("status: {e}")).entries());
    assert_eq!(entries.len(), 2);
    assert_eq!(commit_tree_row_count(&entries, CommitGroup::Flat, &BTreeSet::new(), false), 4);
    assert_eq!(commit_tree_row_count(&entries, CommitGroup::Directory, &BTreeSet::new(), false), 6);
    assert_eq!(commit_tree_row_count(&entries, CommitGroup::Status, &BTreeSet::new(), false), 6);
    assert_eq!(commit_tree_row_count(&entries, CommitGroup::Status, &BTreeSet::new(), true), 5);
    let tracked: Vec<&ChangeTreeEntry> = entries.iter().filter(|e| !e.is_untracked()).collect();
    let untracked: Vec<&ChangeTreeEntry> = entries.iter().filter(|e| e.is_untracked()).collect();
    assert_eq!(BucketSummary::from_entries(&tracked), BucketSummary { total: 1, state: StageCheckState::Unstaged });
    assert_eq!(BucketSummary::from_entries(&untracked), BucketSummary { total: 1, state: StageCheckState::Unstaged });

    let wb = KodeWorkbench::new(ws.path()).unwrap_or_else(|e| panic!("wb: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::new(1, NonZeroU32::MIN));
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleStageUnversionedRoot).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.controller.borrow().stage_state_for("notes/todo.txt"), Some(StageCheckState::FullyStaged));
    assert_eq!(state.controller.borrow().stage_state_for("src/tracked.rs"), Some(StageCheckState::Unstaged));
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleGroupMenu).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_drawers.active_menu, CommitMenuKind::GroupBy);
    reduce_commit_e2(&mut state, CommitE2Msg::SetGroupBy(2)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((state.shell.commit_group, state.shell.commit_drawers.active_menu), (CommitGroup::Flat, CommitMenuKind::None));

    for msg in [CommitE2Msg::ToggleGroupMenu, CommitE2Msg::ToggleMoreMenu, CommitE2Msg::CloseMenu, CommitE2Msg::SetGroupBy(0), CommitE2Msg::SetGroupBy(1), CommitE2Msg::SetGroupBy(2), CommitE2Msg::OpenRowContextMenu(17), CommitE2Msg::OpenStashContextMenu(3), CommitE2Msg::RequestDiscardPath(9), CommitE2Msg::RollbackSelected, CommitE2Msg::OpenSelectedDiff, CommitE2Msg::ToggleChangesRoot, CommitE2Msg::ToggleUnversionedRoot, CommitE2Msg::ToggleStageChangesRoot, CommitE2Msg::ToggleStageUnversionedRoot] {
        assert_eq!(CommitE2Msg::decode(msg.encode()), msg);
    }
    assert_eq!(split_parent_and_name("Cargo.toml"), ("", "Cargo.toml"));
    assert_eq!(split_parent_and_name("src/main.rs"), ("src", "main.rs"));
    assert_eq!(split_parent_and_name("apps/kode/src/ui/commit.rs"), ("apps/kode/src/ui", "commit.rs"));
}

#[test]
fn multi_repo_commit_panel_renders_checkboxes_icons_and_footer_and_stages() {
    let ws = TempWorkspace::new("mr-commit");
    init_dirty_repo(&ws.path().join("repo-alpha"), "modified_alpha.rs", "fn a() {}\n", "fn a() { 1; }\n", Some("untracked_alpha.rs"));
    init_dirty_repo(&ws.path().join("repo-beta"), "modified_beta.ts", "export const a = 1;\n", "export const a = 2;\n", Some("untracked_beta.md"));
    let mut session = new_session(ws.path());
    let repos = discover_workspace_repos(ws.path(), DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 2);
    let alpha_repo = GitCliRepo::open(ws.path().join("repo-alpha")).unwrap_or_else(|e| panic!("{e}"));
    let alpha_service = std::sync::Arc::new(kode_git::SharedGitService::new(kode_git::RepoId::new(1), repos[0].dirs.clone()));
    session.controller.borrow_mut().apply_discovered_repos(repos, Some(0), Some(alpha_repo), Some(alpha_service));
    wait_multi_rev(&session);
    let _ = session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::SelectGitLogRepo(0)));
    let _ = session.dispatch_message(WorkbenchMsg::OpenCommit);
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild failed: {e}"));
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let tree_root = NodeKey::from_str("kode/commit").child(10).child(2);
    for repo_idx in 0_u64..2 {
        for row_idx in 0_u64..2 {
            let row = tree_root.child(100 + repo_idx * 1_000).child(100 + row_idx);
            assert!(slots.iter().any(|s| s.key == row.child(1)) && slots.iter().any(|s| s.key == row.child(2)));
        }
    }
    let texts: Vec<&str> = slots.iter().filter_map(|s| session.runtime.kernel().committed_text(session.scopes.left, s)).collect();
    assert!(texts.contains(&"Changes") && texts.contains(&"4 files") && texts.contains(&"Commit") && texts.contains(&"Commit and Push..."));
    assert!(!texts.contains(&"No changes") && !texts.iter().any(|t| t.starts_with("Commit (")) && !texts.iter().any(|t| *t == "M" || *t == "U" || *t == "D"));

    let path_id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("modified_alpha.rs");
    session.dispatch_message(WorkbenchMsg::ToggleStageFile(path_id)).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(st.0.controller.borrow().stage_state_for("modified_alpha.rs"), Some(StageCheckState::FullyStaged));
    assert_eq!(staged_commit_count(st.0.controller.borrow().git_commit_entries()), 1);
    let key = tree_root.child(100).child(100).child(1).child(1);
    let slots2 = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let slot = slots2.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("missing checkbox canvas"));
    assert_eq!(kpui::kernel::SlotKind::from_raw(slot.kind), Some(kpui::kernel::SlotKind::Canvas));
    let cmds = session.runtime.kernel().committed_canvas_commands(session.scopes.left, slot).unwrap_or(&[]);
    assert!(cmds.len() == 2 && matches!(cmds[1], VectorCommand::StrokePolyline { .. }));
}

#[test]
fn single_repo_footer_and_clean_footer_and_i18n_summaries() {
    use super::composer::hints::dirty_changes_summary;
    use crate::workbench_app::controller::git_multi_repo::GitMultiRepoUi;
    use crate::workbench_app::i18n::{tr_args_in, tr_count_in, tr_in};
    use kode_core::i18n::{ArgValue, LocaleId};

    let _locale_guard = crate::workbench_app::i18n::test_locale_guard();
    let prev_locale = crate::workbench_app::i18n::app_locale();
    crate::workbench_app::i18n::set_app_locale(LocaleId::EnUs);
    let multi = GitMultiRepoUi::default();
    assert_eq!(dirty_changes_summary(&multi, 0), None);
    assert_eq!(dirty_changes_summary(&multi, 1).as_deref(), Some("1 change"));
    assert_eq!(dirty_changes_summary(&multi, 2).as_deref(), Some("2 changes"));
    crate::workbench_app::i18n::set_app_locale(prev_locale);
    assert_eq!((tr_in(LocaleId::ZhCn, "git-commit-bucket-changes"), tr_in(LocaleId::ZhCn, "git-commit-bucket-unversioned")), ("更改".to_owned(), "未跟踪文件".to_owned()));
    assert_eq!(tr_count_in(LocaleId::ZhCn, "git-commit-dirty-count", 2), "2 处更改");
    let (ch, rp) = (tr_count_in(LocaleId::ZhCn, "git-commit-dirty-count", 3), tr_count_in(LocaleId::ZhCn, "git-commit-dirty-repos-count", 2));
    assert_eq!(tr_args_in(LocaleId::ZhCn, "git-commit-dirty-multi", &[("changes", ArgValue::Str(&ch)), ("repos", ArgValue::Str(&rp))]), "2 个仓库共 3 处更改");

    let ws = TempWorkspace::new("clean-footer");
    init_commit_repo(ws.path());
    ws.write("tracked.txt", "clean\n");
    run_git(ws.path(), &["add", "tracked.txt"]);
    run_git(ws.path(), &["commit", "--quiet", "-m", "initial"]);
    let mut session = new_session(ws.path());
    let repos = discover_workspace_repos(ws.path(), DEFAULT_REPO_SCAN_DEPTH);
    session.controller.borrow_mut().apply_discovered_repos(repos, Some(0), None, None);
    wait_multi_rev(&session);
    let _ = session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::SelectGitLogRepo(0)));
    let _ = session.dispatch_message(WorkbenchMsg::OpenCommit);
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
    let texts: Vec<&str> = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]).iter().filter_map(|s| session.runtime.kernel().committed_text(session.scopes.left, s)).collect();
    assert!(texts.iter().filter(|&&t| t == "No changes").count() == 1 && texts.contains(&"Commit") && texts.contains(&"Commit and Push...") && !texts.iter().any(|t| t.starts_with("Commit (")));
}

#[test]
fn staged_diff_mode_composer_a11y_routing_and_stash_reload() {
    assert_eq!(preferred_diff_mode_for_entry(Some(StageCheckState::FullyStaged)), DiffCompareMode::HeadVsIndex);
    assert_eq!(preferred_diff_mode_for_entry(Some(StageCheckState::Conflict)), DiffCompareMode::Conflict);
    assert_eq!(preferred_diff_mode_for_entry(Some(StageCheckState::PartiallyStaged)), DiffCompareMode::IndexVsWorktree);
    assert_eq!(preferred_diff_mode_for_entry(Some(StageCheckState::Unstaged)), DiffCompareMode::IndexVsWorktree);
    assert_eq!(preferred_diff_mode_for_entry(None), DiffCompareMode::IndexVsWorktree);
    assert_eq!(format_blocker_hint(&CommitBlocker::EmptyMessage), "");

    let ws = TempWorkspace::new("staged-a11y");
    init_dirty_repo(ws.path(), "alpha.rs", "fn alpha() {}\n", "fn alpha() { println_stub(); }\n", None);
    let mut session = new_session(ws.path());
    session.controller.borrow_mut().open_file("alpha.rs").unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::OpenCommit).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitRefresh).unwrap_or_else(|e| panic!("{e}"));
    let path_id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("alpha.rs");
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::OpenDiff(path_id))).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(session.controller.borrow().git_log().active_diff_target().map(|(_, m)| m), Some(DiffCompareMode::IndexVsWorktree));
    session.dispatch_message(WorkbenchMsg::ToggleStageFile(path_id)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::OpenDiff(path_id))).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(session.controller.borrow().git_log().active_diff_target().map(|(_, m)| m), Some(DiffCompareMode::HeadVsIndex));
    assert!(session.controller.borrow().git_log().diff_projection().unwrap_or_else(|| panic!("no proj")).allows_revert);

    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let (slot_idx, _) = slots.iter().enumerate().find(|(_, s)| s.key == NodeKey::from_str("kode/commit").child(20).child(10)).unwrap_or_else(|| panic!("missing composer"));
    let meta = session.runtime.kernel().committed_a11y_meta(session.scopes.left, slot_idx as u32);
    assert_eq!((meta.map(|m| m.0), meta.map(|m| m.1), meta.and_then(|m| m.2)), (Some(SemanticRole::TextBox), Some("Commit message"), None));
    assert!(!slots.iter().any(|s| s.key == NodeKey::from_str("kode/commit").child(20).child(15).child(2)));

    session.dispatch_message(WorkbenchMsg::FocusCommit).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.active_input, ActiveInput::Commit);
    let mut routed = WorkbenchState::new(Rc::clone(&session.controller), WindowId::INVALID);
    routed.shell.activate_panel(PanelId::Commit);
    routed.shell.active_input = ActiveInput::Commit;
    for ev in [
        PlatformEvent::TextInput { window: WindowId::INVALID, text: "feat: wire boxx".to_owned(), from_ime: false },
        PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x08, pressed: true, modifiers: 0 },
        PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x0D, pressed: true, modifiers: 0 },
        PlatformEvent::TextInput { window: WindowId::INVALID, text: "details".to_owned(), from_ime: false },
    ] {
        assert!(crate::workbench_app::input::routing::handle_platform_input(&mut routed, &ev));
    }
    assert_eq!(routed.shell.commit_composer.text(), "feat: wire box\ndetails");

    session.dispatch_message(WorkbenchMsg::ToggleStageFile(path_id)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::StashSave)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(std::fs::read_to_string(ws.path().join("alpha.rs")).unwrap_or_default(), "fn alpha() {}\n");
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::StashApply(0))).unwrap_or_else(|e| panic!("{e}"));
    assert!(session.controller.borrow().active_buffer_text().unwrap_or_default().contains("println_stub"));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::StashSave)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::StashPopAt(0))).unwrap_or_else(|e| panic!("{e}"));
    assert!(session.controller.borrow().active_buffer_text().unwrap_or_default().contains("println_stub"));
    assert_eq!(session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.commit_drawers.stash_items.len(), 1);
}
