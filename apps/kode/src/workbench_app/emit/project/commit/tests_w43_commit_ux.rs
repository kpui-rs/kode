// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 43 integration tests for the Git Commit panel (`Alt+0`):
//! `Amend (M)` full HEAD message pre-populate & draft restoration, `Last commit` 8-entry
//! popover with `SemanticRole::Region` scrim, Commit tree row context menu (`Show Diff (Ctrl+D)`,
//! `Stage File`/`Unstage File`, `Rollback…`, `Jump to Source`), and post-commit Success toast
//! plus Commit tree, Git Log graph, Explorer badge, and Editor gutter refresh.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size, WindowId};

use super::actions::{CommitE2Msg, reduce_commit_e2};
use super::actions_ops::commit_staged_only;
use super::menus::CommitMenuKind;
use crate::fixture::{WorkbenchSession, create_workbench_runtime_with_settings};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_commit::{
    CommitPushMode, apply::apply_commit_completion, reduce_git_commit_message,
};
use crate::workbench_app::git::{CommitJobOutcome, CommitJobResult};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::{ActiveInput, PanelId, SettingsState};

static NEXT_W43_ID: AtomicU64 = AtomicU64::new(1);

struct TempRepo(PathBuf);

impl TempRepo {
    fn new(tag: &str) -> Self {
        let id = NEXT_W43_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w43-commit-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let repo = Self(dir);
        repo.git(&["init", "--quiet", "-b", "main"]);
        repo.git(&["config", "user.name", "Kode W43"]);
        repo.git(&["config", "user.email", "w43@kode.local"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn write(&self, rel: &str, body: &str) {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        std::fs::write(path, body).unwrap_or_else(|e| panic!("write {rel}: {e}"));
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.0.join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_state(repo: &TempRepo) -> WorkbenchState {
    let wb = KodeWorkbench::new(repo.path()).unwrap_or_else(|e| panic!("wb: {e}"));
    WorkbenchState::new(
        Rc::new(RefCell::new(wb)),
        WindowId::new(1, NonZeroU32::MIN),
    )
}

fn create_session(repo: &TempRepo) -> WorkbenchSession<HeadlessHost> {
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        repo.path(),
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"))
}

fn collect_left_a11y_entries(session: &WorkbenchSession<HeadlessHost>) -> Vec<(SemanticRole, String)> {
    let kernel = session.runtime.kernel();
    let scope = session.scopes.left;
    let slots = kernel.committed_scope_slots(scope).unwrap_or(&[]);
    (0..slots.len())
        .filter_map(|idx| {
            let (role, name) = kernel.committed_a11y(scope, idx as u32)?;
            Some((role, name.to_owned()))
        })
        .collect()
}

fn assert_success_toast_contains(state: &WorkbenchState, expected_substr: &str) {
    let (toasts, _) = state.shell.notifications.visible_toasts();
    let toast = toasts
        .into_iter()
        .rev()
        .find(|t| t.severity == ToastSeverity::Success)
        .unwrap_or_else(|| panic!("expected Success toast containing '{expected_substr}'"));
    assert!(
        toast.body.contains(expected_substr) || toast.title.contains(expected_substr),
        "expected toast containing '{expected_substr}', got title={:?} body={:?}",
        toast.title,
        toast.body
    );
}

#[test]
fn amend_prepopulates_full_head_message_respects_edits_and_amends_real_commit() {
    let repo = TempRepo::new("amend");
    repo.write("app.rs", "pub fn v() -> u32 { 1 }\n");
    repo.git(&["add", "app.rs"]);
    let head_msg = "feat: add version helper\n\nInclude detailed body line for amend check.";
    repo.git(&["commit", "--quiet", "-m", head_msg]);

    let mut state = make_state(&repo);
    state.shell.activate_panel(PanelId::Commit);

    // Empty box: checking Amend pre-populates full multi-line HEAD message immediately.
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend)
        .unwrap_or_else(|e| panic!("amend on: {e}"));
    assert!(state.shell.commit_composer.amend);
    assert_eq!(state.shell.commit_composer.text(), head_msg);

    // Unchecking while untouched restores empty draft cleanly.
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend)
        .unwrap_or_else(|e| panic!("amend off: {e}"));
    assert!(!state.shell.commit_composer.amend);
    assert_eq!(state.shell.commit_composer.text(), "");

    // Checking Amend again, editing text, then unchecking leaves user edits untouched.
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend)
        .unwrap_or_else(|e| panic!("amend on 2: {e}"));
    assert_eq!(state.shell.commit_composer.text(), head_msg);
    state.shell.commit_composer.push_text("\nAmended detail.", 10);
    let edited = state.shell.commit_composer.text().to_owned();
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend)
        .unwrap_or_else(|e| panic!("amend off edited: {e}"));
    assert!(!state.shell.commit_composer.amend);
    assert_eq!(state.shell.commit_composer.text(), edited);

    // Checking Amend with an existing draft stashes it, loads HEAD, and restores on uncheck.
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend)
        .unwrap_or_else(|e| panic!("amend on with draft: {e}"));
    assert!(state.shell.commit_composer.amend);
    assert_eq!(state.shell.commit_composer.text(), head_msg);
    assert_eq!(
        state.shell.commit_composer.stashed_new_draft.as_deref(),
        Some(edited.as_str())
    );
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend)
        .unwrap_or_else(|e| panic!("amend off restores stashed draft: {e}"));
    assert!(!state.shell.commit_composer.amend);
    assert_eq!(state.shell.commit_composer.text(), edited);
    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend)
        .unwrap_or_else(|e| panic!("amend on for real commit: {e}"));
    assert!(state.shell.commit_composer.amend);

    // Execute a real Amend commit on the temp repo.
    repo.write("app.rs", "pub fn v() -> u32 { 2 }\n");
    let before_count = repo.git(&["rev-list", "--count", "HEAD"]);
    state
        .controller
        .borrow_mut()
        .stage_file_disk("app.rs")
        .unwrap_or_else(|e| panic!("stage: {e}"));
    let amended_msg = "feat: add version helper v2";
    state.shell.commit_composer.replace_all(amended_msg, 20);
    state.shell.commit_message = amended_msg.to_owned();
    commit_staged_only(&mut state).unwrap_or_else(|e| panic!("amend commit: {e}"));
    assert!(!state.shell.commit_composer.amend);
    assert_eq!(state.shell.commit_composer.text(), "");
    assert_success_toast_contains(&state, "feat: add version helper v2");
    assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]), before_count);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "feat: add version helper v2");
}

#[test]
fn last_commit_popover_lists_recent_commits_with_region_scrim_and_picks_entry() {
    let repo = TempRepo::new("history-picker");
    for i in 1..=10_u32 {
        repo.write("log.txt", &format!("entry {i}\n"));
        repo.git(&["add", "log.txt"]);
        let msg = if i == 9 {
            format!("feat: commit {i}\n\nmulti-line body {i}")
        } else {
            format!("feat: commit {i}")
        };
        repo.git(&["commit", "--quiet", "-m", &msg]);
    }

    let mut session = create_session(&repo);
    session
        .dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Commit))
        .unwrap_or_else(|e| panic!("activate commit: {e}"));
    session
        .dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::ToggleLastCommitMenu))
        .unwrap_or_else(|e| panic!("open history popover: {e}"));
    {
        let s = &session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0;
        assert_eq!(
            s.shell.commit_drawers.active_menu,
            CommitMenuKind::LastCommitHistory
        );
        assert_eq!(s.shell.commit_drawers.recent_commits.len(), 8);
        assert_eq!(s.shell.commit_drawers.recent_commits[0].subject, "feat: commit 10");
        assert_eq!(s.shell.commit_drawers.recent_commits[1].subject, "feat: commit 9");
        assert!(
            s.shell.commit_drawers.recent_commits[1]
                .full_message
                .contains("multi-line body 9")
        );
    }

    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild history popover: {e}"));
    let a11y = collect_left_a11y_entries(&session);
    let dismiss = tr("common-settings-sc-dismiss");
    assert!(
        a11y.iter().any(|(role, lbl)| *role == SemanticRole::Region && lbl == &dismiss),
        "Last commit popover must render SemanticRole::Region dismiss scrim; got {a11y:?}"
    );
    assert!(
        !a11y.iter().any(|(role, lbl)| *role == SemanticRole::Button && lbl == &dismiss),
        "Scrim must never expose SemanticRole::Button"
    );
    assert!(
        a11y.iter()
            .any(|(role, lbl)| *role == SemanticRole::MenuItem && lbl.contains("feat: commit 9")),
        "Popover must list recent commit menu items; got {a11y:?}"
    );

    // Pick commit #9 (index 1): populates full multi-line message, closes menu, focuses composer.
    session
        .dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::PickLastCommit(1)))
        .unwrap_or_else(|e| panic!("pick commit: {e}"));
    let s = &session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0;
    assert_eq!(s.shell.commit_drawers.active_menu, CommitMenuKind::None);
    assert!(s.shell.commit_composer.text().contains("multi-line body 9"));
    assert_eq!(s.shell.active_input, ActiveInput::Commit);
}

#[test]
fn commit_tree_context_menu_stage_unstage_rollback_and_jump_to_source() {
    let repo = TempRepo::new("ctx-menu");
    repo.write("main.rs", "fn main() { let x = 1; }\n");
    repo.git(&["add", "main.rs"]);
    repo.git(&["commit", "--quiet", "-m", "initial"]);
    repo.write("main.rs", "fn main() { let x = 99; }\n");

    let mut session = create_session(&repo);
    session
        .dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Commit))
        .unwrap_or_else(|e| panic!("activate commit: {e}"));
    let path_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .paths
        .borrow_mut()
        .intern("main.rs");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(path_id))
        .unwrap_or_else(|e| panic!("open main.rs: {e}"));
    session
        .dispatch_message(WorkbenchMsg::CommitRefresh)
        .unwrap_or_else(|e| panic!("refresh commit: {e}"));
    session
        .dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::OpenRowContextMenu(path_id)))
        .unwrap_or_else(|e| panic!("open row ctx menu: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild unstaged menu: {e}"));

    let unstaged_a11y = collect_left_a11y_entries(&session);
    let dismiss = tr("common-settings-sc-dismiss");
    assert!(
        unstaged_a11y
            .iter()
            .any(|(role, lbl)| *role == SemanticRole::Region && lbl == &dismiss),
        "Commit row menu scrim must be SemanticRole::Region; got {unstaged_a11y:?}"
    );
    assert!(
        !unstaged_a11y
            .iter()
            .any(|(role, lbl)| *role == SemanticRole::Button && lbl == &dismiss),
        "Commit row menu scrim must not be SemanticRole::Button"
    );
    for expected in ["Show Diff (Ctrl+D)", "Stage File", "Rollback…", "Jump to Source"] {
        assert!(
            unstaged_a11y
                .iter()
                .any(|(role, lbl)| *role == SemanticRole::MenuItem && lbl.contains(expected)),
            "Missing context menu item '{expected}'; got {unstaged_a11y:?}"
        );
    }

    assert_stage_unstage_menu_toggle(&mut session, path_id);
    assert_jump_and_rollback(&mut session, &repo, path_id);
}

fn assert_stage_unstage_menu_toggle(session: &mut WorkbenchSession<HeadlessHost>, path_id: u64) {
    session
        .dispatch_message(WorkbenchMsg::ToggleStageFile(path_id))
        .unwrap_or_else(|e| panic!("stage file: {e}"));
    {
        let s = &session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0;
        assert_eq!(s.shell.commit_drawers.active_menu, CommitMenuKind::None);
        assert_eq!(
            s.controller.borrow().stage_state_for("main.rs"),
            Some(kode_git::StageCheckState::FullyStaged)
        );
    }
    session
        .dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::OpenRowContextMenu(path_id)))
        .unwrap_or_else(|e| panic!("reopen ctx menu: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild staged menu: {e}"));
    let staged_a11y = collect_left_a11y_entries(session);
    assert!(
        staged_a11y
            .iter()
            .any(|(role, lbl)| *role == SemanticRole::MenuItem && lbl.contains("Unstage File")),
        "Staged row menu must show 'Unstage File'; got {staged_a11y:?}"
    );
    session
        .dispatch_message(WorkbenchMsg::ToggleStageFile(path_id))
        .unwrap_or_else(|e| panic!("unstage file: {e}"));
    let s = &session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0;
    assert_eq!(s.shell.commit_drawers.active_menu, CommitMenuKind::None);
    assert_eq!(
        s.controller.borrow().stage_state_for("main.rs"),
        Some(kode_git::StageCheckState::Unstaged)
    );
}

fn assert_jump_and_rollback(
    session: &mut WorkbenchSession<HeadlessHost>,
    repo: &TempRepo,
    path_id: u64,
) {
    session
        .dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::OpenRowContextMenu(path_id)))
        .unwrap_or_else(|e| panic!("reopen for jump: {e}"));
    session
        .dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::JumpToSourcePath(path_id)))
        .unwrap_or_else(|e| panic!("jump to source: {e}"));
    {
        let s = &session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0;
        assert_eq!(s.shell.commit_drawers.active_menu, CommitMenuKind::None);
        assert_eq!(s.shell.active_input, ActiveInput::Editor);
        assert_eq!(s.controller.borrow().active_relative_path(), "main.rs");
    }
    session
        .dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::RequestDiscardPath(path_id)))
        .unwrap_or_else(|e| panic!("request rollback: {e}"));
    session
        .dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::DiscardConfirm(path_id)))
        .unwrap_or_else(|e| panic!("confirm rollback: {e}"));
    {
        let s = &session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0;
        assert!(s.controller.borrow().git_commit_entries().is_empty());
        let buf_text = s
            .controller
            .borrow()
            .active_tab()
            .and_then(|tab| {
                tab.buffer()
                    .read_bounded_text_window(kode_buffer::ByteOffset::ZERO, 4096)
                    .ok()
            })
            .unwrap_or_default();
        assert_eq!(buf_text, "fn main() { let x = 1; }\n");
    }
    assert_eq!(repo.read("main.rs"), "fn main() { let x = 1; }\n");
}

#[test]
fn post_commit_completion_emits_success_toast_and_refreshes_views() {
    let repo = TempRepo::new("post-commit");
    repo.write("alpha.rs", "pub fn alpha() -> u32 { 1 }\n");
    repo.git(&["add", "alpha.rs"]);
    repo.git(&["commit", "--quiet", "-m", "init"]);
    repo.write("alpha.rs", "pub fn alpha() -> u32 { 2 }\n");
    repo.git(&["add", "alpha.rs"]);

    let mut state = make_state(&repo);
    state.shell.activate_panel(PanelId::Commit);
    state.controller.borrow_mut().refresh_git_state();
    state.shell.commit_composer.amend = true;
    state.shell.commit_amend = true;
    state
        .shell
        .commit_composer
        .replace_all("feat: bump alpha\n\nextra body", 0);
    state.shell.commit_message = state.shell.commit_composer.text().to_owned();
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleLastCommitMenu)
        .unwrap_or_else(|e| panic!("load recent: {e}"));
    assert!(!state.shell.commit_drawers.recent_commits.is_empty());
    state.shell.w6.git_gutter_path = Some("alpha.rs".to_owned());

    // Real async commit + completion application.
    state
        .controller
        .borrow_mut()
        .begin_commit_async(
            state.shell.commit_composer.text().to_owned(),
            false,
            CommitPushMode::CommitOnly,
        )
        .unwrap_or_else(|e| panic!("begin commit: {e}"));
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut outcome: Option<CommitJobOutcome> = None;
    while Instant::now() < deadline {
        if let Some(done) = state.controller.borrow_mut().poll_commit_completion() {
            outcome = Some(done);
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let outcome = outcome.unwrap_or_else(|| panic!("commit timed out"));
    let short_oid = match &outcome.result {
        Ok(CommitJobResult::Committed { oid, pushed: false }) => oid[..7].to_owned(),
        Err(err) => panic!("commit failed: {err}"),
        _ => panic!("unexpected commit outcome"),
    };
    apply_commit_completion(&mut state, outcome);

    assert_eq!(state.shell.commit_composer.text(), "");
    assert!(!state.shell.commit_composer.amend);
    assert!(!state.shell.commit_amend);
    assert!(state.shell.commit_drawers.recent_commits.is_empty());
    assert!(state.shell.w6.git_gutter_path.is_none());
    assert!(state.controller.borrow().git_commit_entries().is_empty());

    let expected = format!("Committed {short_oid}: feat: bump alpha");
    assert_eq!(state.shell.notice.as_deref(), Some(expected.as_str()));
    assert_success_toast_contains(&state, &expected);

    let _ = state
        .controller
        .borrow_mut()
        .git_log_mut()
        .drain_async_git_until_idle(Duration::from_secs(5));
    assert!(
        state
            .controller
            .borrow()
            .git_log()
            .git_log_projection()
            .commits
            .iter()
            .any(|c| c.subject == "feat: bump alpha"),
        "Git Log must refresh after commit"
    );
}
