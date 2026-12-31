// @author kongweiguang

//! Focused regression and end-to-end tests for G3 diff mutations, virtualization, and pinned git log pagination.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use kode_core::WorkbenchSettings;
use kode_git::{DiffCompareMode, DiffViewLayout, GitLogFilter};
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, Slot, WindowId};

use crate::fixture::{WorkbenchSession, create_workbench_runtime};
use crate::workbench_app::messages::{G3Command, WorkbenchMsg};
use crate::workbench_app::shell_state::PanelId;

mod p9w4;
mod r2;
mod r3;
mod history_ops;
mod details_tabs_tests;
mod caps_tests;
mod parity_tests;
mod filters_tests;
mod stash_tests;
mod commit_menu_multi_repo_tests;
mod menu_depth_multi_repo_tests;
mod graph_filters;
mod reveal_tests;

struct TempRepo {
    dir: PathBuf,
}

impl TempRepo {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("kode-fix-g3-{name}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let repo = Self { dir };
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Kode Fix G3"]);
        repo.git(&["config", "user.email", "g3@kode.local"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {:?} failed: {e}", args));
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        }
        std::fs::write(path, content).unwrap_or_else(|e| panic!("write failed: {e}"));
    }

    fn commit(&self, msg: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-m", msg]);
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn new_session(root: &Path) -> WorkbenchSession<HeadlessHost> {
    create_workbench_runtime(
        &WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))),
        root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime creation failed: {error}"))
}

fn subtree_texts(session: &WorkbenchSession<HeadlessHost>, root: NodeKey) -> Vec<String> {
    let Some((scope, root_idx, _)) = session.find_slot_across_scopes(root) else {
        return Vec::new();
    };
    let Some(slots) = session.runtime.kernel().committed_scope_slots(scope) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut pending = vec![root_idx];
    while let Some(idx) = pending.pop() {
        let Some(slot) = slots.get(idx).copied() else {
            continue;
        };
        if let Some(text) = session.runtime.kernel().committed_text(scope, &slot) {
            out.push(text.to_owned());
        }
        let mut child = slot.first_child;
        while child != Slot::NONE_INDEX {
            let Ok(child_idx) = usize::try_from(child) else {
                break;
            };
            pending.push(child_idx);
            child = slots
                .get(child_idx)
                .map_or(Slot::NONE_INDEX, |s| s.next_sibling);
        }
    }
    out
}

fn assert_hunk_toast(
    session: &WorkbenchSession<HeadlessHost>,
    severity: crate::workbench_app::services::notifications::ToastSeverity,
    needle: &str,
) {
    let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    let (toasts, _) = st.0.shell.notifications.visible_toasts();
    assert!(
        toasts.iter().any(|t| t.severity == severity && t.body.contains(needle)),
        "expected {severity:?} toast containing {needle:?}"
    );
}

#[test]
fn stage_and_revert_hunk_update_real_repo_and_enforce_mode_guards() {
    use crate::workbench_app::services::notifications::ToastSeverity;
    let temp = TempRepo::new("stage-revert");
    let base: String = (1..=20).map(|i| format!("line_{i}\n")).collect();
    temp.write("app.txt", &base);
    temp.commit("initial");

    // Create two well-separated hunks (line 2 and line 18).
    let modified = base
        .replace("line_2\n", "line_2_changed\n")
        .replace("line_18\n", "line_18_changed\n");
    temp.write("app.txt", &modified);

    let mut session = new_session(&temp.dir);
    {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("app.txt", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.sync_diff_active();
        assert_eq!(c.git_log().diff_projection().map(|d| d.hunk_count), Some(2));
    }

    // Stage the first hunk via G3 command.
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffStageActiveHunk))
        .unwrap_or_else(|e| panic!("dispatch stage failed: {e}"));
    assert_hunk_toast(&session, ToastSeverity::Success, "Staged hunk");
    let cached = temp.git(&["diff", "--cached"]);
    assert!(cached.contains("line_2_changed"), "hunk 1 must be staged");
    assert!(!cached.contains("line_18_changed"), "hunk 2 must remain unstaged");

    // Revert the remaining worktree hunk back to index.
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffRevertActiveHunk))
        .unwrap_or_else(|e| panic!("dispatch revert failed: {e}"));
    assert_hunk_toast(&session, ToastSeverity::Success, "Reverted hunk");
    let after_revert = std::fs::read_to_string(temp.dir.join("app.txt"))
        .unwrap_or_else(|e| panic!("read failed: {e}"));
    assert!(after_revert.contains("line_2_changed"));
    assert!(
        after_revert.contains("line_18\n") && !after_revert.contains("line_18_changed"),
        "worktree hunk 2 must be reverted to match index"
    );

    // Switch to HeadVsIndex and unstage hunk 1 via DiffRevertActiveHunk.
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffModeHeadVsIndex))
        .unwrap_or_else(|e| panic!("switch mode failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffRevertActiveHunk))
        .unwrap_or_else(|e| panic!("unstage hunk failed: {e}"));
    assert_hunk_toast(&session, ToastSeverity::Success, "Unstaged hunk");
    let cached_after = temp.git(&["diff", "--cached"]);
    assert!(cached_after.trim().is_empty(), "HeadVsIndex revert must unstage hunk 1, got: {cached_after}");

    // HeadVsWorktree strictly forbids both Stage and Revert Hunk (and emits Error toast via G3).
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffModeHeadVsWorktree))
        .unwrap_or_else(|e| panic!("switch mode failed: {e}"));
    let _ = session.dispatch_message(WorkbenchMsg::G3(G3Command::DiffStageActiveHunk));
    assert_hunk_toast(&session, ToastSeverity::Error, "");
    {
        let mut c = session.controller.borrow_mut();
        let stage_err = c
            .git_log_mut()
            .stage_active_hunk()
            .expect_err("must forbid stage");
        assert!(stage_err.contains("forbidden"));
        let revert_err = c
            .git_log_mut()
            .revert_active_hunk()
            .expect_err("must forbid revert");
        assert!(revert_err.contains("forbidden"));
    }
}

#[test]
fn step_hunk_updates_scroll_row_and_large_diff_exposes_rows_past_200() {
    let temp = TempRepo::new("large-diff");
    let old_text: String = (1..=260).map(|i| format!("row_{i:03}\n")).collect();
    let mut new_lines = vec!["inserted_top_1\n".to_owned(), "inserted_top_2\n".to_owned()];
    for i in 1..=260 {
        if i == 240 {
            new_lines.push("row_240_modified\n".to_owned());
        } else {
            new_lines.push(format!("row_{i:03}\n"));
        }
    }
    temp.write("big.txt", &old_text);
    temp.commit("base big file");
    temp.write("big.txt", &new_lines.concat());

    let mut session = new_session(&temp.dir);
    {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("big.txt", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.git_log_mut().set_diff_layout(DiffViewLayout::SideBySide);
        let fold_ids: Vec<u64> = c
            .git_log()
            .diff_doc
            .as_ref()
            .map(|d| d.folds().into_iter().map(|f| f.fold_id).collect())
            .unwrap_or_default();
        for fid in fold_ids {
            c.git_log_mut().toggle_diff_fold(fid);
        }
        c.sync_diff_active();
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("sync failed: {e}"));

    // At scroll row 0, rows past 200 are outside the first window; right-side line numbers shifted by +2.
    let initial_texts = subtree_texts(&session, NodeKey::from_str("kode/diff/root"));
    assert!(
        !initial_texts.iter().any(|t| t == "row_240_modified"),
        "row 240 should not appear in initial window"
    );
    assert!(initial_texts.iter().any(|t| t == "1"));
    assert!(initial_texts.iter().any(|t| t == "3"));

    // Stepping to hunk 2 jumps diff_scroll_row past row 200 and exposes row 240.
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffNextHunk))
        .unwrap_or_else(|e| panic!("next hunk failed: {e}"));
    let scrolled_row = session
        .controller
        .borrow()
        .git_log()
        .diff_projection()
        .map(|d| d.scroll_row)
        .unwrap_or(0);
    assert!(
        scrolled_row > 200,
        "expected step_hunk to jump past row 200, got {scrolled_row}"
    );
    let jumped_texts = subtree_texts(&session, NodeKey::from_str("kode/diff/root"));
    assert!(
        jumped_texts.iter().any(|t| t == "row_240_modified"),
        "expected row_240_modified after step_hunk"
    );
    assert!(
        !jumped_texts.iter().any(|t| t == "Prev Rows"),
        "raw English debug footer must stay removed"
    );

    verify_diff_page_navigation(&mut session);
}

fn verify_diff_page_navigation(session: &mut WorkbenchSession<HeadlessHost>) {
    for _ in 0..12 {
        session
            .dispatch_message(WorkbenchMsg::G3(G3Command::DiffPageUp))
            .unwrap_or_else(|e| panic!("page up failed: {e}"));
    }
    assert_eq!(
        session
            .controller
            .borrow()
            .git_log()
            .diff_projection()
            .map(|d| d.scroll_row),
        Some(0)
    );
    let mut reached_240 = false;
    for _ in 0..12 {
        session
            .dispatch_message(WorkbenchMsg::G3(G3Command::DiffPageDown))
            .unwrap_or_else(|e| panic!("page down failed: {e}"));
        let paged_texts = subtree_texts(session, NodeKey::from_str("kode/diff/root"));
        if paged_texts.iter().any(|t| t == "row_240_modified") {
            reached_240 = true;
            break;
        }
    }
    assert!(reached_240, "DiffPageDown must expose rows past row 200");
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "End-to-end async prefetch and UI projection assertions"
)]
fn git_log_async_prefetch_exposes_page_two_and_pins_against_concurrent_commit() {
    let temp = TempRepo::new("paginate-ui");
    for i in 1..=36 {
        temp.write("log.txt", &format!("v{i}\n"));
        temp.commit(&format!("hist-commit-{i:02}"));
    }

    let mut session = new_session(&temp.dir);
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
        .unwrap_or_else(|e| panic!("open Git panel failed: {e}"));
    // Test explicit 30-row pagination explicitly now that production default is 500 (INITIAL_LOG_BATCH).
    session
        .controller
        .borrow_mut()
        .git_log_mut()
        .set_paginator_for_test(kode_git::GraphPaginator::new(GitLogFilter::default(), 30));
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::GitLogRefresh))
        .unwrap_or_else(|e| panic!("refresh failed: {e}"));
    session
        .controller
        .borrow_mut()
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(10));
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::GitLogToggleOptions))
        .ok();
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::GitLogToggleOptions))
        .ok();

    let page1_texts = subtree_texts(&session, NodeKey::from_str("kode/git_log/root"));
    assert!(page1_texts.iter().any(|t| t.contains("hist-commit-36")));
    let load_more_label = crate::workbench_app::i18n::tr("git-log-load-more");
    assert!(
        !page1_texts.iter().any(|t| t.contains(&load_more_label)),
        "static blue Load More button must stay removed"
    );
    let next_label = crate::workbench_app::i18n::tr("git-log-next-page");
    let prev_label = crate::workbench_app::i18n::tr("git-log-prev-page");
    assert!(
        !page1_texts
            .iter()
            .any(|t| t == &next_label || t == &prev_label),
        "legacy Prev/Next pagination footer must stay removed"
    );
    assert!(
        !page1_texts
            .iter()
            .any(|t| t.starts_with("1-") && t.contains('/')),
        "legacy range counter footer must stay removed"
    );
    assert!(
        !page1_texts.iter().any(|t| t.contains("hist-commit-01")),
        "page 2 commit should not be emitted before prefetch"
    );

    // Create a new commit between page 1 and page 2.
    temp.write("log.txt", "v37\n");
    temp.commit("concurrent-commit-37");

    let in_flight = {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .load_more()
            .unwrap_or_else(|e| panic!("async load more dispatch failed: {e}"));
        c.git_log().has_async_git_in_flight()
    };
    assert!(in_flight, "load more must dispatch asynchronously");
    let _ = session
        .controller
        .borrow_mut()
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(20));
    {
        let mut c = session.controller.borrow_mut();
        let last = c.git_log().paginator.commits().len().saturating_sub(1);
        c.git_log_mut().graph_scroll_offset = last;
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("sync failed: {e}"));
    let page2_texts = subtree_texts(&session, NodeKey::from_str("kode/git_log/root"));
    assert!(
        page2_texts.iter().any(|t| t.contains("hist-commit-01")),
        "async prefetch must expose page-2 commits"
    );
    assert!(
        !page2_texts
            .iter()
            .any(|t| t.contains("concurrent-commit-37")),
        "concurrent commit must not shift page 2"
    );

    let loaded_oids: Vec<String> = session
        .controller
        .borrow()
        .git_log()
        .paginator
        .commits()
        .iter()
        .map(|c| c.oid.as_str().to_owned())
        .collect();
    let unique: BTreeSet<&str> = loaded_oids.iter().map(String::as_str).collect();
    assert_eq!(loaded_oids.len(), 36);
    assert_eq!(unique.len(), 36, "zero duplicate commits allowed");

    // Filtered page 1 with zero matches still reports `has_more` without a Load More button.
    {
        let repo = kode_git::GitCliRepo::open(&temp.dir)
            .unwrap_or_else(|e| panic!("open repo failed: {e}"));
        let mut c = session.controller.borrow_mut();
        c.git_log_mut().reset_paginator_filter(GitLogFilter {
            query: "hist-commit-01".to_owned(),
            ..GitLogFilter::default()
        });
        let _ = c.git_log_mut().paginator.load_next_page(&repo);
        assert!(c.git_log().paginator.commits().is_empty());
        assert!(c.git_log().paginator.has_more());
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("sync failed: {e}"));
    let filtered_texts = subtree_texts(&session, NodeKey::from_str("kode/git_log/root"));
    assert!(
        !filtered_texts.iter().any(|t| t.contains(&load_more_label)),
        "filtered empty page still emits zero static Load More button"
    );
}
