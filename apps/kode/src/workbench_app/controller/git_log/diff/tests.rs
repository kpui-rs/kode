// @author kongweiguang

//! Unit tests for diff row metrics, viewport budgets, and `scroll_diff` clamping.

use std::path::PathBuf;
use std::process::Command;

use kode_git::{DiffCompareMode, DiffViewLayout};

use super::{
    DIFF_HEADER_HEIGHT_PX, DIFF_ROW_HEIGHT_PX, GitLogController, localized_diff_sides,
    max_diff_scroll_row, visible_diff_rows,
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
        visible_diff_rows(400.0, DrawerMode::FullBody, DiffViewLayout::SideBySide),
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
    assert_eq!((lb, rb), ("暂存区", "工作区"));
    assert_eq!(lh, "暂存区 (Index)");
    assert_eq!(rh, "工作区 (Worktree)");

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
    assert_eq!(commit_proj.left_badge, "父提交");
    assert_eq!(commit_proj.right_badge, "当前提交");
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
