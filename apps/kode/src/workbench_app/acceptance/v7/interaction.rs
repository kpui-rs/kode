// @author kongweiguang

//! Real `WorkbenchMsg` and committed-button dispatch acceptance for the v7 shell.

use std::collections::BTreeSet;

use kode_buffer::ByteOffset;
use kpui::prelude::{CloseDecision, NodeKey, WindowId};

use super::TempWorkspace;
use super::support::{Session, activate_key, key, new_session, subtree, texts};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::PanelId;

mod terminal;

#[test]
fn stripe_clicks_switch_and_collapse_without_killing_terminal() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    session
        .controller
        .borrow_mut()
        .open_loopback_terminal()
        .unwrap_or_else(|error| panic!("loopback terminal failed: {error}"));
    let terminal = key("kode/panel").child(PanelId::Terminal.raw());
    assert!(
        activate_key(&mut session, terminal)
            .unwrap_or_else(|error| panic!("terminal stripe click failed: {error}"))
    );
    {
        let state = session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("state read failed: {error}"));
        assert!(state.0.shell.bottom.open);
        assert_eq!(state.0.shell.bottom.active, PanelId::Terminal);
    }
    assert!(session.controller.borrow().domain_summary().2);

    let project = key("kode/panel").child(PanelId::Project.raw());
    assert!(
        activate_key(&mut session, project)
            .unwrap_or_else(|error| panic!("project stripe click failed: {error}"))
    );
    // B4 three-state rule: the terminal is open but now unfocused, so the first click focuses it
    // (it must stay open and keep its live domain) instead of collapsing immediately.
    assert!(
        activate_key(&mut session, terminal)
            .unwrap_or_else(|error| panic!("terminal focus click failed: {error}"))
    );
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("state read failed: {error}"))
            .0
            .shell
            .bottom
            .open
    );
    // The now-focused terminal collapses on the second click.
    assert!(
        activate_key(&mut session, terminal)
            .unwrap_or_else(|error| panic!("terminal collapse click failed: {error}"))
    );
    assert!(
        !session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("state read failed: {error}"))
            .0
            .shell
            .bottom
            .open
    );
    assert!(session.controller.borrow().domain_summary().2);
}

#[test]
fn explorer_click_opens_real_file_and_welcome_never_shadows_main() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    let row_key = session
        .controller
        .borrow_mut()
        .view()
        .explorer_rows
        .iter()
        .find(|row| row.path == "README.md")
        .map(|row| row.key)
        .unwrap_or_else(|| panic!("README Explorer row missing"));
    assert!(
        activate_key(&mut session, NodeKey::from_row(row_key))
            .unwrap_or_else(|error| panic!("Explorer file click failed: {error}"))
    );
    let view = session.controller.borrow_mut().view();
    assert_eq!(view.active_path, "README.md");
    let labels: BTreeSet<&str> = view.tabs.iter().map(|tab| tab.label.as_str()).collect();
    assert_eq!(labels.len(), view.tabs.len());
    assert!(labels.contains("main.rs"));
    assert!(labels.contains("Welcome"));
    assert!(labels.contains("README.md"));
    assert_ne!(view.active_path, "Welcome");
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Single end-to-end Explorer click semantics test with settle loops"
)]
fn explorer_directory_body_and_chevron_have_distinct_committed_actions() {
    use kpui::prelude::{SemanticExpandState, SemanticRole};
    let workspace = TempWorkspace::new().unwrap_or_else(|error| panic!("{error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let mut controller = session.controller.borrow_mut();
        controller.poll_explorer();
        if !controller.explorer_has_pending() || std::time::Instant::now() >= deadline {
            break;
        }
        drop(controller);
        std::thread::yield_now();
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("{error}"));
    let row = session
        .controller
        .borrow()
        .explorer_projected_rows("")
        .into_iter()
        .find(|row| row.path == "src")
        .unwrap_or_else(|| panic!("missing src"));
    let node = NodeKey::from_row(row.key);
    let (scope, index, _) = session
        .find_slot_across_scopes(node)
        .unwrap_or_else(|| panic!("missing row slot"));
    let (role, _, _, expand) = session
        .runtime
        .kernel()
        .committed_a11y_meta(scope, index as u32)
        .unwrap_or_else(|| panic!("missing tree item semantics"));
    assert_eq!(role, SemanticRole::TreeItem);
    assert_eq!(
        expand,
        if row.expanded {
            SemanticExpandState::Expanded
        } else {
            SemanticExpandState::Collapsed
        }
    );
    assert!(activate_key(&mut session, node).unwrap_or_else(|error| panic!("{error}")));
    let selected = session
        .controller
        .borrow()
        .explorer_projected_rows("")
        .into_iter()
        .find(|item| item.path == "src")
        .unwrap_or_else(|| panic!("missing src"));
    assert!(selected.selected);
    // Winc-style single click on the row body toggles the folder immediately.
    assert_ne!(selected.expanded, row.expanded);
    drop(selected);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let mut controller = session.controller.borrow_mut();
        controller.poll_explorer();
        if !controller.explorer_has_pending() || std::time::Instant::now() >= deadline {
            break;
        }
        drop(controller);
        std::thread::yield_now();
    }
    // Winc-style whole-row toggle: chevron slot is purely visual with no separate click target.
    assert!(
        !activate_key(&mut session, node.child(2)).unwrap_or_else(|error| panic!("{error}")),
        "folder chevron must not own a standalone click action"
    );
    // Clicking the row body again after the double-click window toggles back cleanly.
    std::thread::sleep(std::time::Duration::from_millis(420));
    assert!(activate_key(&mut session, node).unwrap_or_else(|error| panic!("{error}")));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let mut controller = session.controller.borrow_mut();
        controller.poll_explorer();
        if !controller.explorer_has_pending() || std::time::Instant::now() >= deadline {
            break;
        }
        drop(controller);
        std::thread::yield_now();
    }
    let toggled = session
        .controller
        .borrow()
        .explorer_projected_rows("")
        .into_iter()
        .find(|item| item.path == "src")
        .unwrap_or_else(|| panic!("missing src"));
    assert_eq!(toggled.expanded, row.expanded);
}

#[test]
fn tab_close_button_closes_the_real_registry_view() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    let view_id = session
        .controller
        .borrow()
        .document_registry()
        .active_view()
        .unwrap_or_else(|| panic!("active view missing"));
    let close = key("kode/editor/tabbar")
        .child(1)
        .child(view_id.raw())
        .child(5);
    assert!(
        activate_key(&mut session, close)
            .unwrap_or_else(|error| panic!("tab close click failed: {error}"))
    );
    assert!(
        session
            .controller
            .borrow()
            .document_registry()
            .view(view_id)
            .is_none()
    );
}

#[test]
fn settings_overlay_lists_six_idea_categories() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 960.0, 600.0);
    assert!(
        activate_key(&mut session, key("kode/topbar/settings"))
            .unwrap_or_else(|error| panic!("settings click failed: {error}"))
    );
    let card = subtree(&session, key("kode/settings/card"));
    let labels = texts(&session, &card);
    for key_name in crate::workbench_app::emit::overlays::settings::schema::CATEGORY_KEYS {
        let category = crate::workbench_app::i18n::tr(key_name);
        assert!(
            labels.iter().any(|text| text == &category),
            "missing {category}"
        );
    }
}

#[test]
fn bottom_headers_never_share_cross_tool_tabs() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
        .unwrap_or_else(|error| panic!("Git open failed: {error}"));
    let git = texts(&session, &subtree(&session, key("kode/bottom").child(2)));
    assert!(git.iter().any(|text| text == "Git"));
    let log_lbl = crate::workbench_app::i18n::tr("terminal-bottom-log");
    let console_lbl = crate::workbench_app::i18n::tr("terminal-bottom-console");
    assert!(git.iter().any(|text| text == &log_lbl));
    assert!(git.iter().any(|text| text == &console_lbl));
    for forbidden in ["Terminal", "Problems", "Output", "终端", "问题", "输出"] {
        assert!(
            !git.iter().any(|text| text == forbidden),
            "shared {forbidden}"
        );
    }

    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|error| panic!("Terminal open failed: {error}"));
    let terminal = texts(&session, &subtree(&session, key("kode/bottom").child(2)));
    let terminal_lbl = crate::workbench_app::i18n::tr("common-panel-terminal");
    assert!(terminal.iter().any(|text| text == &terminal_lbl));
    assert!(
        !terminal
            .iter()
            .any(|text| text == &log_lbl || text == &console_lbl)
    );

    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Problems))
        .unwrap_or_else(|error| panic!("Problems open failed: {error}"));
    let problems = texts(&session, &subtree(&session, key("kode/bottom").child(2)));
    let problems_lbl = crate::workbench_app::i18n::tr("common-panel-problems");
    let current_file_lbl = crate::workbench_app::i18n::tr("terminal-bottom-current-file");
    let project_lbl = crate::workbench_app::i18n::tr("terminal-bottom-project");
    assert!(problems.iter().any(|text| text == &problems_lbl));
    assert!(problems.iter().any(|text| text == &current_file_lbl));
    assert!(problems.iter().any(|text| text == &project_lbl));

    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Output))
        .unwrap_or_else(|error| panic!("Output open failed: {error}"));
    let output = texts(&session, &subtree(&session, key("kode/bottom").child(2)));
    let output_lbl = crate::workbench_app::i18n::tr("common-panel-output");
    assert!(output.iter().any(|text| text == &output_lbl));
}

#[test]
fn close_veto_emits_four_categories_and_cancel_preserves_domains() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    let offset = session
        .controller
        .borrow()
        .active_buffer()
        .map(kode_buffer::TextBuffer::len)
        .unwrap_or_else(|| panic!("active buffer missing"));
    session
        .controller
        .borrow_mut()
        .edit_active(
            ByteOffset(offset),
            ByteOffset(offset),
            "\n// dirty close fixture\n",
        )
        .unwrap_or_else(|error| panic!("dirty edit failed: {error}"));
    session
        .controller
        .borrow_mut()
        .open_loopback_terminal()
        .unwrap_or_else(|error| panic!("terminal open failed: {error}"));
    let decision = session
        .runtime
        .negotiate_close(WindowId::INVALID)
        .unwrap_or_else(|error| panic!("close negotiation failed: {error}"));
    assert_eq!(decision, CloseDecision::Veto);
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("close overlay frame failed: {error}"));
    let dialog = texts(&session, &subtree(&session, key("kode/close/dialog")));
    for key in [
        "common-close-cat-dirty-docs",
        "common-close-cat-pending-saves",
        "common-close-cat-active-terminals",
        "common-close-cat-pending-wal",
    ] {
        let category = crate::workbench_app::i18n::tr(key);
        assert!(dialog.iter().any(|text| text.contains(&category)));
    }
    let save_label = crate::workbench_app::i18n::tr("common-close-save");
    let dont_save_label = crate::workbench_app::i18n::tr("common-close-dont-save");
    let cancel_label = crate::workbench_app::i18n::tr("common-cancel");
    assert!(dialog.iter().any(|text| text == &save_label));
    assert!(dialog.iter().any(|text| text == &dont_save_label));
    assert!(dialog.iter().any(|text| text == &cancel_label));
    assert!(session.controller.borrow().domain_summary().2);

    assert!(
        activate_key(&mut session, key("kode/close/dialog").child(32))
            .unwrap_or_else(|error| panic!("close cancel failed: {error}"))
    );
    assert!(session.controller.borrow().pending_close_report().is_none());
    assert!(session.controller.borrow().domain_summary().2);
}

#[test]
fn save_and_approve_saves_all_dirty_file_backed_documents() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    append_dirty(&mut session, "README.md");
    append_dirty(&mut session, "src/main.rs");
    let decision = session
        .runtime
        .negotiate_close(WindowId::INVALID)
        .unwrap_or_else(|error| panic!("close negotiation failed: {error}"));
    assert_eq!(decision, CloseDecision::Veto);
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("close overlay frame failed: {error}"));

    assert!(
        activate_key(&mut session, key("kode/close/dialog").child(31))
            .unwrap_or_else(|error| panic!("save-and-approve click failed: {error}"))
    );
    {
        let controller = session.controller.borrow();
        let registry = controller.document_registry();
        let main = registry
            .documents()
            .find(|document| document.display_path() == "src/main.rs")
            .unwrap_or_else(|| panic!("main document missing"));
        let readme = registry
            .documents()
            .find(|document| document.display_path() == "README.md")
            .unwrap_or_else(|| panic!("README document missing"));
        assert!(!main.buffer().is_dirty());
        assert!(!readme.buffer().is_dirty());
        assert!(controller.pending_close_report().is_none());
    }
}

/// Appends one real dirty edit through the active document's production entry point.
fn append_dirty(session: &mut Session, path: &str) {
    let mut controller = session.controller.borrow_mut();
    controller
        .open_file(path)
        .unwrap_or_else(|error| panic!("dirty fixture open failed: {error}"));
    let offset = controller
        .active_buffer()
        .map(kode_buffer::TextBuffer::len)
        .unwrap_or_else(|| panic!("active buffer missing"));
    controller
        .edit_active(
            ByteOffset(offset),
            ByteOffset(offset),
            "\n// dirty close fixture\n",
        )
        .unwrap_or_else(|error| panic!("dirty edit failed: {error}"));
}
