// @author kongweiguang

//! Unit tests for diff row metrics, viewport budgets, and `scroll_diff` clamping.

use std::path::PathBuf;
use std::process::Command;

use kode_git::{DiffCompareMode, DiffViewLayout};

use super::view_ext::{
    DiffViewViewportState, fold_expansion_scroll_row,
    hunk_scroll_row_centered, hunk_scroll_row_with_context, localized_diff_sides,
};
use super::{
    DIFF_HEADER_HEIGHT_PX, DIFF_ROW_HEIGHT_PX, GitLogController, max_diff_scroll_row,
    visible_diff_rows,
};
use crate::workbench_app::shell_state::DrawerMode;

#[test]
fn diff_row_height_and_viewport_budget_are_consistent() {
    assert!((DIFF_ROW_HEIGHT_PX - 21.0).abs() < f64::EPSILON);
    assert!((DIFF_HEADER_HEIGHT_PX - 24.0).abs() < f64::EPSILON);
    let hidden_sbs = visible_diff_rows(900.0, DrawerMode::Hidden, DiffViewLayout::SideBySide);
    let split_sbs = visible_diff_rows(900.0, DrawerMode::Split, DiffViewLayout::SideBySide);
    let split_tb = visible_diff_rows(900.0, DrawerMode::Split, DiffViewLayout::TopBottom);
    let unified = visible_diff_rows(900.0, DrawerMode::Hidden, DiffViewLayout::Unified);
    assert!(hidden_sbs > split_sbs);
    assert!(split_sbs >= 10);
    assert!(split_tb >= 5 && split_tb <= split_sbs);
    assert!(unified >= hidden_sbs);
    assert_eq!(
        visible_diff_rows(f32::NAN, DrawerMode::Split, DiffViewLayout::SideBySide),
        1
    );
}

#[test]
fn max_diff_scroll_row_prevents_scrolling_into_blank_space() {
    assert_eq!(max_diff_scroll_row(0, 30), 0);
    assert_eq!(max_diff_scroll_row(10, 30), 0);
    assert_eq!(max_diff_scroll_row(30, 30), 0);
    assert_eq!(max_diff_scroll_row(100, 30), 70);
    assert_eq!(max_diff_scroll_row(100, 0), 99);
}

struct TempRepo(PathBuf);

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn scroll_diff_clamps_to_total_minus_visible_rows_and_localizes_headers() {
    let (lb, rb, lh, rh) = localized_diff_sides(&DiffCompareMode::IndexVsWorktree);
    assert_eq!(lb, crate::workbench_app::i18n::tr("git-diff-side-index"));
    assert_eq!(rb, crate::workbench_app::i18n::tr("git-diff-side-worktree"));
    assert_eq!(lh, crate::workbench_app::i18n::tr("git-diff-side-index-full"));
    assert_eq!(rh, crate::workbench_app::i18n::tr("git-diff-side-worktree-full"));

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("kode-w6-diff-clamp-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let temp = TempRepo(dir);
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&temp.0)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {:?} failed: {e}", args));
        assert!(
            out.status.success(),
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "W6"]);
    run(&["config", "user.email", "w6@kode.local"]);
    run(&["config", "core.autocrlf", "false"]);
    let old_text: String = (1..=60).map(|i| format!("line_{i}\n")).collect();
    std::fs::write(temp.0.join("sample.rs"), &old_text)
        .unwrap_or_else(|e| panic!("write failed: {e}"));
    run(&["add", "-A"]);
    run(&["commit", "-m", "init"]);
    let new_text = old_text.replace("line_1\n", "line_1_mod\n");
    std::fs::write(temp.0.join("sample.rs"), &new_text)
        .unwrap_or_else(|e| panic!("write failed: {e}"));
    run(&["add", "-A"]);
    run(&["commit", "-m", "second"]);

    let mut controller = GitLogController::new(temp.0.clone());
    // Verify CommitVsParent short-hash headers from a real committed revision.
    controller
        .open_commit_file_by_index(0)
        .unwrap_or_else(|e| panic!("open commit file failed: {e}"));
    let commit_proj = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing commit diff projection"));
    assert_eq!(commit_proj.left_badge, crate::workbench_app::i18n::tr("git-diff-side-parent"));
    assert_eq!(commit_proj.right_badge, crate::workbench_app::i18n::tr("git-diff-side-current"));
    assert_eq!(commit_proj.left_header.len(), 7);
    assert_eq!(commit_proj.right_header.len(), 7);

    // Verify scroll_diff clamps strictly to total_rows - visible_rows.
    let fold_ids: Vec<u64> = controller
        .diff_doc
        .as_ref()
        .map(|d| d.folds().into_iter().map(|f| f.fold_id).collect())
        .unwrap_or_default();
    for fid in fold_ids {
        controller.toggle_diff_fold(fid);
    }
    controller.set_diff_viewport_rows(20);
    controller.scroll_diff(999);
    let proj = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing diff projection"));
    assert!(proj.total_rows >= 60);
    assert_eq!(proj.scroll_row, proj.total_rows - 20);

    // Growing viewport larger than total_rows clamps scroll_row all the way to 0.
    controller.set_diff_viewport_rows(proj.total_rows + 20);
    let proj2 = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing diff projection"));
    assert_eq!(proj2.scroll_row, 0);
}

fn init_multi_hunk_repo(tag: &str) -> TempRepo {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("kode-w9-{tag}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let temp = TempRepo(dir);
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&temp.0)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {:?} failed: {e}", args));
        assert!(
            out.status.success(),
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "W9"]);
    run(&["config", "user.email", "w9@kode.local"]);
    run(&["config", "core.autocrlf", "false"]);
    let base: String = (1..=80).map(|i| format!("let v_{i} = {i};\n")).collect();
    std::fs::write(temp.0.join("multi.rs"), &base)
        .unwrap_or_else(|e| panic!("write base failed: {e}"));
    run(&["add", "-A"]);
    run(&["commit", "-m", "base"]);
    let changed = base
        .replace("let v_2 = 2;\n", "let v_2 = 200;\n")
        .replace("let v_40 = 40;\n", "let v_40 = 400;\n")
        .replace("let v_78 = 78;\n", "let v_78 = 780;\n");
    std::fs::write(temp.0.join("multi.rs"), &changed)
        .unwrap_or_else(|e| panic!("write changed failed: {e}"));
    run(&["add", "-A"]);
    run(&["commit", "-m", "multi edit"]);
    temp
}

#[test]
fn expand_diff_fold_is_idempotent_and_preserves_viewport_position() {
    assert_eq!(fold_expansion_scroll_row(10, 4, 20, 100, 15), 30);
    assert_eq!(fold_expansion_scroll_row(10, 12, 20, 100, 15), 10);
    assert_eq!(fold_expansion_scroll_row(10, 2, 20, 25, 15), 10);

    let temp = init_multi_hunk_repo("fold");
    let mut controller = GitLogController::new(temp.0.clone());
    controller
        .open_commit_file_by_index(0)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    controller.set_diff_viewport_rows(12);

    let fold_ids: Vec<u64> = controller
        .diff_doc
        .as_ref()
        .map(|d| d.folds().into_iter().map(|f| f.fold_id).collect())
        .unwrap_or_default();
    assert!(!fold_ids.is_empty());
    let before = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing projection"));
    assert_eq!(controller.expand_diff_fold(999_999), None);
    assert_eq!(controller.expand_diff_fold(fold_ids[0]), Some(true));
    let after = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing projection"));
    assert!(after.total_rows > before.total_rows);
    // Repeating expand_diff_fold must not collapse an already expanded block.
    assert_eq!(controller.expand_diff_fold(fold_ids[0]), Some(false));
    let after_repeat = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing projection"));
    assert_eq!(after_repeat.total_rows, after.total_rows);
}

#[test]
fn horizontal_scroll_and_word_wrap_toggle_sync_cleanly() {
    let mut vp = DiffViewViewportState::default();
    assert_eq!(vp.scroll_horizontal(8), 8);
    assert_eq!(vp.scroll_horizontal(-3), 5);
    assert_eq!(vp.scroll_horizontal(-50), 0);
    assert!(vp.toggle_word_wrap());
    assert_eq!(vp.scroll_col, 0);
    assert_eq!(vp.scroll_horizontal(12), 0);
    assert!(!vp.toggle_word_wrap());

    let temp = init_multi_hunk_repo("wrap");
    let mut controller = GitLogController::new(temp.0.clone());
    controller
        .open_commit_file_by_index(0)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    assert_eq!(controller.diff_scroll_col(), 0);
    assert!(!controller.diff_word_wrap());
    assert_eq!(controller.scroll_horizontal(14), 14);
    assert_eq!(controller.diff_scroll_col(), 14);
    let synced = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing diff projection"));
    assert_eq!(synced.scroll_col, 14);
    assert!(!synced.word_wrap);

    assert!(controller.toggle_word_wrap());
    assert_eq!(controller.diff_scroll_col(), 0);
    assert_eq!(controller.scroll_horizontal(9), 0);
    let synced_wrap = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing diff projection"));
    assert_eq!(synced_wrap.scroll_col, 0);
    assert!(synced_wrap.word_wrap);
}

#[test]
fn hunk_navigation_wraps_with_context_and_f4_jump_returns_exact_location() {
    assert_eq!(hunk_scroll_row_with_context(10, 50, 20, 3), 7);
    assert_eq!(hunk_scroll_row_with_context(1, 50, 20, 3), 0);
    assert_eq!(hunk_scroll_row_with_context(48, 50, 20, 3), 30);
    assert_eq!(hunk_scroll_row_centered(20, 50, 12), 14);
    assert_eq!(hunk_scroll_row_centered(2, 50, 12), 0);
    assert_eq!(hunk_scroll_row_centered(48, 50, 12), 38);

    let temp = init_multi_hunk_repo("nav");
    let mut controller = GitLogController::new(temp.0.clone());
    assert_eq!(controller.jump_to_source_location(), None);

    controller
        .open_commit_file_by_index(0)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    controller.set_diff_viewport_rows(12);
    let p0 = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing projection"));
    assert_eq!(p0.hunk_count, 3);
    assert_eq!(p0.active_hunk, 0);
    assert_eq!(
        controller.jump_to_source_location(),
        Some(("multi.rs".to_owned(), 2, 1))
    );

    controller.next_hunk();
    let p1 = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing projection"));
    assert_eq!(p1.active_hunk, 1);
    assert_eq!(
        controller.jump_to_source_location(),
        Some(("multi.rs".to_owned(), 40, 1))
    );
    let target_logical = controller
        .diff_doc
        .as_ref()
        .zip(controller.diff_active_hunk_id)
        .and_then(|(doc, id)| doc.visible_hunk_row_position(id))
        .unwrap_or(0);
    assert!(p1.scroll_row <= target_logical);
    let expected_center = target_logical.saturating_sub(12 / 2);
    assert_eq!(
        p1.scroll_row, expected_center,
        "F7 hunk navigation must vertically center the active hunk"
    );

    controller.next_hunk();
    assert_eq!(
        controller.jump_to_source_location(),
        Some(("multi.rs".to_owned(), 78, 1))
    );
    // Wraps from last hunk back to first hunk.
    controller.next_hunk();
    assert_eq!(
        controller.jump_to_source_location(),
        Some(("multi.rs".to_owned(), 2, 1))
    );
    // Wraps backward from first hunk to last hunk.
    controller.prev_hunk();
    assert_eq!(
        controller.jump_to_source_location(),
        Some(("multi.rs".to_owned(), 78, 1))
    );
}

#[test]
fn scroll_to_hunk_jumps_directly_to_exact_ordinal_and_clamps() {
    let temp = init_multi_hunk_repo("direct-hunk");
    let mut controller = GitLogController::new(temp.0.clone());
    controller
        .open_commit_file_by_index(0)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    controller.set_diff_viewport_rows(12);

    // Jump straight from hunk 0 to hunk 2 without stepping through hunk 1.
    controller.scroll_to_hunk(2);
    let p2 = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing projection"));
    assert_eq!(p2.active_hunk, 2);
    assert_eq!(
        controller.jump_to_source_location(),
        Some(("multi.rs".to_owned(), 78, 1))
    );

    // Jump directly back to hunk 0, then to middle hunk 1.
    controller.scroll_to_hunk(0);
    assert_eq!(
        controller.jump_to_source_location(),
        Some(("multi.rs".to_owned(), 2, 1))
    );
    controller.scroll_to_hunk(1);
    assert_eq!(
        controller.jump_to_source_location(),
        Some(("multi.rs".to_owned(), 40, 1))
    );

    // Out-of-bounds ordinal clamps cleanly to the last visible hunk.
    controller.scroll_to_hunk(99);
    let p_clamped = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing projection"));
    assert_eq!(p_clamped.active_hunk, 2);
    assert_eq!(
        controller.jump_to_source_location(),
        Some(("multi.rs".to_owned(), 78, 1))
    );
}

#[test]
fn reduce_workbench_diff_jump_to_hunk_routes_to_exact_ordinal() {
    use std::cell::RefCell;
    use std::num::NonZeroU32;
    use std::rc::Rc;

    use kpui::prelude::{Tx, ValueState, WindowId};

    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState, reduce_workbench};

    let temp = init_multi_hunk_repo("reduce-hunk");
    let wb = KodeWorkbench::new(&temp.0).unwrap_or_else(|e| panic!("wb init failed: {e}"));
    let mut state = ValueState(WorkbenchState::new(
        Rc::new(RefCell::new(wb)),
        WindowId::new(1, NonZeroU32::MIN),
    ));
    state
        .0
        .controller
        .borrow_mut()
        .git_log_mut()
        .open_commit_file_by_index(0)
        .unwrap_or_else(|e| panic!("open diff failed: {e}"));
    state
        .0
        .controller
        .borrow_mut()
        .git_log_mut()
        .set_diff_viewport_rows(12);

    for (target, expected_line) in [(2_u64, 78_u64), (0, 2), (1, 40)] {
        reduce_workbench(&mut state, WorkbenchMsg::DiffJumpToHunk(target), &mut Tx::new())
            .unwrap_or_else(|e| panic!("reduce DiffJumpToHunk({target}) failed: {e:?}"));
        let ctrl = state.0.controller.borrow();
        let proj = ctrl
            .git_log()
            .diff_projection()
            .unwrap_or_else(|| panic!("missing diff projection"));
        assert_eq!(proj.active_hunk, target as usize);
        assert_eq!(
            ctrl.git_log().jump_to_source_location(),
            Some(("multi.rs".to_owned(), expected_line, 1))
        );
    }
}

#[test]
fn show_diff_action_opens_side_by_side_diff_for_selected_commit_first_file() {
    let temp = init_multi_hunk_repo("show-diff-eye");
    let secondary = init_multi_hunk_repo("show-diff-secondary");
    std::fs::write(secondary.0.join("other.rs"), "fn main() {}\n")
        .unwrap_or_else(|e| panic!("write other.rs failed: {e}"));
    let git_out = |dir: &PathBuf, args: &[&str]| -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let _ = git_out(&secondary.0, &["add", "-A"]);
    let _ = git_out(&secondary.0, &["commit", "-m", "secondary change"]);

    let mut controller = GitLogController::new(temp.0.clone());
    // Primary repo commit opens index 0 in Side-by-Side Diff.
    controller
        .open_commit_file_by_index(0)
        .unwrap_or_else(|e| panic!("open primary commit diff failed: {e}"));
    let primary_proj = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing primary diff projection"));
    assert_eq!(primary_proj.path, "multi.rs");
    assert_eq!(primary_proj.layout, DiffViewLayout::SideBySide);
    assert!(primary_proj.is_commit_diff);

    // Secondary repo commit owned via `e4.commit_repos` also opens its own first file.
    let sec_controller = GitLogController::new(secondary.0.clone());
    let sec_details = sec_controller
        .selected_details
        .unwrap_or_else(|| panic!("missing secondary commit details"));
    assert_eq!(sec_details.files[0].path, "other.rs");
    let handle = kode_git::CommitHandle::new(99);
    controller.e4.commit_repos.insert(
        handle,
        super::super::async_git::CommitRepoMeta {
            name: "secondary".to_owned(),
            root: secondary.0.clone(),
        },
    );
    controller.selected_handle = Some(handle);
    controller.selected_details = Some(sec_details);
    controller
        .open_commit_file_by_index(0)
        .unwrap_or_else(|e| panic!("open secondary commit diff failed: {e}"));
    let sec_proj = controller
        .diff_projection()
        .unwrap_or_else(|| panic!("missing secondary diff projection"));
    assert_eq!(sec_proj.path, "other.rs");
    assert_eq!(sec_proj.layout, DiffViewLayout::SideBySide);
    assert!(sec_proj.is_commit_diff);
}

#[test]
fn probe_worktree_summary_reports_exact_size_for_oversized_and_binary_untracked_files() {
    use kode_git::DiffSummaryReason;
    let temp = init_multi_hunk_repo("oversized-untracked");
    let huge_len = 16 * 1024 * 1024 + 4096;
    let huge = vec![b'x'; huge_len];
    std::fs::write(temp.0.join("huge.txt"), &huge).unwrap_or_else(|e| panic!("write huge: {e}"));
    let mut bin = vec![b'a'; 128];
    bin.push(0);
    std::fs::write(temp.0.join("raw.bin"), &bin).unwrap_or_else(|e| panic!("write bin: {e}"));

    let huge_doc = super::probe_worktree_summary_doc(
        &temp.0, 1, "huge.txt", &DiffCompareMode::IndexVsWorktree,
        kode_git::DiffWhitespacePolicy::Exact,
    ).unwrap_or_else(|| panic!("expected oversized summary doc"));
    let huge_summary = huge_doc.summary().unwrap_or_else(|| panic!("missing summary"));
    assert_eq!(huge_summary.reason, DiffSummaryReason::TextBudgetExceeded);
    assert_eq!(huge_summary.old_bytes, 0);
    assert_eq!(huge_summary.new_bytes, huge_len);
    assert_ne!(huge_summary.reason, DiffSummaryReason::BinaryContent);

    let bin_doc = super::probe_worktree_summary_doc(
        &temp.0, 2, "raw.bin", &DiffCompareMode::IndexVsWorktree,
        kode_git::DiffWhitespacePolicy::Exact,
    ).unwrap_or_else(|| panic!("expected binary summary doc"));
    let bin_summary = bin_doc.summary().unwrap_or_else(|| panic!("missing bin summary"));
    assert_eq!(bin_summary.reason, DiffSummaryReason::BinaryContent);
    assert_eq!(bin_summary.new_bytes, bin.len());
}
