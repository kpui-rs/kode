// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated Commit UX tests: `Amend` message lifecycle, `Last commit` popover,
//! row context menu, post-commit completion toast/refresh, untracked side-by-side diff,
//! and group checkbox Stage All / Unstage All parity.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kode_editor::LexerState;
use kode_git::{ChangeTreeEntry, DiffRow, DiffViewLayout, DiffViewRow, GitCliRepo, StageCheckState};
use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size, WindowId};

use super::actions::{CommitE2Msg, reduce_commit_e2};
use super::actions_ops::commit_staged_only;
use super::menus::CommitMenuKind;
use super::widgets::BucketSummary;
use crate::fixture::{WorkbenchSession, create_workbench_runtime_with_settings};
use crate::test_support::{TempWorkspace, run_git};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_commit::{
    CommitPushMode, apply::apply_commit_completion, reduce_git_commit_message,
};
use crate::workbench_app::git::{CommitJobOutcome, CommitJobResult};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::{ActiveInput, PanelId, SettingsState};
use crate::workbench_app::syntax::syntax_line;

fn init_repo(dir: &Path) {
    run_git(dir, &["init", "--quiet", "-b", "main"]);
    run_git(dir, &["config", "user.name", "kongweiguang"]);
    run_git(dir, &["config", "user.email", "240524885@qq.com"]);
    run_git(dir, &["config", "core.autocrlf", "false"]);
}

fn make_state(root: &Path) -> WorkbenchState {
    let wb = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("wb: {e}"));
    WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::new(1, NonZeroU32::MIN))
}

fn create_session(root: &Path) -> WorkbenchSession<HeadlessHost> {
    create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default(), HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))), root, WindowId::INVALID)
        .unwrap_or_else(|e| panic!("runtime init: {e}"))
}

fn left_a11y(session: &WorkbenchSession<HeadlessHost>) -> Vec<(SemanticRole, String)> {
    let (k, sc) = (session.runtime.kernel(), session.scopes.left);
    (0..k.committed_scope_slots(sc).unwrap_or(&[]).len()).filter_map(|i| k.committed_a11y(sc, i as u32).map(|(r, n)| (r, n.to_owned()))).collect()
}

fn console_commands(state: &WorkbenchState) -> Vec<String> {
    state.controller.borrow().git_log().git_log_projection().console_entries.into_iter().map(|e| e.command_label).collect()
}

fn bucket_state(state: &WorkbenchState, unversioned: bool) -> Option<BucketSummary> {
    let ctrl = state.controller.borrow();
    let entries = ctrl.git_commit_entries();
    let matching: Vec<&ChangeTreeEntry> = entries.iter().filter(|e| e.is_untracked() == unversioned).collect();
    (!matching.is_empty()).then(|| BucketSummary::from_entries(&matching))
}

#[test]
fn amend_prepopulates_full_head_message_respects_edits_and_amends_real_commit() {
    let ws = TempWorkspace::new("amend");
    init_repo(ws.path());
    ws.write("app.rs", "pub fn v() -> u32 { 1 }\n");
    run_git(ws.path(), &["add", "app.rs"]);
    let head_msg = "feat: add version helper\n\nInclude detailed body line for amend check.";
    run_git(ws.path(), &["commit", "--quiet", "-m", head_msg]);

    let mut state = make_state(ws.path());
    state.shell.activate_panel(PanelId::Commit);
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.commit_composer.amend && state.shell.commit_composer.text() == head_msg);
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend).unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.shell.commit_composer.amend && state.shell.commit_composer.text().is_empty());

    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend).unwrap_or_else(|e| panic!("{e}"));
    state.shell.commit_composer.push_text("\nAmended detail.", 10);
    let edited = state.shell.commit_composer.text().to_owned();
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend).unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.shell.commit_composer.amend && state.shell.commit_composer.text() == edited);

    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_composer.stashed_new_draft.as_deref(), Some(edited.as_str()));
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_composer.text(), edited);
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend).unwrap_or_else(|e| panic!("{e}"));

    ws.write("app.rs", "pub fn v() -> u32 { 2 }\n");
    let before_count = run_git(ws.path(), &["rev-list", "--count", "HEAD"]);
    state.controller.borrow_mut().stage_file_disk("app.rs").unwrap_or_else(|e| panic!("{e}"));
    state.shell.commit_composer.replace_all("feat: add version helper v2", 20);
    state.shell.commit_message = "feat: add version helper v2".to_owned();
    commit_staged_only(&mut state).unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.shell.commit_composer.amend && state.shell.commit_composer.text().is_empty());
    assert!(state.shell.notifications.visible_toasts().0.into_iter().rev().any(|t| t.severity == ToastSeverity::Success && (t.body.contains("v2") || t.title.contains("v2"))));
    assert_eq!(run_git(ws.path(), &["rev-list", "--count", "HEAD"]), before_count);
    assert_eq!(run_git(ws.path(), &["log", "-1", "--format=%s"]).trim(), "feat: add version helper v2");
}

#[test]
fn last_commit_popover_lists_recent_commits_with_region_scrim_and_picks_entry() {
    let ws = TempWorkspace::new("history-picker");
    init_repo(ws.path());
    for i in 1..=10_u32 {
        ws.write("log.txt", &format!("entry {i}\n"));
        run_git(ws.path(), &["add", "log.txt"]);
        let msg = if i == 9 { format!("feat: commit {i}\n\nmulti-line body {i}") } else { format!("feat: commit {i}") };
        run_git(ws.path(), &["commit", "--quiet", "-m", &msg]);
    }
    let mut session = create_session(ws.path());
    session.dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Commit)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::ToggleLastCommitMenu)).unwrap_or_else(|e| panic!("{e}"));
    {
        let s = &session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0;
        assert_eq!(s.shell.commit_drawers.active_menu, CommitMenuKind::LastCommitHistory);
        assert_eq!(s.shell.commit_drawers.recent_commits.len(), 8);
        assert_eq!((s.shell.commit_drawers.recent_commits[0].subject.as_str(), s.shell.commit_drawers.recent_commits[1].subject.as_str()), ("feat: commit 10", "feat: commit 9"));
        assert!(s.shell.commit_drawers.recent_commits[1].full_message.contains("multi-line body 9"));
    }
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let a11y = left_a11y(&session);
    let dismiss = tr("common-settings-sc-dismiss");
    assert!(a11y.iter().any(|(r, l)| *r == SemanticRole::Region && l == &dismiss));
    assert!(!a11y.iter().any(|(r, l)| *r == SemanticRole::Button && l == &dismiss));
    assert!(a11y.iter().any(|(r, l)| *r == SemanticRole::MenuItem && l.contains("feat: commit 9")));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::PickLastCommit(1))).unwrap_or_else(|e| panic!("{e}"));
    let s = &session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0;
    assert!(s.shell.commit_drawers.active_menu == CommitMenuKind::None && s.shell.commit_composer.text().contains("multi-line body 9") && s.shell.active_input == ActiveInput::Commit);
}

#[test]
fn commit_tree_context_menu_stage_unstage_rollback_and_jump_to_source() {
    let ws = TempWorkspace::new("ctx-menu");
    init_repo(ws.path());
    ws.write("main.rs", "fn main() { let x = 1; }\n");
    run_git(ws.path(), &["add", "main.rs"]);
    run_git(ws.path(), &["commit", "--quiet", "-m", "initial"]);
    ws.write("main.rs", "fn main() { let x = 99; }\n");

    let mut session = create_session(ws.path());
    session.dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Commit)).unwrap_or_else(|e| panic!("{e}"));
    let path_id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("main.rs");
    session.dispatch_message(WorkbenchMsg::OpenFile(path_id)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitRefresh).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::OpenRowContextMenu(path_id))).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let unstaged = left_a11y(&session);
    let dismiss = tr("common-settings-sc-dismiss");
    assert!(unstaged.iter().any(|(r, l)| *r == SemanticRole::Region && l == &dismiss) && !unstaged.iter().any(|(r, l)| *r == SemanticRole::Button && l == &dismiss));
    for expected in ["Show Diff (Ctrl+D)", "Stage File", "Rollback…", "Jump to Source"] {
        assert!(unstaged.iter().any(|(r, l)| *r == SemanticRole::MenuItem && l.contains(expected)));
    }
    session.dispatch_message(WorkbenchMsg::ToggleStageFile(path_id)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(session.controller.borrow().stage_state_for("main.rs"), Some(StageCheckState::FullyStaged));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::OpenRowContextMenu(path_id))).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    assert!(left_a11y(&session).iter().any(|(r, l)| *r == SemanticRole::MenuItem && l.contains("Unstage File")));
    session.dispatch_message(WorkbenchMsg::ToggleStageFile(path_id)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(session.controller.borrow().stage_state_for("main.rs"), Some(StageCheckState::Unstaged));

    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::OpenRowContextMenu(path_id))).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::JumpToSourcePath(path_id))).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.active_input, session.controller.borrow().active_relative_path()), (ActiveInput::Editor, "main.rs".to_owned()));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::RequestDiscardPath(path_id))).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::DiscardConfirm(path_id))).unwrap_or_else(|e| panic!("{e}"));
    assert!(session.controller.borrow().git_commit_entries().is_empty());
    assert_eq!(std::fs::read_to_string(ws.path().join("main.rs")).unwrap_or_default(), "fn main() { let x = 1; }\n");
}

#[test]
fn post_commit_completion_emits_success_toast_and_refreshes_views() {
    let ws = TempWorkspace::new("post-commit");
    init_repo(ws.path());
    ws.write("alpha.rs", "pub fn alpha() -> u32 { 1 }\n");
    run_git(ws.path(), &["add", "alpha.rs"]);
    run_git(ws.path(), &["commit", "--quiet", "-m", "init"]);
    ws.write("alpha.rs", "pub fn alpha() -> u32 { 2 }\n");
    run_git(ws.path(), &["add", "alpha.rs"]);

    let mut state = make_state(ws.path());
    state.shell.activate_panel(PanelId::Commit);
    state.controller.borrow_mut().refresh_git_state();
    state.shell.commit_composer.amend = true;
    state.shell.commit_amend = true;
    state.shell.commit_composer.replace_all("feat: bump alpha\n\nextra body", 0);
    state.shell.commit_message = state.shell.commit_composer.text().to_owned();
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleLastCommitMenu).unwrap_or_else(|e| panic!("{e}"));
    state.shell.w6.git_gutter_path = Some("alpha.rs".to_owned());
    state.controller.borrow_mut().begin_commit_async(state.shell.commit_composer.text().to_owned(), false, CommitPushMode::CommitOnly).unwrap_or_else(|e| panic!("{e}"));
    let dl = Instant::now() + Duration::from_secs(10);
    let mut done: Option<CommitJobOutcome> = None;
    while Instant::now() < dl {
        if let Some(d) = state.controller.borrow_mut().poll_commit_completion() { done = Some(d); break; }
        std::thread::sleep(Duration::from_millis(5));
    }
    let outcome = done.unwrap_or_else(|| panic!("commit timed out"));
    let short_oid = match &outcome.result { Ok(CommitJobResult::Committed { oid, pushed: false }) => oid[..7].to_owned(), _ => panic!("unexpected outcome") };
    apply_commit_completion(&mut state, outcome);
    assert!(state.shell.commit_composer.text().is_empty() && !state.shell.commit_composer.amend && !state.shell.commit_amend && state.shell.commit_drawers.recent_commits.is_empty() && state.shell.w6.git_gutter_path.is_none() && state.controller.borrow().git_commit_entries().is_empty());
    let expected = format!("Committed {short_oid}: feat: bump alpha");
    assert_eq!(state.shell.notice.as_deref(), Some(expected.as_str()));
    assert!(state.shell.notifications.visible_toasts().0.into_iter().rev().any(|t| t.severity == ToastSeverity::Success && t.body.contains(&expected)));
    let _ = state.controller.borrow_mut().git_log_mut().drain_async_git_until_idle(Duration::from_secs(5));
    assert!(state.controller.borrow().git_log().git_log_projection().commits.iter().any(|c| c.subject == "feat: bump alpha"));
}

#[test]
fn untracked_diff_and_binary_oversized_unborn_edges() {
    let ws = TempWorkspace::new("untracked-diff");
    init_repo(ws.path());
    ws.write("first.rs", "pub fn first() -> i32 { 1 }\npub fn second() -> i32 { 2 }\n");
    let mut bin = vec![0x7f, b'E', b'L', b'F', 0x00, 0x01, 0x02];
    bin.extend_from_slice(&[0x00; 64]);
    std::fs::write(ws.path().join("blob.bin"), &bin).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(ws.path().join("huge.txt"), vec![b'a'; 16 * 1024 * 1024 + 1024]).unwrap_or_else(|e| panic!("{e}"));

    let mut state = make_state(ws.path());
    let first_id = state.paths.borrow_mut().intern("first.rs");
    reduce_commit_e2(&mut state, CommitE2Msg::OpenDiff(first_id)).unwrap_or_else(|e| panic!("{e}"));
    {
        let ctrl = state.controller.borrow();
        let proj = ctrl.git_log().diff_projection().unwrap_or_else(|| panic!("no proj"));
        assert_eq!((proj.layout, proj.left_badge.as_str(), proj.added_lines, proj.removed_lines), (DiffViewLayout::SideBySide, "Index", 2, 0));
        let mut lex = LexerState::INITIAL;
        assert!(proj.rows.iter().all(|r| matches!(r, DiffViewRow::Content { row: DiffRow::Added(_), .. })));
        assert!(proj.rows.iter().any(|r| matches!(r, DiffViewRow::Content { row: DiffRow::Added(l), .. } if syntax_line("first.rs", l.text(), &mut lex).is_ok_and(|s| s.len() >= 2))));
    }
    for rel in ["blob.bin", "huge.txt"] {
        let id = state.paths.borrow_mut().intern(rel);
        reduce_commit_e2(&mut state, CommitE2Msg::OpenDiff(id)).unwrap_or_else(|e| panic!("{e}"));
        let ctrl = state.controller.borrow();
        let proj = ctrl.git_log().diff_projection().unwrap_or_else(|| panic!("no proj"));
        assert!(proj.summary_notice.is_some() && proj.rows.is_empty());
    }
}

#[test]
fn group_checkboxes_stage_unstage_all_and_log_console_including_partial_plus_staged() {
    let ws = TempWorkspace::new("group-stage");
    init_repo(ws.path());
    ws.write("a.rs", "l1\nl2\nl3\nl4\nl5\nl6\n");
    ws.write("b.rs", "pub fn b() -> i32 { 1 }\n");
    run_git(ws.path(), &["add", "a.rs", "b.rs"]);
    run_git(ws.path(), &["commit", "--quiet", "-m", "init"]);
    ws.write("a.rs", "l1\nl2_staged\nl3\nl4\nl5\nl6\n");
    run_git(ws.path(), &["add", "a.rs"]);
    ws.write("a.rs", "l1\nl2_staged\nl3\nl4\nl5_unstaged\nl6\n");
    ws.write("b.rs", "pub fn b() -> i32 { 2 }\n");
    ws.write("u1.rs", "pub fn u1() {}\n");
    ws.write("dir/u2.rs", "pub fn u2() {}\n");

    let mut state = make_state(ws.path());
    assert_eq!(bucket_state(&state, false), Some(BucketSummary { total: 2, state: StageCheckState::PartiallyStaged }));
    assert_eq!(bucket_state(&state, true), Some(BucketSummary { total: 2, state: StageCheckState::Unstaged }));
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleStageUnversionedRoot).unwrap_or_else(|e| panic!("{e}"));
    assert!(run_git(ws.path(), &["status", "--porcelain", "-uall"]).contains("A  u1.rs") && bucket_state(&state, true).is_none());
    assert!(console_commands(&state).iter().any(|c| c.starts_with("git add -- ") && c.contains("u1.rs")));

    reduce_commit_e2(&mut state, CommitE2Msg::ToggleStageChangesRoot).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(bucket_state(&state, false), Some(BucketSummary { total: 4, state: StageCheckState::FullyStaged }));
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleStageChangesRoot).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(bucket_state(&state, false), Some(BucketSummary { total: 2, state: StageCheckState::Unstaged }));
    assert!(console_commands(&state).iter().any(|c| c.starts_with("git reset HEAD -- ")));

    let b_id = state.paths.borrow_mut().intern("b.rs");
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleStageFile(b_id)).unwrap_or_else(|e| panic!("{e}"));
    assert!(console_commands(&state).iter().any(|c| c == "git add -- b.rs"));
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleStageFile(b_id)).unwrap_or_else(|e| panic!("{e}"));
    assert!(console_commands(&state).iter().any(|c| c == "git reset HEAD -- b.rs"));

    // Partial + staged with zero unstaged entries must stage all rather than unstaging.
    let ws2 = TempWorkspace::new("partial-plus-staged");
    init_repo(ws2.path());
    ws2.write("p.rs", "l1\nl2\nl3\nl4\nl5\n");
    ws2.write("s.rs", "pub fn s() -> i32 { 1 }\n");
    run_git(ws2.path(), &["add", "p.rs", "s.rs"]);
    run_git(ws2.path(), &["commit", "--quiet", "-m", "init"]);
    ws2.write("p.rs", "l1\nl2_staged\nl3\nl4\nl5\n");
    ws2.write("s.rs", "pub fn s() -> i32 { 2 }\n");
    run_git(ws2.path(), &["add", "p.rs", "s.rs"]);
    ws2.write("p.rs", "l1\nl2_staged\nl3\nl4_unstaged\nl5\n");
    let mut state2 = make_state(ws2.path());
    assert_eq!(bucket_state(&state2, false), Some(BucketSummary { total: 2, state: StageCheckState::PartiallyStaged }));
    reduce_commit_e2(&mut state2, CommitE2Msg::ToggleStageChangesRoot).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(bucket_state(&state2, false), Some(BucketSummary { total: 2, state: StageCheckState::FullyStaged }));
    let git_repo = GitCliRepo::open(ws2.path()).unwrap_or_else(|e| panic!("{e}"));
    assert!(kode_git::build_change_entries(git_repo.status().unwrap_or_else(|e| panic!("{e}")).entries()).iter().all(|e| e.stage_state() == StageCheckState::FullyStaged));
}
