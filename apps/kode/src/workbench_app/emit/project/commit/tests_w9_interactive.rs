// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 9 regression tests for multi-repo staged checkboxes, auto-`HeadVsIndex` diff mode,
//! Commit message `TextBox` accessibility, hint deduplication, and keyboard routing.

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_git::{
    DEFAULT_REPO_SCAN_DEPTH, DiffCompareMode, StageCheckState, discover_workspace_repos,
};
use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};
use kpui::prelude::{NodeKey, Px, SemanticRole, Size, WindowId};

use super::actions::CommitE2Msg;
use super::actions_ops::preferred_diff_mode_for_entry;
use super::composer::hints::{CommitBlocker, format_blocker_hint};
use super::staged_commit_count;
use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::WorkbenchSettings;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_W9_INT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
struct TestHost {
    window_id: WindowId,
    viewport: Size<Px>,
    platform: MockPlatformHost,
}

impl kpui::host::RuntimeHost for TestHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(self.window_id)
    }
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        kpui::prelude::ScaleFactor::STANDARD_1X
    }
    fn platform_host(&mut self) -> Option<&mut dyn PlatformHost> {
        Some(&mut self.platform)
    }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
}

impl crate::fixture::host::HitTestHostExt for TestHost {}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let id = NEXT_W9_INT_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "kode-w9-git-int-{tag}-{}-{id}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_dirty_repo(dir: &Path, file: &str, init_body: &str, dirty_body: &str) {
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    git(dir, &["init", "--quiet", "-b", "main"]);
    git(dir, &["config", "user.name", "Kode W9"]);
    git(dir, &["config", "user.email", "w9@kode.local"]);
    git(dir, &["config", "core.autocrlf", "false"]);
    std::fs::write(dir.join(file), init_body).unwrap_or_else(|e| panic!("write init: {e}"));
    git(dir, &["add", file]);
    git(dir, &["commit", "--quiet", "-m", "initial"]);
    std::fs::write(dir.join(file), dirty_body).unwrap_or_else(|e| panic!("write dirty: {e}"));
}

fn new_session(root: &Path) -> crate::fixture::WorkbenchSession<TestHost> {
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let mut platform = MockPlatformHost::new();
    let window_id = platform
        .create_window(WindowConfig::new("w9-git-int", viewport))
        .unwrap_or_else(|e| panic!("window: {e}"));
    let host = TestHost {
        window_id,
        viewport,
        platform,
    };
    create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        root,
        window_id,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"))
}

fn seed_multi_repo_session(root: &Path) -> crate::fixture::WorkbenchSession<TestHost> {
    init_dirty_repo(&root.join("repo-alpha"), "modified_alpha.rs", "fn a() {}\n", "fn a() { let x = 1; }\n");
    init_dirty_repo(&root.join("repo-beta"), "modified_beta.rs", "fn b() {}\n", "fn b() { let y = 2; }\n");
    let mut session = new_session(root);
    let repos = discover_workspace_repos(root, DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 2);
    let alpha_repo = kode_git::GitCliRepo::open(root.join("repo-alpha")).unwrap_or_else(|e| panic!("{e}"));
    let alpha_service = std::sync::Arc::new(kode_git::SharedGitService::new(kode_git::RepoId::new(1), repos[0].dirs.clone()));
    session.controller.borrow_mut().apply_discovered_repos(repos, Some(0), Some(alpha_repo), Some(alpha_service));
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let _ = session.controller.borrow_mut().poll_async_services();
        if session.controller.borrow().git_multi_status_rev() > 0 { break; }
        std::thread::sleep(Duration::from_millis(5));
    }
    session.dispatch_message(WorkbenchMsg::OpenCommit).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitRefresh).unwrap_or_else(|e| panic!("{e}"));
    session
}

#[test]
fn multi_repo_stage_updates_checkbox_state_and_matches_commit_count() {
    let root = temp_dir("mr-stage");
    let mut session = seed_multi_repo_session(&root);
    let path_id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("modified_alpha.rs");
    session.dispatch_message(WorkbenchMsg::ToggleStageFile(path_id)).unwrap_or_else(|e| panic!("stage failed: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));

    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.0.controller.borrow().stage_state_for("modified_alpha.rs"), Some(StageCheckState::FullyStaged));
    assert_eq!(staged_commit_count(state.0.controller.borrow().git_commit_entries()), 1);
    let alpha_group = state.0.shell.w6.git_multi.commit_groups.iter().find(|g| g.repo_name == "repo-alpha").unwrap_or_else(|| panic!("missing repo-alpha"));
    let entry = alpha_group.entries.iter().find(|e| e.path() == "modified_alpha.rs").unwrap_or_else(|| panic!("missing modified_alpha.rs"));
    assert_eq!(entry.stage_state(), StageCheckState::FullyStaged);

    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let key = NodeKey::from_str("kode/commit").child(10).child(2).child(100).child(100).child(1).child(1);
    let slot = slots.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("missing checkbox canvas"));
    assert_eq!(kpui::kernel::SlotKind::from_raw(slot.kind), Some(kpui::kernel::SlotKind::Canvas));
    let cmds = session.runtime.kernel().committed_canvas_commands(session.scopes.left, slot).unwrap_or(&[]);
    assert!(cmds.len() == 2 && matches!(cmds[1], kpui::types::VectorCommand::StrokePolyline { .. }), "got {cmds:?}");
    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn staged_only_file_opens_head_vs_index_diff_with_real_hunks() {
    assert_eq!(
        preferred_diff_mode_for_entry(Some(StageCheckState::FullyStaged)),
        DiffCompareMode::HeadVsIndex
    );
    assert_eq!(
        preferred_diff_mode_for_entry(Some(StageCheckState::Conflict)),
        DiffCompareMode::Conflict
    );
    assert_eq!(
        preferred_diff_mode_for_entry(Some(StageCheckState::PartiallyStaged)),
        DiffCompareMode::IndexVsWorktree
    );
    assert_eq!(
        preferred_diff_mode_for_entry(Some(StageCheckState::Unstaged)),
        DiffCompareMode::IndexVsWorktree
    );
    assert_eq!(
        preferred_diff_mode_for_entry(None),
        DiffCompareMode::IndexVsWorktree
    );

    let root = temp_dir("staged-diff");
    init_dirty_repo(
        &root,
        "alpha.rs",
        "fn alpha() {}\n",
        "fn alpha() { println_stub(); }\n",
    );
    let mut session = new_session(&root);
    session
        .dispatch_message(WorkbenchMsg::OpenCommit)
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::CommitRefresh)
        .unwrap_or_else(|e| panic!("{e}"));

    let path_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern("alpha.rs");
    // Unstaged file opens IndexVsWorktree.
    session
        .dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::OpenDiff(path_id)))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        session
            .controller
            .borrow()
            .git_log()
            .active_diff_target()
            .map(|(_, m)| m),
        Some(DiffCompareMode::IndexVsWorktree)
    );

    // Stage the entire file so Index == Worktree, then re-open from Commit tree.
    session
        .dispatch_message(WorkbenchMsg::ToggleStageFile(path_id))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::OpenDiff(path_id)))
        .unwrap_or_else(|e| panic!("{e}"));
    let proj = session
        .controller
        .borrow()
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("expected active diff projection"));
    assert_eq!(
        session
            .controller
            .borrow()
            .git_log()
            .active_diff_target()
            .map(|(_, m)| m),
        Some(DiffCompareMode::HeadVsIndex)
    );
    assert!(proj.added_lines > 0 || proj.removed_lines > 0);
    assert!(proj.allows_revert, "Unstage Hunk must be enabled");
    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}

fn assert_commit_typing_routes(controller: &std::rc::Rc<std::cell::RefCell<crate::workbench_app::controller::KodeWorkbench>>) {
    let mut routed = crate::workbench_app::messages::WorkbenchState::new(std::rc::Rc::clone(controller), WindowId::INVALID);
    routed.shell.activate_panel(crate::workbench_app::shell_state::PanelId::Commit);
    routed.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Commit;
    for ev in [
        PlatformEvent::TextInput { window: WindowId::INVALID, text: "feat: wire boxx".to_owned(), from_ime: false },
        PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x08, pressed: true, modifiers: 0 },
        PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x0D, pressed: true, modifiers: 0 },
        PlatformEvent::TextInput { window: WindowId::INVALID, text: "details".to_owned(), from_ime: false },
    ] {
        assert!(crate::workbench_app::input::routing::handle_platform_input(&mut routed, &ev), "unrouted: {ev:?}");
    }
    assert_eq!(routed.shell.commit_composer.text(), "feat: wire box\ndetails");
}

#[test]
fn commit_composer_exposes_textbox_a11y_hides_duplicate_hint_and_routes_typing() {
    assert_eq!(format_blocker_hint(&CommitBlocker::EmptyMessage), "");
    let root = temp_dir("composer-a11y");
    init_dirty_repo(&root, "alpha.rs", "fn alpha() {}\n", "fn alpha() { let v = 1; }\n");
    git(&root, &["add", "alpha.rs"]);
    let mut session = new_session(&root);
    session.dispatch_message(WorkbenchMsg::OpenCommit).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitRefresh).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));

    let input_key = NodeKey::from_str("kode/commit").child(20).child(10);
    let hint_node_key = NodeKey::from_str("kode/commit").child(20).child(15).child(2);
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let (slot_idx, _) = slots.iter().enumerate().find(|(_, s)| s.key == input_key).unwrap_or_else(|| panic!("missing composer input"));
    let meta = session.runtime.kernel().committed_a11y_meta(session.scopes.left, slot_idx as u32);
    assert_eq!(meta.map(|m| m.0), Some(SemanticRole::TextBox));
    assert_eq!(meta.map(|m| m.1), Some("Commit message"));
    assert_eq!(meta.and_then(|m| m.2), None);
    assert!(!slots.iter().any(|s| s.key == hint_node_key), "redundant hint emitted");

    session.dispatch_message(WorkbenchMsg::FocusCommit).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.active_input, crate::workbench_app::shell_state::ActiveInput::Commit);
    assert_commit_typing_routes(&session.controller);
    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn stash_row_emits_vector_icons_a11y_labels_and_pop_apply_reload_clean_buffer() {
    use kpui::kernel::SlotKind;

    let root = temp_dir("stash-a11y-reload");
    init_dirty_repo(&root, "main.rs", "fn main() {}\n", "fn main() { let v = 99; }\n");
    let mut session = new_session(&root);
    session.controller.borrow_mut().open_file("main.rs").unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::OpenCommit).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::StashSave)).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));

    assert_eq!(std::fs::read_to_string(root.join("main.rs")).unwrap_or_default(), "fn main() {}\n");
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let stash_body = NodeKey::from_str("kode/commit").child(18).child(20);
    let row_key = stash_body.child(10);
    let actions_key = stash_body.child(11);

    // Row exposes ListItem a11y + vector KodeIcon (no tofu fallback glyph).
    let (row_idx, _) = slots.iter().enumerate().find(|(_, s)| s.key == row_key).unwrap_or_else(|| panic!("missing stash row"));
    let row_meta = session.runtime.kernel().committed_a11y_meta(session.scopes.left, row_idx as u32);
    assert_eq!(row_meta.map(|m| m.0), Some(SemanticRole::ListItem));
    assert!(row_meta.is_some_and(|m| m.1.starts_with("stash@{0} · ")));
    let row_icon = slots.iter().find(|s| s.key == row_key.child(1).child(1)).unwrap_or_else(|| panic!("missing stash vector icon"));
    assert_eq!(SlotKind::from_raw(row_icon.kind), Some(SlotKind::Icon));

    // Action row exposes crisp vector buttons with selector-scoped a11y labels.
    for (child_id, expected_label) in [
        (2_u64, "Diff stash@{0}"),
        (3_u64, "Apply stash@{0}"),
        (4_u64, "Pop stash@{0}"),
        (5_u64, "Drop stash@{0}"),
    ] {
        let btn_key = actions_key.child(child_id);
        let (btn_idx, _) = slots.iter().enumerate().find(|(_, s)| s.key == btn_key).unwrap_or_else(|| panic!("missing {expected_label} button"));
        let meta = session.runtime.kernel().committed_a11y_meta(session.scopes.left, btn_idx as u32);
        assert_eq!(meta.map(|m| (m.0, m.1)), Some((SemanticRole::Button, expected_label)));
        let icon_slot = slots.iter().find(|s| s.key == btn_key.child(1)).unwrap_or_else(|| panic!("missing icon for {expected_label}"));
        assert_eq!(SlotKind::from_raw(icon_slot.kind), Some(SlotKind::Icon));
    }

    // Apply restores both disk and clean open editor buffer while preserving stash@{0}.
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::StashApply(0))).unwrap_or_else(|e| panic!("{e}"));
    assert!(std::fs::read_to_string(root.join("main.rs")).unwrap_or_default().contains("let v = 99;"));
    assert!(session.controller.borrow().active_buffer_text().unwrap_or_default().contains("let v = 99;"));
    assert_eq!(session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.commit_drawers.stash_items.len(), 1);

    // Save again and Pop: restores disk + clean open editor buffer and removes stash entry.
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::StashSave)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::StashPopAt(0))).unwrap_or_else(|e| panic!("{e}"));
    assert!(std::fs::read_to_string(root.join("main.rs")).unwrap_or_default().contains("let v = 99;"));
    assert!(session.controller.borrow().active_buffer_text().unwrap_or_default().contains("let v = 99;"));
    assert_eq!(session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.commit_drawers.stash_items.len(), 1);
    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}
