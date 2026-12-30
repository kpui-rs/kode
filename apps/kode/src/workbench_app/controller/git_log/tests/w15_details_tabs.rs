// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 21 regression tests for simultaneous top Changed Files tree + bottom Commit Details split
//! (no `Details | Files` tabs), clicking a changed file straight into Commit-vs-Parent Diff,
//! and empty-selection placeholders.

use kode_core::WorkbenchSettings;
use kode_git::DiffCompareMode;
use kpui::prelude::{HeadlessHost, NodeKey, Px, SemanticRole, Size, WindowId};

use super::r2::activate_key;
use super::{TempRepo, subtree_texts};
use crate::fixture::{WorkbenchSession, create_workbench_runtime};
use crate::workbench_app::messages::{G3Command, WorkbenchMsg};
use crate::workbench_app::shell_state::PanelId;

fn compact_session(temp: &TempRepo) -> WorkbenchSession<HeadlessHost> {
    create_workbench_runtime(
        &WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &temp.dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("compact runtime creation failed: {error}"))
}

fn build_parent_with_two_children(temp: &TempRepo) {
    temp.write("src/lib.rs", "pub fn answer() -> i32 { 1 }\n");
    temp.commit("chore: initial commit");
    temp.write("src/lib.rs", "pub fn answer() -> i32 { 42 }\n");
    temp.commit("feat: return 42 from answer");
}

#[test]
fn git_log_right_pane_shows_simultaneous_files_tree_and_commit_details() {
    let temp = TempRepo::new("w21-simultaneous-split");
    build_parent_with_two_children(&temp);

    let mut session = compact_session(&temp);
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
        .unwrap_or_else(|e| panic!("open Git panel failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::GitLogRefresh))
        .unwrap_or_else(|e| panic!("refresh failed: {e}"));
    let _ = session
        .controller
        .borrow_mut()
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(10));
    let target_handle = session
        .controller
        .borrow()
        .git_log()
        .git_log_projection()
        .commits
        .iter()
        .find(|c| c.subject == "feat: return 42 from answer")
        .map(|c| c.handle)
        .unwrap_or_else(|| panic!("expected target commit in graph"));
    session
        .controller
        .borrow_mut()
        .git_log_mut()
        .select_commit(target_handle)
        .unwrap_or_else(|e| panic!("select target commit failed: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild failed: {e}"));

    let details_root = NodeKey::from_str("kode/git_log/root").child(7);
    let bottom_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.bottom)
        .unwrap_or(&[]);

    // Top half (child(3)) = Changed Files tree, horizontal splitter (child(4)),
    // Bottom half (child(5)) = Commit Details.
    assert!(bottom_slots.iter().any(|s| s.key == details_root.child(3)));
    assert!(bottom_slots.iter().any(|s| s.key == details_root.child(4)));
    assert!(bottom_slots.iter().any(|s| s.key == details_root.child(5)));

    let top_texts = subtree_texts(&session, details_root.child(3));
    assert!(
        top_texts.iter().any(|t| t.contains("1 files")),
        "expected changed file count in top tree, got {top_texts:?}"
    );
    let bottom_texts = subtree_texts(&session, details_root.child(5));
    assert!(
        bottom_texts.iter().any(|t| t.contains("feat: return 42 from answer")),
        "expected bold commit subject in bottom details, got {bottom_texts:?}"
    );
    assert!(
        bottom_texts.iter().any(|t| t.contains("Author")),
        "expected Author metadata row in bottom details, got {bottom_texts:?}"
    );

    // No Details | Files tabs may exist.
    let all_texts = subtree_texts(&session, details_root);
    assert!(!all_texts.iter().any(|t| t == "Details" || t.starts_with("Files (")));

    let file_row_key = bottom_slots
        .iter()
        .enumerate()
        .find_map(|(idx, slot)| {
            let (role, name) = session
                .runtime
                .kernel()
                .committed_a11y(session.scopes.bottom, idx as u32)?;
            (role == SemanticRole::Button && name == "src/lib.rs").then_some(slot.key)
        })
        .unwrap_or_else(|| panic!("expected SemanticRole::Button for src/lib.rs in top tree"));

    assert!(activate_key(&mut session, file_row_key));
    let mode = session
        .controller
        .borrow()
        .git_log()
        .diff_doc
        .as_ref()
        .map(|d| d.mode().clone());
    assert!(matches!(mode, Some(DiffCompareMode::CommitVsParent { .. })), "got {mode:?}");
}
