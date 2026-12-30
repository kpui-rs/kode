// @author kongweiguang

//! Round-3 regression tests for race-free revert, rename navigation, visible hunks, and visual bounds.

use kode_git::{DiffCompareMode, DiffViewLayout, DiffWhitespacePolicy, GitCliRepo};
use kpui::prelude::NodeKey;

use super::super::hunk_ops::{WorktreePublishOutcome, revert_worktree_hunk_with_hooks};
use super::{TempRepo, new_session, subtree_texts};
use crate::workbench_app::messages::{G3Command, WorkbenchMsg};
use crate::workbench_app::shell_state::PanelId;

#[test]
fn revert_worktree_hunk_absent_target_recreated_before_publish_preserves_new_file() {
    let temp = TempRepo::new("revert-absent-race");
    let content = "line_1\nline_2\nline_3\n";
    temp.write("gone.txt", content);
    temp.commit("add gone.txt");

    let file_path = temp.dir.join("gone.txt");
    std::fs::remove_file(&file_path).unwrap_or_else(|e| panic!("remove failed: {e}"));

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let doc = kode_git::compute_repo_diff_document(
        &repo,
        1,
        "gone.txt",
        DiffCompareMode::IndexVsWorktree,
        DiffWhitespacePolicy::Exact,
        kode_git::RepositoryRevision::new(1),
        kode_buffer::DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("diff failed: {e}"));
    let first_hunk = doc.visible_hunk_ids().first().copied();
    let recreated = b"CONCURRENTLY RECREATED FILE\n";

    let err = revert_worktree_hunk_with_hooks(
        &repo,
        &doc,
        first_hunk,
        || {},
        || {
            std::fs::write(&file_path, recreated)
                .unwrap_or_else(|e| panic!("recreate failed: {e}"));
        },
    )
    .expect_err("recreated absent target must never be overwritten");
    assert!(
        err.contains("concurrently"),
        "expected concurrency error, got: {err}"
    );
    let on_disk = std::fs::read(&file_path).unwrap_or_else(|e| panic!("read failed: {e}"));
    assert_eq!(on_disk, recreated);
}

#[test]
fn revert_worktree_hunk_concurrent_write_after_validation_preserves_bytes() {
    let temp = TempRepo::new("revert-swap-race");
    let base: String = (1..=10).map(|i| format!("line_{i}\n")).collect();
    temp.write("swap.txt", &base);
    temp.commit("initial");

    let modified = base.replace("line_2\n", "line_2_local\n");
    temp.write("swap.txt", &modified);

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let doc = kode_git::compute_repo_diff_document(
        &repo,
        1,
        "swap.txt",
        DiffCompareMode::IndexVsWorktree,
        DiffWhitespacePolicy::Exact,
        kode_git::RepositoryRevision::new(1),
        kode_buffer::DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("diff failed: {e}"));
    let first_hunk = doc.visible_hunk_ids().first().copied();
    let concurrent = b"CONCURRENT REPLACEMENT\n";
    let file_path = temp.dir.join("swap.txt");

    let err = revert_worktree_hunk_with_hooks(
        &repo,
        &doc,
        first_hunk,
        || {},
        || {
            std::fs::write(&file_path, concurrent)
                .unwrap_or_else(|e| panic!("concurrent write failed: {e}"));
        },
    )
    .expect_err("concurrent file appearing before swap publish must abort");
    assert!(
        err.contains("concurrently"),
        "expected concurrency error, got: {err}"
    );
    let on_disk = std::fs::read(&file_path).unwrap_or_else(|e| panic!("read failed: {e}"));
    assert_eq!(on_disk, concurrent);
}

#[test]
fn step_file_preserves_old_path_for_renamed_commit_file() {
    let temp = TempRepo::new("step-file-rename");
    let body = "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\n";
    temp.write("a_normal.txt", body);
    temp.write("b_old.txt", body);
    temp.commit("base files");

    temp.write("a_normal.txt", &body.replace("line 2\n", "line 2 mod\n"));
    temp.git(&["mv", "b_old.txt", "z_new.txt"]);
    temp.write("z_new.txt", &body.replace("line 5\n", "line 5 renamed\n"));
    temp.commit("edit normal and rename");

    let session = new_session(&temp.dir);
    let mut c = session.controller.borrow_mut();
    c.git_log_mut()
        .refresh()
        .unwrap_or_else(|e| panic!("refresh failed: {e}"));
    let head = c.git_log().paginator.commits()[0].handle;
    c.git_log_mut()
        .select_commit(head)
        .unwrap_or_else(|e| panic!("select commit failed: {e}"));
    let details = c
        .git_log()
        .selected_details
        .clone()
        .unwrap_or_else(|| panic!("missing selected details"));
    let normal_idx = details
        .files
        .iter()
        .position(|f| f.path == "a_normal.txt")
        .unwrap_or_else(|| panic!("a_normal.txt missing from commit details"));
    let rename_idx = details
        .files
        .iter()
        .position(|f| f.path == "z_new.txt")
        .unwrap_or_else(|| panic!("z_new.txt missing from commit details"));
    let delta = rename_idx as isize - normal_idx as isize;

    c.git_log_mut()
        .open_commit_file_by_index(normal_idx)
        .unwrap_or_else(|e| panic!("open normal file failed: {e}"));
    c.git_log_mut()
        .step_file(delta)
        .unwrap_or_else(|e| panic!("step_file to renamed file failed: {e}"));

    let proj = c
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("missing diff projection"));
    assert_eq!(proj.path, "z_new.txt");
    assert_eq!(
        proj.added_lines, 1,
        "renamed file must diff against parent old_path (1 added line, not full addition)"
    );
    assert_eq!(proj.removed_lines, 1);

    // Verify wrapping back via Prev File also preserves normal -> rename old_path navigation.
    c.git_log_mut()
        .step_file(-delta)
        .unwrap_or_else(|e| panic!("step_file back failed: {e}"));
    assert_eq!(
        c.git_log().diff_projection().map(|d| d.path),
        Some("a_normal.txt".to_owned())
    );
}

#[test]
fn ignore_whitespace_reconciles_active_hunk_and_stages_visible_hunk_only() {
    let temp = TempRepo::new("ws-visible-hunk");
    let base: String = (1..=20).map(|i| format!("let v_{i} = {i};\n")).collect();
    temp.write("logic.rs", &base);
    temp.commit("initial");

    // Hunk 0 (line 2) is whitespace-only; hunk 1 (line 18) is a real code change.
    let modified = base
        .replace("let v_2 = 2;\n", "let   v_2   =   2;\n")
        .replace("let v_18 = 18;\n", "let v_18 = 999;\n");
    temp.write("logic.rs", &modified);

    let mut session = new_session(&temp.dir);
    {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("logic.rs", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.sync_diff_active();
        assert_eq!(c.git_log().diff_projection().map(|d| d.hunk_count), Some(2));
    }

    // Enable IgnoreWhitespace: active hunk must reconcile from hunk 0 to visible hunk 1.
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffToggleIgnoreWhitespace))
        .unwrap_or_else(|e| panic!("toggle whitespace failed: {e}"));
    {
        let c = session.controller.borrow();
        let proj = c
            .git_log()
            .diff_projection()
            .unwrap_or_else(|| panic!("missing diff projection"));
        assert_eq!(proj.hunk_count, 1);
        assert_eq!(proj.active_hunk, 0);
        let doc = c
            .git_log()
            .diff_doc
            .as_ref()
            .unwrap_or_else(|| panic!("missing diff doc"));
        assert_eq!(
            c.git_log().diff_active_hunk_id,
            Some(doc.exact_snapshot().hunks()[1].header().id())
        );
    }

    // Stage Hunk must stage hunk 1 (substantive), NOT hunk 0 (whitespace-only).
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffStageActiveHunk))
        .unwrap_or_else(|e| panic!("stage visible hunk failed: {e}"));
    let cached = temp.git(&["diff", "--cached"]);
    assert!(
        cached.contains("let v_18 = 999;"),
        "visible hunk 1 must be staged, got: {cached}"
    );
    assert!(
        !cached.contains("let   v_2   =   2;"),
        "hidden whitespace-only hunk 0 must NOT be staged, got: {cached}"
    );

    // Zero visible hunks remain under IgnoreWhitespace; staging must return a clear error.
    let err = session
        .controller
        .borrow_mut()
        .git_log_mut()
        .stage_active_hunk()
        .expect_err("must refuse staging when 0 visible hunks remain");
    assert!(
        err.contains("no visible hunk"),
        "expected explicit zero-visible-hunk error, got: {err}"
    );
}

#[test]
fn diff_toolbar_and_rows_truncate_long_text_and_flat_details_separates_status_badge() {
    let temp = TempRepo::new("visual-polish");
    let nested = "apps/kode/src/workbench_app/controller/git_log/deep/example_file.rs";
    let long_old = format!("const A: &str = \"{}\";\n", "x".repeat(130));
    let long_new = format!("const A: &str = \"{}\";\n", "y".repeat(130));
    temp.write(nested, &long_old);
    temp.commit("add nested file");
    temp.write(nested, &long_new);

    let mut session = new_session(&temp.dir);
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
        .unwrap_or_else(|e| panic!("open Git panel failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::GitLogToggleTreeFlat))
        .unwrap_or_else(|e| panic!("switch flat failed: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path(nested, DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.git_log_mut().set_diff_layout(DiffViewLayout::SideBySide);
        c.sync_diff_active();
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("sync failed: {e}"));

    let toolbar_texts = subtree_texts(&session, NodeKey::from_str("kode/diff/toolbar"));
    assert!(
        toolbar_texts.iter().any(|t| t.starts_with('…')
            && t.ends_with("example_file.rs")
            && t.chars().count() <= 26),
        "expected truncated tail path in toolbar, got: {toolbar_texts:?}"
    );
    let diff_texts = subtree_texts(&session, NodeKey::from_str("kode/diff/root"));
    assert!(
        diff_texts
            .iter()
            .any(|t| t.starts_with("const A:") && t.ends_with('…') && t.chars().count() == 54),
        "expected side-by-side line truncated to 54 chars with ellipsis"
    );

    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffLayoutUnified))
        .unwrap_or_else(|e| panic!("switch unified failed: {e}"));
    let unified_texts = subtree_texts(&session, NodeKey::from_str("kode/diff/root"));
    assert!(
        unified_texts
            .iter()
            .any(|t| t.starts_with("const A:") && t.ends_with('…') && t.chars().count() == 108),
        "expected unified line truncated to 108 chars with ellipsis"
    );

    // Wave 21 simultaneous right split: top Changed Files (child(3)) and bottom Details (child(5)).
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.bottom)
        .unwrap_or(&[]);
    let details_root = NodeKey::from_str("kode/git_log/root").child(7);
    assert!(slots.iter().any(|s| s.key == details_root.child(3)), "top files pane must emit");
    assert!(slots.iter().any(|s| s.key == details_root.child(5)), "bottom details pane must emit");
    let boxed_status = slots
        .iter()
        .find(|s| s.key == details_root.child(3).child(6).child(1).child(100).child(3));
    assert!(boxed_status.is_none(), "file rows must omit boxed A/M/D status badges");
}

#[cfg(unix)]
#[test]
fn revert_worktree_hunk_retains_conflict_backup_when_open_fd_mutates_after_displacement() {
    use std::io::{Seek, SeekFrom, Write};

    let temp = TempRepo::new("revert-backup-fd-race");
    let base: String = (1..=10).map(|i| format!("line_{i}\n")).collect();
    temp.write("fd_race.txt", &base);
    temp.commit("initial");

    let modified = base.replace("line_2\n", "line_2_local\n");
    temp.write("fd_race.txt", &modified);
    let file_path = temp.dir.join("fd_race.txt");
    let mut open_writer = std::fs::OpenOptions::new()
        .write(true)
        .open(&file_path)
        .unwrap_or_else(|e| panic!("open writer failed: {e}"));

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let doc = kode_git::compute_repo_diff_document(
        &repo,
        1,
        "fd_race.txt",
        DiffCompareMode::IndexVsWorktree,
        DiffWhitespacePolicy::Exact,
        kode_git::RepositoryRevision::new(1),
        kode_buffer::DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("diff failed: {e}"));
    let first_hunk = doc.visible_hunk_ids().first().copied();
    let mutated = b"MUTATED_THROUGH_OPEN_FD\n";

    let outcome = revert_worktree_hunk_with_hooks(
        &repo,
        &doc,
        first_hunk,
        || {},
        || {
            open_writer
                .set_len(0)
                .unwrap_or_else(|e| panic!("truncate failed: {e}"));
            open_writer
                .seek(SeekFrom::Start(0))
                .unwrap_or_else(|e| panic!("seek failed: {e}"));
            open_writer
                .write_all(mutated)
                .unwrap_or_else(|e| panic!("write mutated failed: {e}"));
            open_writer
                .sync_all()
                .unwrap_or_else(|e| panic!("sync failed: {e}"));
        },
    )
    .unwrap_or_else(|e| panic!("mutated backup must still publish with retained backup: {e}"));
    let notice = outcome
        .retained_backup_notice()
        .unwrap_or_else(|| panic!("expected retained-backup notice"));
    let WorktreePublishOutcome::PublishedWithRetainedBackup {
        backup_path,
        conflict_detected,
        ..
    } = outcome
    else {
        panic!("expected PublishedWithRetainedBackup outcome");
    };
    assert!(conflict_detected, "expected conflict_detected = true");
    assert!(backup_path.starts_with(repo.git_dir().join("kode-revert-backups")));
    assert!(
        notice.contains(&backup_path.display().to_string()),
        "got: {notice}"
    );
    assert_eq!(
        std::fs::read(&backup_path).unwrap_or_else(|e| panic!("read backup failed: {e}")),
        mutated
    );
    assert_eq!(
        std::fs::read_to_string(&file_path).unwrap_or_else(|e| panic!("read target failed: {e}")),
        base
    );
}

#[test]
fn retained_backup_outcome_refreshes_diff_and_git_state_with_notice() {
    for conflict_detected in [false, true] {
        let label = if conflict_detected {
            "conflict"
        } else {
            "clean"
        };
        let temp = TempRepo::new(&format!("retained-refresh-{label}"));
        let base = "line_1\nline_2\nline_3\n";
        temp.write("retained.txt", base);
        temp.commit("initial");
        temp.write("retained.txt", "line_1\nline_2_local\nline_3\n");

        let session = new_session(&temp.dir);
        let mut c = session.controller.borrow_mut();
        c.refresh_git_state();
        c.git_log_mut()
            .open_diff_path("retained.txt", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        assert_eq!(c.git_log().diff_projection().map(|d| d.hunk_count), Some(1));
        assert!(c.stage_state_for("retained.txt").is_some());

        // Simulate completed worktree publication with a displaced backup kept in `.git`.
        temp.write("retained.txt", base);
        let backup_path = temp
            .dir
            .join(".git")
            .join("kode-revert-backups")
            .join(format!("retained-{label}.bak"));
        let detail = if conflict_detected {
            "worktree updated; concurrent write detected".to_owned()
        } else {
            "worktree updated".to_owned()
        };
        let notice = c.git_log_mut().finish_revert_outcome(
            std::time::Instant::now(),
            "retained.txt",
            DiffCompareMode::IndexVsWorktree,
            0,
            WorktreePublishOutcome::PublishedWithRetainedBackup {
                backup_path: backup_path.clone(),
                conflict_detected,
                detail,
            },
        );
        c.refresh_git_state();
        let notice = notice.unwrap_or_else(|| panic!("expected retained-backup notice"));
        assert!(
            notice.contains(&backup_path.display().to_string()),
            "notice missing backup path: {notice}"
        );
        assert_eq!(notice.contains("conflict"), conflict_detected);
        assert_eq!(c.git_log().diff_projection().map(|d| d.hunk_count), Some(0));
        assert!(c.stage_state_for("retained.txt").is_none());
    }
}

#[cfg(unix)]
#[test]
fn diff_revert_command_retains_git_clean_backup_and_sets_notice() {
    let temp = TempRepo::new("revert-cmd-retained");
    let base = "line_1\nline_2\nline_3\n";
    temp.write("cmd.txt", base);
    temp.commit("initial");
    temp.write("cmd.txt", "line_1\nline_2_local\nline_3\n");

    let mut session = new_session(&temp.dir);
    {
        let mut c = session.controller.borrow_mut();
        c.refresh_git_state();
        c.git_log_mut()
            .open_diff_path("cmd.txt", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.sync_diff_active();
    }
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffRevertActiveHunk))
        .unwrap_or_else(|e| panic!("revert command failed: {e}"));
    let notice = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state read failed: {e}"))
        .0
        .shell
        .notice
        .clone()
        .unwrap_or_else(|| panic!("expected retained-backup notice in shell state"));
    assert!(
        notice.contains("kode-revert-backups"),
        "expected repo-local backup dir in notice: {notice}"
    );
    let c = session.controller.borrow();
    assert_eq!(c.git_log().diff_projection().map(|d| d.hunk_count), Some(0));
    assert!(c.stage_state_for("cmd.txt").is_none());
    assert!(temp.git(&["status", "--porcelain"]).trim().is_empty());
}
