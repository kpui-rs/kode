// @author kongweiguang

//! B8 terminal-header and context-menu acceptance checks for the v7 shell.

use super::super::TempWorkspace;
use super::super::support::{key, new_session, slots, subtree, texts};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::PanelId;

#[test]
fn terminal_single_row_header_merges_tabs_close_and_drops_status_hint() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    session
        .controller
        .borrow_mut()
        .open_loopback_terminal()
        .unwrap_or_else(|error| panic!("loopback terminal one failed: {error}"));
    session
        .controller
        .borrow_mut()
        .open_loopback_terminal()
        .unwrap_or_else(|error| panic!("loopback terminal two failed: {error}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|error| panic!("Terminal open failed: {error}"));

    let header = key("kode/bottom").child(2);
    let header_texts = texts(&session, &subtree(&session, header));
    let terminal_lbl = crate::workbench_app::i18n::tr("common-panel-terminal");
    assert!(
        header_texts.iter().any(|text| text == &terminal_lbl),
        "terminal title missing from single header row: {header_texts:?}"
    );
    // Session tab labels must render inside the same header row as the title.
    let labels: Vec<String> = session
        .controller
        .borrow()
        .terminal_slot()
        .sessions_summary()
        .into_iter()
        .map(|(_, label, _)| label)
        .collect();
    assert!(!labels.is_empty(), "expected open loopback sessions");
    for label in &labels {
        assert!(
            header_texts.iter().any(|text| text == label),
            "session tab {label} missing from header row: {header_texts:?}"
        );
    }
    // The active tab exposes a close (×) affordance inside the merged header row.
    assert!(
        header_texts.iter().any(|text| text == "\u{00D7}"),
        "active tab close glyph missing from header row: {header_texts:?}"
    );

    // The permanent status bar is gone: its focus/exit hint never renders anywhere.
    let bottom_texts = texts(&session, &subtree(&session, key("kode/bottom")));
    for hint in [
        crate::workbench_app::i18n::tr("terminal-focused-hint"),
        crate::workbench_app::i18n::tr("terminal-exited-hint"),
    ] {
        assert!(
            !bottom_texts.iter().any(|text| text == &hint),
            "removed status-bar hint {hint} still rendered: {bottom_texts:?}"
        );
    }
}

#[test]
fn terminal_menu_card_absorbs_clicks_on_chrome() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    session
        .controller
        .borrow_mut()
        .open_loopback_terminal()
        .unwrap_or_else(|error| panic!("loopback terminal failed: {error}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|error| panic!("Terminal open failed: {error}"));
    {
        let mut controller = session.controller.borrow_mut();
        controller.terminal_slot_mut().set_menu_open(true);
    }
    session
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|error| panic!("menu refresh failed: {error}"));

    let card = key("kode/overlay/terminal_menu");
    let committed = slots(&session);
    let root = committed
        .iter()
        .find(|slot| slot.key == card)
        .unwrap_or_else(|| panic!("terminal menu card not emitted"));
    assert_ne!(
        root.binding,
        kpui::prelude::Slot::NONE_INDEX,
        "terminal menu card must bind a click absorber so clicks never fall through"
    );
}
