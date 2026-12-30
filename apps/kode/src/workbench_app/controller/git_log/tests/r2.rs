// @author kongweiguang

//! Wave 5 re-audit and Windows 11 150% DPI screenshot QA regression tests.

use kode_buffer::ByteOffset;
use kode_git::{DiffCompareMode, DiffViewLayout, GitCliRepo, load_commit_details};
use kpui::prelude::{HeadlessHost, NodeKey, Slot};

use super::super::hunk_ops::revert_worktree_hunk_with_hook;
use super::{TempRepo, new_session, subtree_texts};
use crate::fixture::WorkbenchSession;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::messages::{G3Command, WorkbenchMsg};
use crate::workbench_app::shell_state::PanelId;

fn find_bound_slot(
    session: &WorkbenchSession<HeadlessHost>,
    key: NodeKey,
) -> Option<(kpui::types::ScopeId, usize)> {
    session.scopes.all().into_iter().find_map(|scope| {
        let idx = session
            .runtime
            .kernel()
            .committed_scope_slots(scope)?
            .iter()
            .position(|slot| slot.key == key && slot.binding != Slot::NONE_INDEX)?;
        Some((scope, idx))
    })
}

pub(super) fn activate_key(session: &mut WorkbenchSession<HeadlessHost>, key: NodeKey) -> bool {
    let Some((scope, index)) = find_bound_slot(session, key) else {
        return false;
    };
    session
        .activate_in(scope, index)
        .unwrap_or_else(|e| panic!("slot activation failed for {key:?}: {e}"));
    true
}

#[test]
fn revert_worktree_hunk_refuses_concurrent_external_write_and_preserves_bytes() {
    let temp = TempRepo::new("revert-race");
    let base: String = (1..=10).map(|i| format!("line_{i}\n")).collect();
    temp.write("race.txt", &base);
    temp.commit("initial");

    let modified = base.replace("line_2\n", "line_2_local\n");
    temp.write("race.txt", &modified);

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let doc = kode_git::compute_repo_diff_document(
        &repo,
        1,
        "race.txt",
        DiffCompareMode::IndexVsWorktree,
        kode_git::DiffWhitespacePolicy::Exact,
        kode_git::RepositoryRevision::new(1),
        kode_buffer::DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("diff failed: {e}"));

    let external_bytes = b"EXTERNAL CONCURRENT WRITE\nline_2_external\n";
    let file_path = temp.dir.join("race.txt");
    let first_hunk = doc.visible_hunk_ids().first().copied();
    let err = revert_worktree_hunk_with_hook(&repo, &doc, first_hunk, || {
        std::fs::write(&file_path, external_bytes)
            .unwrap_or_else(|e| panic!("external write failed: {e}"));
    })
    .expect_err("concurrent external write must abort worktree hunk revert");
    assert!(
        err.contains("concurrently"),
        "expected conflict message mentioning concurrency, got: {err}"
    );
    let on_disk = std::fs::read(&file_path).unwrap_or_else(|e| panic!("read failed: {e}"));
    assert_eq!(
        on_disk, external_bytes,
        "externally written bytes must remain completely untouched"
    );
}

#[test]
fn revert_worktree_hunk_refuses_dirty_open_document_tab() {
    let temp = TempRepo::new("revert-dirty-tab");
    temp.write("doc.txt", "line_1\nline_2\nline_3\n");
    temp.commit("initial");
    temp.write("doc.txt", "line_1\nline_2_disk\nline_3\n");

    let session = new_session(&temp.dir);
    {
        let mut c = session.controller.borrow_mut();
        c.open_file("doc.txt")
            .unwrap_or_else(|e| panic!("open file failed: {e}"));
        c.edit_active(ByteOffset(0), ByteOffset(0), "// unsaved\n")
            .unwrap_or_else(|e| panic!("edit failed: {e}"));
        c.git_log_mut()
            .open_diff_path("doc.txt", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.sync_diff_active();
    }

    let err = session
        .controller
        .borrow_mut()
        .revert_active_diff_hunk()
        .expect_err("dirty open tab must refuse IndexVsWorktree revert");
    assert!(
        err.contains("unsaved"),
        "expected dirty-tab refusal message, got: {err}"
    );
    let on_disk = std::fs::read_to_string(temp.dir.join("doc.txt"))
        .unwrap_or_else(|e| panic!("read failed: {e}"));
    assert!(on_disk.contains("line_2_disk"));
}

#[test]
fn open_commit_rename_diff_shows_single_changed_line_for_utf8_paths() {
    let temp = TempRepo::new("rename-e2e");
    let old_path = "文档/示例.txt";
    let new_path = "文档/重命名.txt";
    temp.write(
        old_path,
        "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\n",
    );
    temp.commit("add original");
    temp.git(&["mv", old_path, new_path]);
    temp.write(
        new_path,
        "line 1\nline 2\nline 3 edited\nline 4\nline 5\nline 6\nline 7\nline 8\n",
    );
    temp.commit("rename and edit one line");

    let session = new_session(&temp.dir);
    {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .refresh()
            .unwrap_or_else(|e| panic!("refresh failed: {e}"));
        let head = c.git_log().paginator.commits()[0].handle;
        c.git_log_mut()
            .select_commit(head)
            .unwrap_or_else(|e| panic!("select commit failed: {e}"));
        c.git_log_mut()
            .open_commit_file_by_index(0)
            .unwrap_or_else(|e| panic!("open rename diff failed: {e}"));
        let proj = c
            .git_log()
            .diff_projection()
            .unwrap_or_else(|| panic!("diff projection missing"));
        assert_eq!(proj.path, new_path);
        assert_eq!(proj.added_lines, 1);
        assert_eq!(proj.removed_lines, 1);
        assert!(proj.is_commit_diff);
        assert!(!proj.allows_stage);
        assert!(!proj.allows_revert);
    }
}

#[test]
fn diff_toolbar_slots_drive_mode_switch_stage_and_revert() {
    let temp = TempRepo::new("toolbar-slots");
    let base: String = (1..=20).map(|i| format!("row_{i}\n")).collect();
    temp.write("ui.txt", &base);
    temp.commit("initial");
    let modified = base
        .replace("row_2\n", "row_2_mod\n")
        .replace("row_18\n", "row_18_mod\n");
    temp.write("ui.txt", &modified);

    let mut session = new_session(&temp.dir);
    {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("ui.txt", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.sync_diff_active();
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("sync failed: {e}"));

    // Stage hunk 1 via the real committed UI slot binding.
    assert!(activate_key(
        &mut session,
        NodeKey::from_str("kode/diff/stage_hunk")
    ));
    let cached = temp.git(&["diff", "--cached"]);
    assert!(
        cached.contains("row_2_mod"),
        "toolbar Stage slot must stage hunk 1"
    );
    assert!(!cached.contains("row_18_mod"));

    // Revert hunk 2 via the real committed UI slot binding.
    assert!(activate_key(
        &mut session,
        NodeKey::from_str("kode/diff/revert_hunk")
    ));
    let after_revert = std::fs::read_to_string(temp.dir.join("ui.txt"))
        .unwrap_or_else(|e| panic!("read failed: {e}"));
    assert!(after_revert.contains("row_18\n") && !after_revert.contains("row_18_mod"));

    // Switch compare mode to HeadVsIndex via the real committed UI slot binding.
    assert!(activate_key(
        &mut session,
        NodeKey::from_str("kode/diff/mode_index")
    ));
    assert!(
        find_bound_slot(&session, NodeKey::from_str("kode/diff/stage_hunk")).is_none(),
        "Stage button must be omitted in HeadVsIndex"
    );
    assert!(
        activate_key(&mut session, NodeKey::from_str("kode/diff/revert_hunk")),
        "Revert button must unstage in HeadVsIndex"
    );
    assert!(
        temp.git(&["diff", "--cached"]).trim().is_empty(),
        "toolbar Revert slot in HeadVsIndex must unstage hunk 1"
    );

    // Switch back to IndexVsWorktree via slot, then verify HeadVsWorktree omits both buttons.
    assert!(activate_key(
        &mut session,
        NodeKey::from_str("kode/diff/mode_worktree")
    ));
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffModeHeadVsWorktree))
        .unwrap_or_else(|e| panic!("mode switch failed: {e}"));
    assert!(find_bound_slot(&session, NodeKey::from_str("kode/diff/stage_hunk")).is_none());
    assert!(find_bound_slot(&session, NodeKey::from_str("kode/diff/revert_hunk")).is_none());
}

#[test]
fn top_bottom_paging_steps_100_rows_without_skipping_and_emits_connectors() {
    let temp = TempRepo::new("top-bottom-pages");
    let old_text: String = (1..=347).map(|i| format!("line_{i:03}\n")).collect();
    let new_text = old_text
        .replace("line_010\n", "line_010_mod\n")
        .replace("line_150\n", "line_150_mod\n")
        .replace("line_250\n", "line_250_mod\n");
    temp.write("paged.txt", &old_text);
    temp.commit("base 350");
    temp.write("paged.txt", &new_text);

    let mut session = new_session(&temp.dir);
    {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("paged.txt", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.git_log_mut().set_diff_layout(DiffViewLayout::TopBottom);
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

    let expected_offsets = [0_usize, 17, 34, 51];
    for (step, expected_scroll) in expected_offsets.iter().enumerate() {
        if step > 0 {
            session
                .dispatch_message(WorkbenchMsg::G3(G3Command::DiffPageDown))
                .unwrap_or_else(|e| panic!("page down failed: {e}"));
        }
        let actual_scroll = session
            .controller
            .borrow()
            .git_log()
            .diff_projection()
            .map(|d| d.scroll_row)
            .unwrap_or(0);
        assert_eq!(actual_scroll, *expected_scroll, "step {step} scroll offset");
        let texts = subtree_texts(&session, NodeKey::from_str("kode/diff/root"));
        assert!(
            !texts.iter().any(|t| t.starts_with("Rows ")),
            "raw English debug footer must stay removed"
        );
    }

    // Verify Side-by-Side renders distinct connector styles on changed rows.
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffLayoutSideBySide))
        .unwrap_or_else(|e| panic!("layout switch failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffPageUp))
        .unwrap_or_else(|e| panic!("page up failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffPageUp))
        .unwrap_or_else(|e| panic!("page up failed: {e}"));
    assert_connector_divider_styled(&session);
}

fn assert_connector_divider_styled(session: &WorkbenchSession<HeadlessHost>) {
    let rows_snapshot = session
        .controller
        .borrow()
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("missing diff projection"));
    assert!(
        !rows_snapshot.connectors.is_empty(),
        "expected visible connector bands"
    );
    let body_node = NodeKey::from_str("kode/diff/root").child(4).child(20);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or(&[]);
    let first_changed_id = rows_snapshot
        .rows
        .iter()
        .find(|row| {
            matches!(
                row,
                kode_git::DiffViewRow::Content {
                    row: kode_git::DiffRow::Modified { .. },
                    ..
                }
            )
        })
        .map(kode_git::DiffViewRow::id)
        .unwrap_or_else(|| panic!("missing modified row"));
    let first_equal_id = rows_snapshot
        .rows
        .iter()
        .find(|row| {
            matches!(
                row,
                kode_git::DiffViewRow::Content {
                    row: kode_git::DiffRow::Equal(_),
                    ..
                }
            )
        })
        .map(kode_git::DiffViewRow::id)
        .unwrap_or_else(|| panic!("missing equal row"));
    let kernel = session.runtime.kernel();
    let changed_canvas = slots
        .iter()
        .find(|s| s.key == body_node.child(first_changed_id.raw()).child(2).child(1));
    let equal_canvas = slots
        .iter()
        .find(|s| s.key == body_node.child(first_equal_id.raw()).child(2).child(1));
    let changed_cmds = changed_canvas
        .and_then(|s| kernel.committed_canvas_commands(session.scopes.editor, s))
        .unwrap_or(&[]);
    let equal_cmds = equal_canvas
        .and_then(|s| kernel.committed_canvas_commands(session.scopes.editor, s))
        .unwrap_or(&[]);
    let changed_has_ribbon = changed_cmds
        .iter()
        .any(|cmd| matches!(cmd, kpui::types::VectorCommand::FillPolygon { .. }));
    let equal_has_only_hairline = !equal_cmds.is_empty()
        && equal_cmds
            .iter()
            .all(|cmd| matches!(cmd, kpui::types::VectorCommand::Line { .. }));
    assert!(
        changed_has_ribbon && equal_has_only_hairline,
        "changed row center gutter must emit a Bezier FillPolygon ribbon while equal rows emit only a hairline"
    );
}

#[test]
fn git_log_truncates_long_subjects_uses_ref_count_and_clamps_visible_rows() {
    let temp = TempRepo::new("layout-qa");
    for i in 1..=12 {
        temp.write("f.txt", &format!("v{i}\n"));
        let msg = if i == 12 {
            "feat(ui): this is a very long commit subject line that would otherwise push the right details pane completely off-screen on a 1440px display"
        } else {
            "short commit"
        };
        temp.commit(msg);
    }
    temp.git(&["branch", "topic/one"]);
    temp.git(&["tag", "v1.0.0"]);

    let mut session = new_session(&temp.dir);
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
        .unwrap_or_else(|e| panic!("open Git panel failed: {e}"));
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

    assert!(GitLogController::visible_graph_rows_for(600.0) >= 20);
    let ref_count = session.controller.borrow().git_log().refs.len();
    let texts = subtree_texts(&session, NodeKey::from_str("kode/git_log/root"));
    let expected_heading = crate::workbench_app::i18n::tr_args(
        "git-log-refs-heading",
        &[("count", kode_core::i18n::ArgValue::Int(ref_count as i64))],
    );
    assert!(
        texts.iter().any(|t| t == &expected_heading),
        "expected '{expected_heading}' in refs header, got: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("feat(ui):") && t.ends_with('…')),
        "long commit subject must be truncated with an ellipsis"
    );
    assert!(
        texts.iter().any(|t| t == ".*") && texts.iter().any(|t| t == "Cc"),
        "single-row 28px filter bar must expose inline .* and Cc toggles"
    );

    // Ensure load_commit_details still loads full untruncated subject in the Details pane.
    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open repo failed: {e}"));
    let head_oid = session.controller.borrow().git_log().paginator.commits()[0]
        .oid
        .clone();
    let full =
        load_commit_details(&repo, &head_oid, 0).unwrap_or_else(|e| panic!("details failed: {e}"));
    assert!(full.subject.chars().count() > 46);
}

#[test]
fn toolbar_stage_hunk_and_revert_hunk_reload_clean_open_buffer_and_match_disk() {
    let temp = TempRepo::new("toolbar-reload");
    let base: String = (1..=24).map(|i| format!("let line_{i} = {i};\n")).collect();
    temp.write("src/two_hunks.rs", &base);
    temp.commit("initial two_hunks");
    let modified = base
        .replace("let line_2 = 2;\n", "let line_2 = 999; // HUNK1_MOD\n")
        .replace("let line_22 = 22;\n", "let line_22 = 888; // HUNK2_MOD\n");
    temp.write("src/two_hunks.rs", &modified);

    let mut session = new_session(&temp.dir);
    let open_path = temp.dir.join("src/two_hunks.rs");
    {
        let mut c = session.controller.borrow_mut();
        c.open_file("src/two_hunks.rs")
            .unwrap_or_else(|e| panic!("open tab failed: {e}"));
        c.git_log_mut()
            .open_diff_path("src/two_hunks.rs", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.sync_diff_active();
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("frame failed: {e}"));

    assert!(activate_key(
        &mut session,
        NodeKey::from_str("kode/diff/stage_hunk")
    ));
    let cached = temp.git(&["diff", "--cached", "--", "src/two_hunks.rs"]);
    assert!(cached.contains("HUNK1_MOD"));
    assert!(!cached.contains("HUNK2_MOD"));

    assert!(activate_key(
        &mut session,
        NodeKey::from_str("kode/diff/revert_hunk")
    ));
    let disk = std::fs::read_to_string(&open_path).unwrap_or_else(|e| panic!("read: {e}"));
    assert!(disk.contains("HUNK1_MOD"));
    assert!(!disk.contains("HUNK2_MOD"));
    let buf_text = session
        .controller
        .borrow()
        .active_document_snapshot()
        .map(|(text, _)| text)
        .unwrap_or_default();
    assert!(
        !buf_text.contains("HUNK2_MOD"),
        "clean open editor tab must reload reverted worktree hunk from disk"
    );
}
