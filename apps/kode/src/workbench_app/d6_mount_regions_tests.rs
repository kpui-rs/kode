// @author kongweiguang
#![deny(unsafe_code)]

//! D6 end-to-end verification: eight mounted scopes, exact emit isolation, and boundary cases.

#[path = "d6_mount_regions_harness.rs"]
mod harness;

use std::time::{Duration, Instant};

use kode_terminal::driver::TerminalTransport;
use kpui::platform::{PlatformEvent, PointerButton};
use kpui::prelude::{Point, Px, WindowId};

use self::harness::{
    Scratch, controller_has_marker, dispatch_and_count, open_loopback_terminal, run_settled_events,
};
use crate::workbench_app::input::splitters::SplitterId;
use crate::workbench_app::messages::{WindowAction, WorkbenchMsg, chrome_layout::W10Msg};
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::shell_state::{ActiveInput, DockArea, PanelId, PopupKind};
use crate::workbench_app::theme::UiTheme;

#[test]
fn eight_scopes_mounted_in_forest_with_non_zero_bounds() {
    let scratch = Scratch::new("forest-bounds");
    let (_, _, bounds) = run_settled_events(
        &scratch,
        true,
        |rt, _| {
            rt.dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
                .unwrap_or_else(|e| panic!("toggle term: {e}"));
        },
        vec![],
    );
    let find = |k: &str| bounds.iter().find(|(n, _)| *n == k).and_then(|(_, r)| *r);
    for key in [
        "kode/topbar",
        "kode/dock/left",
        "kode/editor/surface",
        "kode/bottom",
        "kode/statusbar",
    ] {
        let r = find(key).unwrap_or_else(|| panic!("{key} must have committed bounds"));
        assert!(r.size.width.0 > 0.0 && r.size.height.0 > 0.0, "{key}: {r:?}");
        assert!(r.origin.x.0 >= 0.0 && r.origin.y.0 >= 0.0, "{key}: {r:?}");
        assert!(
            r.origin.x.0 + r.size.width.0 <= 1280.5 && r.origin.y.0 + r.size.height.0 <= 820.5,
            "{key}: {r:?}"
        );
    }
    let y = |k: &str| find(k).unwrap_or_else(|| panic!("{k}")).origin.y.0;
    let x = |k: &str| find(k).unwrap_or_else(|| panic!("{k}")).origin.x.0;
    assert!(y("kode/topbar") < y("kode/editor/surface"));
    assert!(x("kode/dock/left") < x("kode/editor/surface"));
    assert!(y("kode/editor/surface") < y("kode/bottom"));
    assert!(y("kode/bottom") < y("kode/statusbar"));
}

#[test]
fn message_impact_matrix_emits_exact_regions() {
    let scratch = Scratch::new("impact-matrix");
    scratch.init_git();
    let mut session = scratch.session();

    let noop = dispatch_and_count(&mut session, WorkbenchMsg::Noop);
    assert_eq!(noop.total(), 0, "Noop must emit 0 regions, got {noop:?}");

    let jump = dispatch_and_count(&mut session, WorkbenchMsg::JumpToLine(3));
    assert!(jump.editor >= 1 && jump.status >= 1, "jump={jump:?}");
    assert_eq!(
        jump.root + jump.topbar + jump.left + jump.bottom + jump.right + jump.overlay,
        0
    );

    let dir_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern("src");
    let toggle_dir = dispatch_and_count(&mut session, WorkbenchMsg::ToggleDir(dir_id));
    assert!(toggle_dir.left >= 1, "toggle_dir={toggle_dir:?}");
    assert_eq!(
        toggle_dir.editor
            + toggle_dir.bottom
            + toggle_dir.topbar
            + toggle_dir.status
            + toggle_dir.overlay,
        0
    );

    let theme = dispatch_and_count(&mut session, WorkbenchMsg::SetTheme(UiTheme::Light));
    assert!(
        theme.root >= 1
            && theme.topbar >= 1
            && theme.left >= 1
            && theme.editor >= 1
            && theme.bottom >= 1
            && theme.right >= 1
            && theme.status >= 1
            && theme.overlay >= 1,
        "{theme:?}"
    );
    let font = dispatch_and_count(&mut session, WorkbenchMsg::SettingsFontSizeInc);
    assert!(
        font.root >= 1
            && font.topbar >= 1
            && font.left >= 1
            && font.editor >= 1
            && font.bottom >= 1
            && font.right >= 1
            && font.status >= 1
            && font.overlay >= 1,
        "{font:?}"
    );
    assert!(RegionMask::NONE.to_invalidation().is_empty());
}

#[test]
fn message_impact_matrix_covers_overlay_git_terminal_and_panel_moves() {
    let _locale_guard = crate::workbench_app::i18n::test_locale_guard();
    let scratch = Scratch::new("impact-matrix-extra");
    scratch.init_git();
    let mut session = scratch.session();
    let popup_open =
        dispatch_and_count(&mut session, WorkbenchMsg::TogglePopup(PopupKind::Branch));
    assert!(popup_open.overlay >= 1, "popup_open={popup_open:?}");
    assert_eq!(popup_open.editor + popup_open.left + popup_open.bottom + popup_open.status, 0);
    let popup_close = dispatch_and_count(&mut session, WorkbenchMsg::CloseOverlays);
    assert!(popup_close.overlay >= 1 && popup_close.editor + popup_close.left == 0);
    let commit_refresh = dispatch_and_count(&mut session, WorkbenchMsg::CommitRefresh);
    assert!(
        commit_refresh.topbar >= 1 && commit_refresh.left >= 1 && commit_refresh.editor >= 1,
        "commit_refresh={commit_refresh:?}"
    );
    assert_eq!(commit_refresh.bottom, 0, "commit_refresh={commit_refresh:?}");
    open_loopback_terminal(&mut session);
    let term_switch = dispatch_and_count(&mut session, WorkbenchMsg::SwitchTerminalSession(1));
    assert!(term_switch.bottom >= 1, "term_switch={term_switch:?}");
    assert_eq!(term_switch.editor + term_switch.left + term_switch.topbar + term_switch.status + term_switch.overlay, 0);
    let toggle_left = dispatch_and_count(&mut session, WorkbenchMsg::ToggleLeftPanel(PanelId::Project));
    assert!(toggle_left.root >= 1 && toggle_left.left >= 1, "toggle_left={toggle_left:?}");
    let move_search = dispatch_and_count(&mut session, WorkbenchMsg::MovePanel(PanelId::Search, DockArea::Bottom));
    assert!(move_search.root >= 1, "move_search={move_search:?}");
}

#[test]
fn terminal_50k_lines_never_emits_editor_or_unrelated_regions() {
    let scratch = Scratch::new("term-50k");
    let batch = (0..250)
        .map(|i| format!("term-line-{i:05}\r\n"))
        .collect::<String>();
    let wakes = vec![PlatformEvent::WakeRequested; 200];
    let (counts, _, _) = run_settled_events(
        &scratch,
        false,
        |rt, controller| {
            {
                let mut wb = controller.borrow_mut();
                let _ = wb
                    .terminal_slot_mut()
                    .open(TerminalTransport::LoopbackForTests)
                    .unwrap_or_else(|e| panic!("open loopback: {e}"));
                wb.terminal_slot_mut().resize_active(80, 14);
            }
            rt.dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
                .unwrap_or_else(|e| panic!("toggle term: {e}"));
            let mut total_lines = 0usize;
            while total_lines < 50_000 {
                let mut wb = controller.borrow_mut();
                match wb.terminal_slot().write_active_bytes(batch.as_bytes()) {
                    Ok(()) => total_lines += 250,
                    Err(_) => {
                        let _ = wb.terminal_slot_mut().poll_deltas();
                        drop(wb);
                        std::thread::sleep(Duration::from_millis(2));
                    }
                }
            }
        },
        wakes,
    );
    assert_eq!(counts.editor, 0, "editor must emit 0 times: {counts:?}");
    assert_eq!(counts.topbar, 0, "topbar must emit 0 times: {counts:?}");
    assert_eq!(counts.right, 0, "right must emit 0 times: {counts:?}");
    assert_eq!(counts.status, 0, "status must emit 0 times: {counts:?}");
    assert_eq!(counts.overlay, 0, "overlay must emit 0 times: {counts:?}");
}

#[test]
fn editor_typing_emits_only_editor_and_status() {
    let scratch = Scratch::new("typing-isolation");
    let (counts, _, _) = run_settled_events(
        &scratch,
        false,
        |_, _| {},
        vec![PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "a".to_owned(),
            from_ime: false,
        }],
    );
    assert!(counts.editor >= 1 && counts.status >= 1, "typing={counts:?}");
    assert_eq!(
        counts.left + counts.bottom + counts.topbar + counts.overlay,
        0,
        "typing={counts:?}"
    );
}

#[test]
fn splitter_drag_emits_only_root_with_zero_child_emits() {
    let scratch = Scratch::new("splitter-isolation");
    for id in [
        SplitterId::LeftDock,
        SplitterId::RightDock,
        SplitterId::BottomDrawer,
    ] {
        let (counts, _, _) = run_settled_events(
            &scratch,
            false,
            |rt, _| {
                rt.dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
                    .unwrap_or_else(|e| panic!("{e}"));
                rt.dispatch_message(WorkbenchMsg::ToggleRightPanel(PanelId::Outline))
                    .unwrap_or_else(|e| panic!("{e}"));
                rt.dispatch_message(WorkbenchMsg::W10(W10Msg::SplitterPointerDown(id.raw())))
                    .unwrap_or_else(|e| panic!("{e}"));
            },
            vec![
                PlatformEvent::PointerMoved {
                    window: WindowId::INVALID,
                    position: Point::new(Px(360.0), Px(560.0)),
                },
                PlatformEvent::PointerButton {
                    window: WindowId::INVALID,
                    button: PointerButton::Primary,
                    pressed: false,
                    position: Point::new(Px(360.0), Px(560.0)),
                },
            ],
        );
        assert_eq!(
            counts.topbar
                + counts.left
                + counts.editor
                + counts.bottom
                + counts.right
                + counts.status
                + counts.overlay,
            0,
            "splitter {id:?} must not emit any child region: {counts:?}"
        );
    }
}

#[test]
fn hidden_terminal_zero_emits_and_retains_output_on_reopen() {
    let scratch = Scratch::new("hidden-term");
    let wakes = vec![PlatformEvent::WakeRequested; 10];
    let (counts, controller, _) = run_settled_events(
        &scratch,
        false,
        |rt, controller| {
            {
                let mut wb = controller.borrow_mut();
                let _ = wb
                    .terminal_slot_mut()
                    .open(TerminalTransport::LoopbackForTests)
                    .unwrap_or_else(|e| panic!("open loopback: {e}"));
                wb.terminal_slot_mut().resize_active(80, 14);
            }
            rt.dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
                .unwrap_or_else(|e| panic!("{e}"));
            rt.dispatch_message(WorkbenchMsg::ToggleBottomDock)
                .unwrap_or_else(|e| panic!("{e}"));
            controller
                .borrow()
                .terminal_slot()
                .write_active_bytes(b"hidden-marker-line\r\n")
                .unwrap_or_else(|e| panic!("write hidden: {e}"));
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline && !controller_has_marker(controller, "hidden-marker-line")
            {
                std::thread::sleep(Duration::from_millis(5));
            }
        },
        wakes,
    );
    assert_eq!(counts.bottom, 0, "hidden bottom must emit 0 times: {counts:?}");
    assert_eq!(counts.editor, 0, "editor must stay clean: {counts:?}");
    assert!(controller_has_marker(&controller, "hidden-marker-line"));
}

#[test]
fn boundary_cases_focus_hygiene_tabs_split_and_close_veto() {
    let scratch = Scratch::new("boundaries");
    let mut session = scratch.session();
    open_loopback_terminal(&mut session);

    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .active_input,
        ActiveInput::Terminal
    );
    let _ = dispatch_and_count(&mut session, WorkbenchMsg::ToggleBottomDock);
    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .active_input,
        ActiveInput::Editor
    );

    let to_git = dispatch_and_count(&mut session, WorkbenchMsg::ToggleBottomPanel(PanelId::Git));
    assert!(to_git.bottom >= 1 && to_git.editor == 0, "to_git={to_git:?}");
    let to_prob =
        dispatch_and_count(&mut session, WorkbenchMsg::ToggleBottomPanel(PanelId::Problems));
    assert!(
        to_prob.bottom >= 1 && to_prob.editor == 0,
        "to_prob={to_prob:?}"
    );

    let split = dispatch_and_count(&mut session, WorkbenchMsg::SplitEditor);
    assert!(
        split.editor >= 1 && split.left == 0 && split.bottom == 0,
        "split={split:?}"
    );

    session
        .controller
        .borrow_mut()
        .insert_text_at_cursor("x")
        .unwrap_or_else(|e| panic!("{e}"));
    let veto = dispatch_and_count(
        &mut session,
        WorkbenchMsg::WindowAction(WindowAction::Close),
    );
    assert!(veto.overlay >= 1, "close veto must emit overlay: {veto:?}");
    let _ = dispatch_and_count(&mut session, WorkbenchMsg::CloseVetoCancel);
}
