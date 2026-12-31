// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 50 multi-repository integration tests for Git Log commit context menu actions:
//! `Create Patch…`, `Edit Commit Message… (F2)` on `HEAD`, `New Tag…`, and `Compare with Local`.
//!
//! Creates a parent workspace containing `repo_a` and `repo_b` and proves every action targets
//! `repo_b` exclusively (leaving `repo_a` untouched), logs `repo_b`-attributed entries in
//! `Git -> Console`, and emits `ToastSeverity::Success` (or `Error` on failure).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use kode_core::WorkbenchSettings;
use kode_git::DiffCompareMode;
use kpui::platform::PlatformCommand;
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use crate::fixture::create_workbench_runtime;
use crate::workbench_app::emit::bottom::git_log::log_models::CommitMenuAction;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::git_log_lsp::W9Msg;
use crate::workbench_app::services::notifications::ToastSeverity;

struct MultiRepoPair {
    root: PathBuf,
    repo_a: PathBuf,
    repo_b: PathBuf,
}

impl MultiRepoPair {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("kode-w50-{tag}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo_a = root.join("repo_a");
        let repo_b = root.join("repo_b");
        std::fs::create_dir_all(&repo_a).unwrap_or_else(|e| panic!("mkdir repo_a: {e}"));
        std::fs::create_dir_all(&repo_b).unwrap_or_else(|e| panic!("mkdir repo_b: {e}"));
        let ws = Self { root, repo_a, repo_b };
        for dir in [&ws.repo_a, &ws.repo_b] {
            ws.git_in(dir, &["init", "-b", "main"]);
            ws.git_in(dir, &["config", "user.name", "W50 Test"]);
            ws.git_in(dir, &["config", "user.email", "w50@example.com"]);
            ws.git_in(dir, &["config", "core.autocrlf", "false"]);
        }
        ws
    }

    fn git_in(&self, dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} in {} failed: {}",
            dir.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn write(&self, dir: &Path, rel: &str, body: &str) {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        std::fs::write(path, body).unwrap_or_else(|e| panic!("write {rel}: {e}"));
    }

    fn commit(&self, dir: &Path, msg: &str) -> String {
        self.git_in(dir, &["add", "."]);
        self.git_in(dir, &["commit", "--quiet", "-m", msg]);
        self.git_in(dir, &["rev-parse", "HEAD"])
    }
}

impl Drop for MultiRepoPair {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn find_handle_by_oid(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    oid: &str,
) -> kode_git::CommitHandle {
    let wb = session.controller.borrow();
    wb.git_log()
        .git_log_projection()
        .commits
        .iter()
        .find(|c| c.oid.as_str() == oid)
        .map(|c| c.handle)
        .unwrap_or_else(|| panic!("commit {oid} not found in git log"))
}

fn drain_git_and_toasts(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
) -> Vec<(ToastSeverity, String)> {
    let mut wb = session.controller.borrow_mut();
    let _ = wb.git_log_mut().drain_async_git_until_idle(Duration::from_secs(15));
    wb.git_log_mut().take_async_toasts()
}

fn verify_create_patch(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    ws: &MultiRepoPair,
    b_feat_h: kode_git::CommitHandle,
) {
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(b_feat_h.raw())))
        .unwrap_or_else(|e| panic!("open patch menu: {e}"));
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(CommitMenuAction::CreatePatch.raw())))
        .unwrap_or_else(|e| panic!("create patch: {e}"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0.clone();
    let patch_text = state
        .pending_commands
        .iter()
        .find_map(|cmd| match cmd {
            PlatformCommand::SetClipboardText { text } if text.contains(".kode/patches/") => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected clipboard patch path under .kode/patches/"));
    let patch_file = PathBuf::from(&patch_text);
    assert!(patch_file.exists(), "patch file missing: {patch_text}");
    let patch_name = patch_file
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("");
    assert!(patch_name.ends_with(".patch"), "expected .patch file name, got {patch_name}");
    let canonical_b = std::fs::canonicalize(&ws.repo_b).unwrap_or_else(|_| ws.repo_b.clone());
    let canonical_patch = std::fs::canonicalize(&patch_file).unwrap_or_else(|_| patch_file.clone());
    assert!(canonical_patch.starts_with(&canonical_b), "patch must live inside repo_b");
    assert!(!ws.repo_a.join(".kode").join("patches").exists(), "repo_a must not receive patches");
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(
        toasts.iter().any(|t| t.severity == ToastSeverity::Success && t.body.contains("Created patch:")),
        "Create Patch must emit Success toast, got {toasts:?}"
    );
    assert!(
        state.shell.notice.as_deref().is_some_and(|n| n.contains(patch_name)),
        "Create Patch notice must include {patch_name:?}, got {:?}",
        state.shell.notice
    );

    // Failure path emits Error toast and logs a failed repo_b console entry.
    let err_out = session
        .controller
        .borrow_mut()
        .git_log_mut()
        .execute_create_patch(&ws.repo_b, "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef", true)
        .unwrap_or_else(|e| panic!("expected Rejected outcome, got Err({e})"));
    assert!(matches!(err_out, crate::workbench_app::controller::CommitMenuExecution::Rejected { .. }));
}

fn verify_reword_head_only(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    ws: &MultiRepoPair,
    b_base_h: kode_git::CommitHandle,
    b_feat_h: kode_git::CommitHandle,
    a_head: &str,
) -> String {
    // Non-HEAD commit in repo_b must be rejected safely without opening the prompt.
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(b_base_h.raw())))
        .unwrap_or_else(|e| panic!("open non-head menu: {e}"));
    let _ = session.dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(
        CommitMenuAction::EditCommitMessage.raw(),
    )));
    assert!(
        session.controller.borrow().git_log().reword_prompt().is_none(),
        "reword must not open prompt for non-HEAD commit"
    );
    let err_state = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0.clone();
    let expected_msg = crate::workbench_app::i18n::tr("git-w25-reword-not-head");
    let (err_toasts, _) = err_state.shell.notifications.visible_toasts();
    assert!(
        err_state.shell.notice.as_deref() == Some(expected_msg.as_str())
            || err_toasts.iter().any(|t| t.severity == ToastSeverity::Error && t.body.contains(&expected_msg)),
        "expected non-HEAD rejection notice/toast {expected_msg:?}, notice={:?}, toasts={err_toasts:?}",
        err_state.shell.notice
    );

    // Stage an unrelated file in repo_b to prove `--only` never sweeps staged changes into HEAD.
    ws.write(&ws.repo_b, "staged_keep.txt", "do not amend me\n");
    ws.git_in(&ws.repo_b, &["add", "staged_keep.txt"]);

    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(b_feat_h.raw())))
        .unwrap_or_else(|e| panic!("open head menu: {e}"));
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(CommitMenuAction::EditCommitMessage.raw())))
        .unwrap_or_else(|e| panic!("open reword prompt: {e}"));
    {
        let mut wb = session.controller.borrow_mut();
        let prompt = wb.git_log().reword_prompt().unwrap_or_else(|| panic!("missing reword prompt"));
        assert_eq!(prompt.input, "repo_b feat", "reword must prefill repo_b message, never repo_a");
        while wb.git_log().reword_prompt().is_some_and(|p| !p.input.is_empty()) {
            wb.git_log_mut().reword_prompt_pop_char();
        }
        wb.git_log_mut().reword_prompt_push_text("repo_b feat reworded");
        wb.git_log_mut().confirm_reword_prompt().unwrap_or_else(|e| panic!("confirm reword: {e}"));
    }
    let toasts = drain_git_and_toasts(session);
    assert!(
        toasts.iter().any(|(sev, _)| *sev == ToastSeverity::Success),
        "Edit Commit Message must emit Success toast, got {toasts:?}"
    );
    assert_eq!(ws.git_in(&ws.repo_b, &["log", "-1", "--format=%s"]), "repo_b feat reworded");
    assert_eq!(
        ws.git_in(&ws.repo_b, &["diff", "--cached", "--name-only"]),
        "staged_keep.txt",
        "reword --only must leave staged files out of the amended commit"
    );
    assert_eq!(ws.git_in(&ws.repo_a, &["rev-parse", "HEAD"]), a_head, "repo_a HEAD must remain untouched");
    let new_head = ws.git_in(&ws.repo_b, &["rev-parse", "HEAD"]);
    let loaded_subject = session
        .controller
        .borrow()
        .git_log()
        .git_log_projection()
        .commits
        .into_iter()
        .find(|c| c.oid.as_str() == new_head)
        .map(|c| c.subject);
    assert_eq!(loaded_subject.as_deref(), Some("repo_b feat reworded"), "Git Log must refresh live after reword");
    ws.git_in(&ws.repo_b, &["reset", "HEAD", "staged_keep.txt"]);
    let _ = std::fs::remove_file(ws.repo_b.join("staged_keep.txt"));
    new_head
}

fn verify_new_tag_and_compare_local(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    ws: &MultiRepoPair,
    b_target_oid: &str,
) {
    let b_target_h = find_handle_by_oid(session, b_target_oid);
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(b_target_h.raw())))
        .unwrap_or_else(|e| panic!("open tag menu: {e}"));
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(CommitMenuAction::NewTag.raw())))
        .unwrap_or_else(|e| panic!("open tag prompt: {e}"));
    {
        let mut wb = session.controller.borrow_mut();
        wb.git_log_mut().tag_prompt_push_text("v50.0.0");
        wb.git_log_mut().confirm_tag_prompt().unwrap_or_else(|e| panic!("confirm tag: {e}"));
    }
    let tag_toasts = drain_git_and_toasts(session);
    assert!(
        tag_toasts.iter().any(|(sev, msg)| *sev == ToastSeverity::Success && msg.contains("v50.0.0")),
        "New Tag must emit Success toast mentioning v50.0.0, got {tag_toasts:?}"
    );
    assert_eq!(ws.git_in(&ws.repo_b, &["rev-parse", "refs/tags/v50.0.0"]), b_target_oid);
    assert!(ws.git_in(&ws.repo_a, &["tag", "--list", "v50.0.0"]).is_empty(), "tag must never leak to repo_a");
    let has_tag_pill = session
        .controller
        .borrow()
        .git_log()
        .git_log_projection()
        .commits
        .into_iter()
        .find(|c| c.oid.as_str() == b_target_oid)
        .is_some_and(|c| c.refs.iter().any(|r| r.contains("v50.0.0")));
    assert!(has_tag_pill, "Git Log must refresh tag pills live after creating tag");

    let b_target_h2 = find_handle_by_oid(session, b_target_oid);
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(b_target_h2.raw())))
        .unwrap_or_else(|e| panic!("open compare menu: {e}"));
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(CommitMenuAction::CompareWithLocal.raw())))
        .unwrap_or_else(|e| panic!("compare local: {e}"));
    let target = session.controller.borrow().git_log().active_diff_target();
    assert!(
        matches!(target, Some((_, DiffCompareMode::RefVsWorktree { ref git_ref })) if git_ref == b_target_oid),
        "Compare with Local must open RefVsWorktree anchored to {b_target_oid}, got {target:?}"
    );
}

#[test]
fn w50_git_log_patch_reword_tag_and_compare_target_repo_b_with_console_and_toasts() {
    let ws = MultiRepoPair::new("menu-depth");
    ws.write(&ws.repo_a, "a.txt", "alpha v1\n");
    let a_head = ws.commit(&ws.repo_a, "repo_a initial");
    ws.write(&ws.repo_b, "b.txt", "beta v1\n");
    let b_base = ws.commit(&ws.repo_b, "repo_b base");
    ws.write(&ws.repo_b, "b.txt", "beta v2\n");
    let b_feat = ws.commit(&ws.repo_b, "repo_b feat");

    let mut session = create_workbench_runtime(
        &WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &ws.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("session init: {e}"));
    {
        let mut wb = session.controller.borrow_mut();
        wb.git_log_mut().refresh_async();
        let _ = wb.git_log_mut().drain_async_git_until_idle(Duration::from_secs(15));
        wb.git_log_mut().clear_console();
    }

    let b_base_h = find_handle_by_oid(&session, &b_base);
    let b_feat_h = find_handle_by_oid(&session, &b_feat);
    verify_create_patch(&mut session, &ws, b_feat_h);
    let b_reworded = verify_reword_head_only(&mut session, &ws, b_base_h, b_feat_h, &a_head);
    verify_new_tag_and_compare_local(&mut session, &ws, &b_reworded);

    let console_entries = session.controller.borrow().git_log().git_log_projection().console_entries;
    for needle in ["git format-patch", "git commit --amend --only", "git tag v50.0.0", "git diff"] {
        let matching: Vec<_> = console_entries.iter().filter(|e| e.command_label.contains(needle)).collect();
        assert!(!matching.is_empty(), "expected Git Console entry containing {needle:?}, got {console_entries:?}");
        assert!(
            matching.iter().all(|e| e.repo_name == "repo_b"),
            "console entries for {needle:?} must be attributed to repo_b, got {matching:?}"
        );
    }
    assert!(
        console_entries.iter().any(|e| e.command_label.contains("git format-patch") && e.exit_code == Some(1)),
        "failed format-patch must record non-zero exit code in Git Console"
    );
}
