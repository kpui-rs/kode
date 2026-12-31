// @author kongweiguang
#![deny(unsafe_code)]

//! Unit and integration tests for the clickable gutter quick-fix lightbulb and anchored popover.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::platform::PlatformEvent;
use kpui::prelude::{
    CursorIcon, HeadlessHost, NodeKey, Point, Px, Rect, SemanticRole, Size, WindowId,
};

use super::GUTTER_LIGHTBULB_KEY;
use crate::theme::KodeThemeId;
use crate::workbench_app::emit::editor::guides::gutter_width_px;
use crate::workbench_app::emit::overlays::context_menu::{
    clamp_menu_placement, status_bar_safe_viewport,
};
use crate::workbench_app::emit::overlays::lsp_popups::extra::{
    POPUP_WINDOW_MARGIN_PX, code_actions_popup_height,
};
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::lsp::sync::json_diag::quick_fix::TITLE_REMOVE_TRAILING_COMMA;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::git_log_lsp::W9Msg;
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::{ActiveInput, SettingsState};
use crate::workbench_app::theme::{UiTheme, theme_colors_for_preset};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn setup_json_session(
    tag: &str,
    filename: &str,
    content: &str,
) -> (PathBuf, crate::fixture::WorkbenchSession<HeadlessHost>) {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "kode-w52-lightbulb-{tag}-{}-{id}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let root = std::fs::canonicalize(&dir).unwrap_or(dir);
    std::fs::write(root.join(filename), content).unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let file_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern(filename);
    session
        .dispatch_message(WorkbenchMsg::OpenFile(file_id))
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::FocusEditor)
        .unwrap_or_else(|e| panic!("focus failed: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("initial rebuild failed: {e}"));
    (root, session)
}

fn wcag_contrast_ratio(a: kpui::types::Color, b: kpui::types::Color) -> f32 {
    let lum = |c: kpui::types::Color| {
        let [r, g, bl, _] = c.to_rgba8_premul();
        let ch = |v: u8| {
            let s = f32::from(v) / 255.0;
            if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(bl)
    };
    let (l1, l2) = (lum(a), lum(b));
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn find_slot(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    scope: kpui::types::ScopeId,
    key: NodeKey,
) -> Option<(u32, &kpui::kernel::Slot)> {
    session
        .runtime
        .kernel()
        .committed_scope_slots(scope)
        .and_then(|slots| {
            slots
                .iter()
                .enumerate()
                .find(|(_, s)| s.key == key)
                .map(|(i, s)| (i as u32, s))
        })
}

fn move_caret_to_line(session: &mut crate::fixture::WorkbenchSession<HeadlessHost>, line: u64) {
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let start = st
            .0
            .controller
            .borrow()
            .line_byte_range_for_view(line)
            .map_or(0, |(s, _)| s);
        st.0.controller.borrow_mut().set_active_cursor_offset(start);
        assert_eq!(st.0.controller.borrow().cursor_line_1based() as u64, line);
    }
    session
        .dispatch_message(WorkbenchMsg::FocusEditor)
        .unwrap_or_else(|e| panic!("focus: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild: {e}"));
}

#[test]
fn lightbulb_emits_only_on_caret_line_with_quick_fix_and_zero_gutter_shift() {
    let broken = "{\n  \"name\": \"kode\",\n}\n";
    let (root, mut session) = setup_json_session("emit-gate", "bad.json", broken);
    let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(13.0).cell_width_px();
    let expected_gutter_w = gutter_width_px(4, cell_w);
    let lines_key = NodeKey::from_str("kode/editor/surface").child(10);

    // Line 1 is clean: no lightbulb must be emitted.
    move_caret_to_line(&mut session, 1);
    assert!(
        find_slot(&session, session.scopes.editor, GUTTER_LIGHTBULB_KEY).is_none(),
        "lightbulb must not appear on clean line 1"
    );
    let clean_gutter_style = find_slot(
        &session,
        session.scopes.editor,
        kode_editor::visual_row_node_key(lines_key, 1, 0).child(1),
    )
    .map(|(_, s)| s.style)
    .unwrap_or_else(|| panic!("expected clean gutter slot on line 1"));
    assert!(expected_gutter_w > 45.0);

    // Line 2 has a trailing comma quick fix: lightbulb must appear with Pointer cursor and Button role.
    move_caret_to_line(&mut session, 2);
    let (bulb_idx, bulb) = find_slot(&session, session.scopes.editor, GUTTER_LIGHTBULB_KEY)
        .unwrap_or_else(|| panic!("expected lightbulb slot on fixable caret line 2"));
    assert_eq!(
        session
            .runtime
            .kernel()
            .committed_a11y(session.scopes.editor, bulb_idx)
            .map(|(r, _)| r),
        Some(SemanticRole::Button)
    );
    assert_ne!(
        bulb.binding,
        kpui::kernel::Slot::NONE_INDEX,
        "lightbulb must be clickable"
    );
    let bulb_style = session
        .runtime
        .style_table()
        .get(bulb.style)
        .unwrap_or_else(|e| panic!("style missing: {e}"));
    assert_eq!(bulb_style.cursor(), Some(CursorIcon::Pointer));
    let (_, fixable_gutter) = find_slot(
        &session,
        session.scopes.editor,
        kode_editor::visual_row_node_key(lines_key, 2, 0).child(1),
    )
    .unwrap_or_else(|| panic!("expected fixable gutter slot on line 2"));
    assert_eq!(
        fixable_gutter.style, clean_gutter_style,
        "lightbulb must never swap gutter style or width"
    );

    // Line 3 is clean again: lightbulb disappears.
    move_caret_to_line(&mut session, 3);
    assert!(find_slot(&session, session.scopes.editor, GUTTER_LIGHTBULB_KEY).is_none());

    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn lightbulb_amber_tint_meets_wcag_aa_in_dark_and_light_themes() {
    for preset in [KodeThemeId::KodeDark, KodeThemeId::KodeLight] {
        let colors = theme_colors_for_preset(preset);
        for (name, bg) in [("card", colors.card), ("active_line", colors.active_line)] {
            let ratio = wcag_contrast_ratio(colors.warn, bg);
            assert!(
                ratio >= 4.5,
                "{preset:?} lightbulb amber on {name}: contrast {ratio:.2} < 4.5"
            );
        }
    }
    assert_ne!(
        UiTheme::Dark.colors().warn,
        UiTheme::Light.colors().warn,
        "Dark and Light themes must supply polarity-adapted amber tints"
    );
}

fn assert_quick_fix_menu_a11y(session: &crate::fixture::WorkbenchSession<HeadlessHost>) {
    let (scrim_idx, _scrim) = find_slot(
        session,
        session.scopes.overlay,
        NodeKey::from_str("kode/lsp/actions/scrim"),
    )
    .unwrap_or_else(|| panic!("expected quick-fix scrim"));
    assert_eq!(
        session
            .runtime
            .kernel()
            .committed_a11y(session.scopes.overlay, scrim_idx)
            .map(|(r, _)| r),
        Some(SemanticRole::Region),
        "overlay scrim must use SemanticRole::Region, never phantom Button"
    );
    let (card_idx, _card) = find_slot(
        session,
        session.scopes.overlay,
        NodeKey::from_str("kode/lsp/actions/card"),
    )
    .unwrap_or_else(|| panic!("expected quick-fix card"));
    assert_eq!(
        session
            .runtime
            .kernel()
            .committed_a11y(session.scopes.overlay, card_idx)
            .map(|(r, _)| r),
        Some(SemanticRole::Menu)
    );
    let (row1_idx, row1) = find_slot(
        session,
        session.scopes.overlay,
        NodeKey::from_str("kode/lsp/actions/card").child(1),
    )
    .unwrap_or_else(|| panic!("expected first quick-fix menu item"));
    assert_eq!(
        session
            .runtime
            .kernel()
            .committed_a11y(session.scopes.overlay, row1_idx)
            .map(|(r, _)| r),
        Some(SemanticRole::MenuItem)
    );
    assert_ne!(row1.binding, kpui::kernel::Slot::NONE_INDEX);
}

#[test]
fn lightbulb_click_opens_anchored_menu_clamped_above_statusbar_and_fixes_with_undo() {
    let broken = "{\n  \"name\": \"kode\",\n}\n";
    let (root, mut session) = setup_json_session("flow", "bad.json", broken);
    move_caret_to_line(&mut session, 2);

    // Clicking the lightbulb opens the anchored Quick Fix popover menu.
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::OpenQuickFixMenu))
        .unwrap_or_else(|e| panic!("open menu failed: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild after open failed: {e}"));
    assert_quick_fix_menu_a11y(&session);

    // Bottom-line placement check: menu never overlaps the 24px bottom Status Bar.
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let safe_vp = status_bar_safe_viewport(viewport);
    let menu_h = code_actions_popup_height(2);
    let bottom_anchor = Rect::from_xywh(120.0, safe_vp.height.0 - 20.0, 1.0, 20.0);
    let placed = clamp_menu_placement(
        bottom_anchor,
        Size::new(Px(360.0), Px(menu_h)),
        safe_vp,
        Px(POPUP_WINDOW_MARGIN_PX),
    )
    .unwrap_or_else(|| panic!("placement failed"));
    assert!(
        placed.origin().y.0 + menu_h <= safe_vp.height.0 + 0.01,
        "menu bottom {} crossed statusbar-safe viewport {}",
        placed.origin().y.0 + menu_h,
        safe_vp.height.0
    );

    // Selecting row 0 ("Remove trailing comma") fixes bad.json live (1 -> 0) with Success toast.
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::LspApplyCodeAction(0)))
        .unwrap_or_else(|e| panic!("apply quick fix failed: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert!(!st.0.lsp_bridge.intel().code_actions.open);
        let (text, _) = st
            .0
            .controller
            .borrow()
            .active_document_snapshot()
            .unwrap_or_else(|| panic!("missing doc"));
        assert_eq!(text, "{\n  \"name\": \"kode\"\n}\n");
        let fanout = st.0.controller.borrow().diagnostics_fanout();
        assert_eq!((fanout.statusbar_errors, fanout.statusbar_warnings), (0, 0));
        assert!(st.0.controller.borrow().problems_projection(true).is_empty());
        assert!(st.0.shell.notifications.visible_toasts().0.iter().any(|t| {
            t.severity == ToastSeverity::Success && t.body.contains(TITLE_REMOVE_TRAILING_COMMA)
        }));

        // Single Ctrl+Z restores the trailing comma and error count immediately.
        assert!(st.0.controller.borrow_mut().undo_active().unwrap_or(false));
        let (restored, _) = st
            .0
            .controller
            .borrow()
            .active_document_snapshot()
            .unwrap_or_else(|| panic!("missing doc after undo"));
        assert_eq!(restored, broken);
        assert_eq!(st.0.controller.borrow().diagnostics_fanout().statusbar_errors, 1);
    }

    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn multi_fix_alt_enter_menu_supports_up_down_enter_esc_and_overlay_hash_invalidation() {
    let both = "{\n  \"name\": \"kode\",\n  \"name\": \"dup\",\n}\n";
    let (root, mut session) = setup_json_session("multi-kbd", "dup.json", both);
    move_caret_to_line(&mut session, 3);
    let key = |vk: u32, mods: u16| PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: vk,
        modifiers: mods,
        pressed: true,
    };

    // Alt+Enter on a line with 2 fixes opens the anchored menu instead of guessing one.
    {
        let mut ws = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.clone();
        ws.shell.active_input = ActiveInput::Editor;
        let h_closed = ws.lsp_bridge.overlay_impact_hash();
        assert!(handle_platform_event(&mut ws, &key(0x0D, 4)));
        assert!(ws.lsp_bridge.intel().code_actions.open);
        assert_eq!(ws.lsp_bridge.intel().code_actions.items.len(), 2);
        let h_sel0 = ws.lsp_bridge.overlay_impact_hash();
        assert_ne!(h_closed, h_sel0);

        // Down / Up move selection and mutate overlay_impact_hash so REGION_OVERLAY re-emits.
        assert!(handle_platform_event(&mut ws, &key(0x28, 0)));
        assert_eq!(ws.lsp_bridge.intel().code_actions.selected, 1);
        let h_sel1 = ws.lsp_bridge.overlay_impact_hash();
        assert_ne!(h_sel0, h_sel1);
        assert!(handle_platform_event(&mut ws, &key(0x26, 0)));
        assert_eq!(ws.lsp_bridge.intel().code_actions.selected, 0);

        // Esc closes the menu without modifying the file.
        assert!(handle_platform_event(&mut ws, &key(0x1B, 0)));
        assert!(!ws.lsp_bridge.intel().code_actions.open);
        assert_eq!(ws.controller.borrow().diagnostics_fanout().statusbar_errors, 1);

        // Re-open, select trailing-comma fix (row 0), press Enter to apply cleanly.
        assert!(handle_platform_event(&mut ws, &key(0x0D, 4)));
        assert!(handle_platform_event(&mut ws, &key(0x0D, 0)));
        assert!(!ws.lsp_bridge.intel().code_actions.open);
        assert_eq!(ws.controller.borrow().diagnostics_fanout().statusbar_errors, 0);
        let (after, _) = ws
            .controller
            .borrow()
            .active_document_snapshot()
            .unwrap_or_else(|| panic!("missing doc"));
        assert_eq!(after, "{\n  \"name\": \"kode\",\n  \"name\": \"dup\"\n}\n");
    }

    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn unfixable_json_error_does_not_show_lightbulb() {
    let broken = "{\n  \"name\": \"unterminated\n}\n";
    let (root, mut session) = setup_json_session("unfixable", "bad.json", broken);
    move_caret_to_line(&mut session, 2);
    assert!(
        find_slot(&session, session.scopes.editor, GUTTER_LIGHTBULB_KEY).is_none(),
        "unfixable JSON syntax errors must not display a quick-fix lightbulb"
    );
    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn pointer_bridge_guards_quick_fix_menu_card_on_primary_down() {
    let src = include_str!("../../input/pointer_bridge.rs");
    assert!(
        src.contains("NodeKey::from_str(\"kode/lsp/actions/card\")"),
        "keep_open_menu_card_on_primary_down must guard kode/lsp/actions/card"
    );
}

#[test]
fn quick_fix_menu_point_anchor_stays_below_caret_line_in_mid_viewport() {
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let safe_vp = status_bar_safe_viewport(viewport);
    let line_h = 22.0;
    let caret_bottom_y = 200.0;
    let anchor = Rect::from_xywh(340.0, caret_bottom_y - line_h, 1.0, line_h);
    let menu_h = code_actions_popup_height(1);
    let placed = clamp_menu_placement(
        anchor,
        Size::new(Px(360.0), Px(menu_h)),
        safe_vp,
        Px(POPUP_WINDOW_MARGIN_PX),
    )
    .unwrap_or_else(|| panic!("expected valid placement"));
    assert!(
        (placed.origin().y.0 - caret_bottom_y).abs() < 0.01,
        "menu should sit right below caret line: got {}, expected {caret_bottom_y}",
        placed.origin().y.0
    );
    assert!(
        Point::new(placed.origin().x, placed.origin().y).x.0 >= POPUP_WINDOW_MARGIN_PX
    );
}
