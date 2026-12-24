// @author kongweiguang

//! Dynamic drawer and small-viewport acceptance through real runtime frames.

use super::TempWorkspace;
use super::support::{activate_key, key, new_session, slots, subtree, texts};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::{DockState, DrawerMode, PanelId, drawer_mode};

#[test]
fn drawer_switches_to_full_body_below_512_and_split_at_normal_sizes() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    for (width, height, expected, returns, has_editor) in [
        (960.0, 480.0, DrawerMode::FullBody, true, false),
        (960.0, 600.0, DrawerMode::Split, false, true),
        (1440.0, 900.0, DrawerMode::Split, false, true),
    ] {
        let mut session = new_session(&workspace, width, height);
        session
            .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
            .unwrap_or_else(|error| panic!("bottom open failed: {error}"));
        let actual = session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("state read failed: {error}"))
            .0
            .shell
            .drawer_mode(height);
        assert_eq!(actual, expected, "viewport {width}x{height}");
        let all_text = texts(&session, &slots(&session));
        assert_eq!(
            all_text.iter().any(|text| text == "返回编辑器"),
            returns,
            "return button at {width}x{height}"
        );
        assert_eq!(
            !subtree(&session, key("kode/editor/card")).is_empty(),
            has_editor,
            "editor presence at {width}x{height}"
        );
    }
}

#[test]
fn exact_threshold_boundaries_are_not_off_by_one() {
    let open = DockState {
        open: true,
        active: PanelId::Git,
    };
    assert_eq!(drawer_mode(511.0, open, false), DrawerMode::FullBody);
    assert_eq!(drawer_mode(512.0, open, false), DrawerMode::Split);
    assert_eq!(drawer_mode(545.0, open, true), DrawerMode::FullBody);
    assert_eq!(drawer_mode(546.0, open, true), DrawerMode::Split);
}

#[test]
fn settings_card_clamps_gracefully_at_480_by_360() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 480.0, 360.0);
    assert!(
        activate_key(&mut session, key("kode/topbar/settings"))
            .unwrap_or_else(|error| panic!("small settings click failed: {error}"))
    );
    let card = subtree(&session, key("kode/settings/card"));
    assert!(!card.is_empty());
    assert!(texts(&session, &card).iter().any(|text| text == "外观"));
    assert!(session.runtime.frame_plan().viewport().width.0 > 0);
    assert!(session.runtime.frame_plan().viewport().height.0 > 0);
}
