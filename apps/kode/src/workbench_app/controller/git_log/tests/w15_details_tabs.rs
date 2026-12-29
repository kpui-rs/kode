// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 15 regression tests for Git Log right-pane `Details | Files (N)` tabs and `Tab` toggle.

use kode_core::WorkbenchSettings;
use kode_git::DiffCompareMode;
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, NodeKey, Px, SemanticRole, Size, WindowId};

use super::r2::activate_key;
use super::{TempRepo, subtree_texts};
use crate::fixture::{WorkbenchSession, create_workbench_runtime};
use crate::workbench_app::controller::GitDetailsTab;
use crate::workbench_app::input::routing::handle_platform_input;
use crate::workbench_app::messages::{G3Command, WorkbenchMsg};
use crate::workbench_app::shell_state::PanelId;

const VK_TAB: u32 = 0x09;

fn compact_session(temp: &TempRepo) -> WorkbenchSession<HeadlessHost> {
    create_workbench_runtime(
        &WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &temp.dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("compact runtime creation failed: {error}"))
}

fn slot_a11y(
    session: &WorkbenchSession<HeadlessHost>,
    key: NodeKey,
) -> Option<(SemanticRole, String)> {
    let scope = session.scopes.bottom;
    let slots = session.runtime.kernel().committed_scope_slots(scope)?;
    let idx = slots.iter().position(|slot| slot.key == key)?;
    session
        .runtime
        .kernel()
        .committed_a11y(scope, idx as u32)
        .map(|(role, name)| (role, name.to_owned()))
}

fn build_parent_with_two_children(temp: &TempRepo) {
    temp.write("src/lib.rs", "pub fn answer() -> i32 { 1 }\n");
    temp.commit("chore: initial commit");
    temp.write("src/lib.rs", "pub fn answer() -> i32 { 42 }\n");
    temp.commit("feat: return 42 from answer");
    temp.git(&["checkout", "-b", "branch-a"]);
    temp.write("a.txt", "alpha\n");
    temp.commit("feat: child branch a");
    temp.git(&["checkout", "main"]);
    temp.git(&["checkout", "-b", "branch-b"]);
    temp.write("b.txt", "beta\n");
    temp.commit("feat: child branch b");
    temp.git(&["checkout", "main"]);
}

fn assert_tab_key_toggles(session: &WorkbenchSession<HeadlessHost>) {
    let tab_event = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: VK_TAB,
        pressed: true,
        modifiers: 0,
    };
    let mut wb_state = crate::workbench_app::messages::WorkbenchState::new(
        session.controller.clone(),
        WindowId::INVALID,
    );
    wb_state.shell.bottom.open = true;
    wb_state.shell.bottom.active = PanelId::Git;
    wb_state.shell.panel_focus = Some(PanelId::Git);
    assert!(handle_platform_input(&mut wb_state, &tab_event));
    assert_eq!(session.controller.borrow().git_log().details_tab(), GitDetailsTab::Details);
    assert!(handle_platform_input(&mut wb_state, &tab_event));
    assert_eq!(session.controller.borrow().git_log().details_tab(), GitDetailsTab::Files);
}

#[test]
fn git_log_details_tabs_switch_to_files_and_open_commit_diff_at_1280x820() {
    let temp = TempRepo::new("w15-details-tabs");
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
        .unwrap_or_else(|| panic!("expected target commit with Children (2) in graph"));
    session
        .controller
        .borrow_mut()
        .git_log_mut()
        .select_commit(target_handle)
        .unwrap_or_else(|e| panic!("select target commit failed: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild failed: {e}"));

    let details_root = NodeKey::from_str("kode/git_log/root").child(7);
    let (details_tab_key, files_tab_key) = (details_root.child(1).child(10), details_root.child(1).child(11));
    assert_eq!(slot_a11y(&session, details_tab_key), Some((SemanticRole::Tab, "Details".to_owned())));
    assert_eq!(slot_a11y(&session, files_tab_key), Some((SemanticRole::Tab, "Files (1)".to_owned())));
    assert_eq!(session.controller.borrow().git_log().details_tab(), GitDetailsTab::Details);

    let bottom_slots = session.runtime.kernel().committed_scope_slots(session.scopes.bottom).unwrap_or(&[]);
    assert!(bottom_slots.iter().any(|s| s.key == details_root.child(3)));
    assert!(bottom_slots.iter().any(|s| s.key == details_root.child(5)));

    assert!(activate_key(&mut session, files_tab_key));
    assert_eq!(session.controller.borrow().git_log().details_tab(), GitDetailsTab::Files);
    let files_slots = session.runtime.kernel().committed_scope_slots(session.scopes.bottom).unwrap_or(&[]);
    assert!(
        !files_slots.iter().any(|s| s.key == details_root.child(3)),
        "Files tab must hide metadata so changed files sit right below the header"
    );
    assert!(files_slots.iter().any(|s| s.key == details_root.child(5)));
    let file_row_key = files_slots
        .iter()
        .enumerate()
        .find_map(|(idx, slot)| {
            let (role, name) = session.runtime.kernel().committed_a11y(session.scopes.bottom, idx as u32)?;
            (role == SemanticRole::Button && name == "src/lib.rs").then_some(slot.key)
        })
        .unwrap_or_else(|| panic!("expected SemanticRole::Button for src/lib.rs in Files tab"));
    assert!(subtree_texts(&session, details_root.child(5)).iter().any(|t| t.contains("1 file changed")));

    assert!(activate_key(&mut session, file_row_key));
    let mode = session.controller.borrow().git_log().diff_doc.as_ref().map(|d| d.mode().clone());
    assert!(matches!(mode, Some(DiffCompareMode::CommitVsParent { .. })), "got {mode:?}");
    assert_tab_key_toggles(&session);
}
