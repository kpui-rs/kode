// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end real-Git integration tests for DD-14:
//! 1. Persistent 3-way merge conflict resolution + `Apply & Mark Resolved` (`git add`).
//! 2. Diff line selection (click & Shift+Click range) + 3-text Stage / Unstage / Revert.
//! 3. Discard confirmation modal (cancel leaves file untouched; confirm restores with backup).
//! 4. Commit tree keyboard nav (`Up/Down`, `Space`, `Enter`, `Delete`).
//! 5. Per-stash `Apply`, `Drop` (with confirm), and `Diff` across 3 stashes.
//! 6. Branch `Rebase onto <target>` conflict detection opening 3-way merge.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_git::{DiffCompareMode, MergeConflictAction, StageLine};
use kpui::prelude::WindowId;

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::project::commit::actions::{CommitE2Msg, reduce_commit_e2};
use crate::workbench_app::emit::project::commit::tree::nav::{CommitTreeKey, handle_commit_tree_key};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::git_log_lsp::W9Msg;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempRepo(PathBuf);

impl TempRepo {
    fn init(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-dd14-wb-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let repo = Self(root);
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "DD14"]);
        repo.git(&["config", "user.email", "dd14@kode.local"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn write(&self, rel: &str, text: &str) {
        let full = self.0.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir: {e}"));
        }
        std::fs::write(&full, text).unwrap_or_else(|e| panic!("write: {e}"));
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.0.join(rel)).unwrap_or_else(|e| panic!("read: {e}"))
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
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_state(root: &Path) -> WorkbenchState {
    let wb = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("wb: {e}"));
    WorkbenchState::new(
        Rc::new(RefCell::new(wb)),
        WindowId::new(1, NonZeroU32::MIN),
    )
}

fn setup_conflict_repo() -> (TempRepo, WorkbenchState) {
    let repo = TempRepo::init("merge");
    repo.write("app.txt", "line1\nline2\nline3\nline4\nline5\nline6\n");
    repo.git(&["add", "app.txt"]);
    repo.git(&["commit", "-m", "base"]);
    repo.git(&["checkout", "-b", "topic"]);
    repo.write("app.txt", "line1\ntopic-two\nline3\nline4\ntopic-five\nline6\n");
    repo.git(&["add", "app.txt"]);
    repo.git(&["commit", "-m", "topic"]);
    repo.git(&["checkout", "main"]);
    repo.write("app.txt", "line1\nmain-two\nline3\nline4\nmain-five\nline6\n");
    repo.git(&["add", "app.txt"]);
    repo.git(&["commit", "-m", "main"]);
    let merge_out = Command::new("git").current_dir(&repo.0).args(["merge", "topic"]).output().unwrap_or_else(|e| panic!("git merge: {e}"));
    assert!(!merge_out.status.success(), "expected real merge conflict");
    let state = make_state(&repo.0);
    {
        let mut c = state.controller.borrow_mut();
        c.git_log_mut().open_diff_path("app.txt", DiffCompareMode::IndexVsWorktree).unwrap_or_else(|e| panic!("open diff: {e}"));
        let extras = crate::workbench_app::git::exec_worker::load_diff_extras(&repo.0, "app.txt", true);
        c.git_log_mut().seed_diff_extras_for_test("app.txt", true, extras);
        c.git_log_mut().sync_active_merge_session();
    }
    (repo, state)
}

#[test]
fn three_way_merge_persists_resolutions_and_apply_clears_git_conflict() {
    let (repo, mut state) = setup_conflict_repo();

    let conflict_ids = state
        .controller
        .borrow()
        .git_log()
        .active_merge_session()
        .unwrap_or_else(|| panic!("missing merge session"))
        .conflict_ids();
    assert_eq!(conflict_ids.len(), 2);

    // Resolve chunk 0 with Accept Ours, chunk 1 with Accept Both; confirm persistence across projection.
    reduce_commit_e2(&mut state, CommitE2Msg::MergeAcceptCurrent(conflict_ids[0] as u64))
        .unwrap_or_else(|e| panic!("accept current: {e}"));
    reduce_commit_e2(&mut state, CommitE2Msg::MergeNextConflict)
        .unwrap_or_else(|e| panic!("next conflict: {e}"));
    reduce_commit_e2(&mut state, CommitE2Msg::MergeAcceptBoth(conflict_ids[1] as u64))
        .unwrap_or_else(|e| panic!("accept both: {e}"));

    let proj = state
        .controller
        .borrow()
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("missing diff projection"));
    let session = proj
        .merge_session
        .unwrap_or_else(|| panic!("missing persisted merge_session in projection"));
    assert_eq!(session.merge.unresolved_count(), 0);
    assert_eq!(session.merge.conflict_counts(), (2, 0));

    // Verify Undo & re-resolve with Accept Theirs works too.
    reduce_commit_e2(&mut state, CommitE2Msg::MergeUndo(conflict_ids[0] as u64))
        .unwrap_or_else(|e| panic!("undo: {e}"));
    assert_eq!(
        state
            .controller
            .borrow()
            .git_log()
            .active_merge_session()
            .map(|s| s.merge.unresolved_count()),
        Some(1)
    );
    reduce_commit_e2(&mut state, CommitE2Msg::MergeAcceptIncoming(conflict_ids[0] as u64))
        .unwrap_or_else(|e| panic!("accept incoming: {e}"));

    // Apply & Mark Resolved writes file and runs `git add`, clearing conflict status.
    reduce_commit_e2(&mut state, CommitE2Msg::MergeApplyResolved)
        .unwrap_or_else(|e| panic!("apply resolved: {e}"));
    let unmerged = repo.git(&["diff", "--name-only", "--diff-filter=U"]);
    assert!(unmerged.trim().is_empty(), "conflicts must be cleared, got: {unmerged}");
    let resolved_text = repo.read("app.txt");
    assert!(resolved_text.contains("topic-two"), "got {resolved_text}");
    assert!(
        resolved_text.contains("main-five") && resolved_text.contains("topic-five"),
        "got {resolved_text}"
    );
    let _ = MergeConflictAction::AcceptCurrent;
}

#[test]
fn diff_shift_click_line_selection_stages_strict_subset() {
    let repo = TempRepo::init("lines");
    repo.write("f.rs", "header\n");
    repo.git(&["add", "f.rs"]);
    repo.git(&["commit", "-m", "init"]);
    repo.write("f.rs", "header\nl1\nl2\nl3\nl4\n");

    let mut state = make_state(&repo.0);
    {
        let mut c = state.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("f.rs", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff: {e}"));
        c.git_log_mut().toggle_diff_line(StageLine::New(2), false);
        c.git_log_mut().toggle_diff_line(StageLine::New(3), true);
        assert_eq!(c.git_log().selected_diff_line_count(), 2);
    }

    reduce_commit_e2(&mut state, CommitE2Msg::DiffStageSelectedLines)
        .unwrap_or_else(|e| panic!("stage selected: {e}"));

    let cached = repo.git(&["diff", "--cached"]);
    assert!(cached.contains("+l2\n") && cached.contains("+l3\n"), "got {cached}");
    assert!(!cached.contains("+l1\n") && !cached.contains("+l4\n"), "got {cached}");
    let unstaged = repo.git(&["diff"]);
    assert!(unstaged.contains("+l1\n") && unstaged.contains("+l4\n"), "got {unstaged}");

    // Regression: when head != index, HeadVsWorktree must NOT allow line revert (coordinates differ
    // from index <-> worktree). IndexVsWorktree must revert only the exact chosen worktree line.
    {
        let mut c = state.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("f.rs", DiffCompareMode::HeadVsWorktree)
            .unwrap_or_else(|e| panic!("open head vs worktree: {e}"));
        let proj = c
            .git_log()
            .diff_projection()
            .unwrap_or_else(|| panic!("missing projection"));
        assert!(!proj.can_revert_lines, "HeadVsWorktree must disallow line revert");
        c.git_log_mut().toggle_diff_line(StageLine::New(1), false);
    }
    assert!(
        reduce_commit_e2(&mut state, CommitE2Msg::DiffRevertSelectedLines).is_err(),
        "reverting selected lines in HeadVsWorktree must fail loudly"
    );
    assert_eq!(repo.read("f.rs"), "header\nl1\nl2\nl3\nl4\n");

    {
        let mut c = state.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("f.rs", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("reopen index vs worktree: {e}"));
        // In IndexVsWorktree, index is header\nl2\nl3\n and work is header\nl1\nl2\nl3\nl4\n;
        // New(4) is strictly `l4`.
        c.git_log_mut().toggle_diff_line(StageLine::New(4), false);
    }
    reduce_commit_e2(&mut state, CommitE2Msg::DiffRevertSelectedLines)
        .unwrap_or_else(|e| panic!("revert l4 in IndexVsWorktree: {e}"));
    assert_eq!(repo.read("f.rs"), "header\nl1\nl2\nl3\n");
    let cached_after = repo.git(&["diff", "--cached"]);
    assert!(cached_after.contains("+l2\n") && cached_after.contains("+l3\n"), "got {cached_after}");
}

#[test]
fn discard_requires_confirmation_and_commit_tree_keyboard_nav_works() {
    let repo = TempRepo::init("discard-nav");
    repo.write("a.rs", "fn a() {}\n");
    repo.write("b.rs", "fn b() {}\n");
    repo.git(&["add", "a.rs", "b.rs"]);
    repo.git(&["commit", "-m", "init"]);
    repo.write("a.rs", "fn a() { 1; }\n");
    repo.write("b.rs", "fn b() { 2; }\n");

    let mut state = make_state(&repo.0);
    // Keyboard Down -> selects a.rs; Space -> stages a.rs; Up -> back to a.rs; Down -> b.rs; Enter -> Diff.
    assert!(handle_commit_tree_key(&mut state, CommitTreeKey::Down).unwrap_or(false));
    assert_eq!(state.shell.commit_drawers.tree_nav.selected_path(), Some("a.rs"));
    assert!(handle_commit_tree_key(&mut state, CommitTreeKey::ToggleStage).unwrap_or(false));
    assert!(repo.git(&["diff", "--cached", "--name-only"]).contains("a.rs"));
    assert!(handle_commit_tree_key(&mut state, CommitTreeKey::Up).unwrap_or(false));
    assert_eq!(state.shell.commit_drawers.tree_nav.selected_path(), Some("a.rs"));

    assert!(handle_commit_tree_key(&mut state, CommitTreeKey::Down).unwrap_or(false));
    assert_eq!(state.shell.commit_drawers.tree_nav.selected_path(), Some("b.rs"));
    assert!(handle_commit_tree_key(&mut state, CommitTreeKey::OpenDiff).unwrap_or(false));
    assert!(state.controller.borrow().git_log().is_diff_active());

    // Delete on b.rs triggers confirmation modal WITHOUT touching b.rs.
    assert!(handle_commit_tree_key(&mut state, CommitTreeKey::RequestDiscard).unwrap_or(false));
    assert_eq!(
        state.shell.commit_drawers.pending_discard_path.as_deref(),
        Some("b.rs")
    );
    assert_eq!(repo.read("b.rs"), "fn b() { 2; }\n");

    // Cancel clears confirmation and leaves file modified.
    reduce_commit_e2(&mut state, CommitE2Msg::DiscardCancel).unwrap_or(());
    assert!(state.shell.commit_drawers.pending_discard_path.is_none());
    assert_eq!(repo.read("b.rs"), "fn b() { 2; }\n");

    // Direct W9Msg::CommitDiscardFile also prompts instead of overwriting immediately.
    let path_id = state.paths.borrow_mut().intern("b.rs");
    crate::workbench_app::messages::git_log_lsp::dispatch_w9_action(
        &mut state,
        W9Msg::CommitDiscardFile(path_id),
    )
    .unwrap_or_else(|e| panic!("discard prompt: {e}"));
    assert_eq!(
        state.shell.commit_drawers.pending_discard_path.as_deref(),
        Some("b.rs")
    );
    assert_eq!(repo.read("b.rs"), "fn b() { 2; }\n");

    // Confirm restores b.rs and includes backup recovery notice.
    reduce_commit_e2(&mut state, CommitE2Msg::DiscardConfirm(path_id))
        .unwrap_or_else(|e| panic!("confirm discard: {e}"));
    let _ = state
        .controller
        .borrow_mut()
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(5));
    assert_eq!(repo.read("b.rs"), "fn b() {}\n");
    assert!(state.shell.notice.as_deref().unwrap_or("").contains("b.rs"));
}

#[test]
fn stash_drawer_apply_drop_confirm_and_branch_rebase_conflict() {
    let repo = TempRepo::init("stash-rebase");
    repo.write("main.rs", "base\n");
    repo.git(&["add", "main.rs"]);
    repo.git(&["commit", "-m", "base"]);

    let mut state = make_state(&repo.0);
    for msg in ["s0", "s1", "s2"] {
        repo.write("main.rs", &format!("{msg}\n"));
        repo.git(&["stash", "push", "-m", msg]);
    }
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleStashesDrawer).unwrap_or(());
    assert_eq!(state.shell.commit_drawers.stash_items.len(), 3);

    // Apply stash@{1} ("s1") keeps all 3 stashes.
    reduce_commit_e2(&mut state, CommitE2Msg::StashApply(1))
        .unwrap_or_else(|e| panic!("apply stash: {e}"));
    assert_eq!(repo.read("main.rs"), "s1\n");
    assert_eq!(state.shell.commit_drawers.stash_items.len(), 3);

    // Drop prompt -> Cancel preserves 3; Confirm drops middle entry leaving s2 and s0.
    reduce_commit_e2(&mut state, CommitE2Msg::StashDropPrompt(1)).unwrap_or(());
    assert_eq!(state.shell.commit_drawers.pending_drop_stash, Some(1));
    reduce_commit_e2(&mut state, CommitE2Msg::StashDropCancel).unwrap_or(());
    assert_eq!(state.shell.commit_drawers.stash_items.len(), 3);
    reduce_commit_e2(&mut state, CommitE2Msg::StashDropConfirm(1))
        .unwrap_or_else(|e| panic!("drop stash: {e}"));
    assert_eq!(state.shell.commit_drawers.stash_items.len(), 2);
    assert_eq!(state.shell.commit_drawers.stash_items[0].message, "s2");
    assert_eq!(state.shell.commit_drawers.stash_items[1].message, "s0");

    // Create divergent branch and rebase onto it -> hits conflict & opens diff/merge session.
    repo.git(&["checkout", "--", "main.rs"]);
    repo.git(&["checkout", "-b", "other"]);
    repo.write("main.rs", "other\n");
    repo.git(&["add", "main.rs"]);
    repo.git(&["commit", "-m", "other"]);
    repo.git(&["checkout", "main"]);
    repo.write("main.rs", "main-change\n");
    repo.git(&["add", "main.rs"]);
    repo.git(&["commit", "-m", "main-change"]);

    let ref_id = state.paths.borrow_mut().intern("refs/heads/other");
    reduce_commit_e2(&mut state, CommitE2Msg::BranchRebase(ref_id))
        .unwrap_or_else(|e| panic!("rebase: {e}"));
    assert!(
        state.shell.notice.as_deref().unwrap_or("").contains("conflict"),
        "expected conflict notice, got {:?}",
        state.shell.notice
    );
    assert!(state.controller.borrow().git_log().is_diff_active());
}
