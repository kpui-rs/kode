// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for Stripe panel context menu encoding, state transitions, and dock mutations.

use kpui::prelude::{Point, Px};

use super::{
    StripeContextMenuState, StripeMenuAction, apply_stripe_menu_action, hidden_stripe_panels,
};
use crate::workbench_app::shell_state::{DockArea, PanelId, ShellState};

#[test]
fn stripe_menu_action_round_trips_all_variants() {
    for action in [
        StripeMenuAction::MoveToLeft,
        StripeMenuAction::MoveToRight,
        StripeMenuAction::MoveToBottom,
        StripeMenuAction::HidePanel,
    ] {
        assert_eq!(StripeMenuAction::from_raw(action.raw()), Some(action));
    }
    for panel in PanelId::ALL {
        let action = StripeMenuAction::RestorePanel(panel);
        assert_eq!(StripeMenuAction::from_raw(action.raw()), Some(action));
    }
    assert_eq!(StripeMenuAction::from_raw(99), None);
    assert_eq!(StripeMenuAction::from_raw(999), None);
}

#[test]
fn move_hide_and_restore_panel_actions_mutate_shell_safely() {
    let mut shell = ShellState::default();
    assert_eq!(
        shell.placement(PanelId::Terminal).zone.dock_area(),
        DockArea::Bottom
    );

    apply_stripe_menu_action(&mut shell, PanelId::Terminal, StripeMenuAction::MoveToRight);
    assert_eq!(
        shell.placement(PanelId::Terminal).zone.dock_area(),
        DockArea::Right
    );
    assert!(shell.right.open);
    assert_eq!(shell.right.active, PanelId::Terminal);

    apply_stripe_menu_action(&mut shell, PanelId::Terminal, StripeMenuAction::MoveToLeft);
    assert_eq!(
        shell.placement(PanelId::Terminal).zone.dock_area(),
        DockArea::Left
    );

    apply_stripe_menu_action(&mut shell, PanelId::Terminal, StripeMenuAction::HidePanel);
    assert!(shell.placement(PanelId::Terminal).hidden);
    assert!(hidden_stripe_panels(&shell).contains(&PanelId::Terminal));

    apply_stripe_menu_action(
        &mut shell,
        PanelId::Terminal,
        StripeMenuAction::RestorePanel(PanelId::Terminal),
    );
    assert!(!shell.placement(PanelId::Terminal).hidden);
    assert!(!hidden_stripe_panels(&shell).contains(&PanelId::Terminal));

    apply_stripe_menu_action(
        &mut shell,
        PanelId::Terminal,
        StripeMenuAction::MoveToBottom,
    );
    assert_eq!(
        shell.placement(PanelId::Terminal).zone.dock_area(),
        DockArea::Bottom
    );
}

#[test]
fn context_menu_state_opens_and_closes_cleanly() {
    let mut state = StripeContextMenuState::default();
    assert!(!state.is_open());
    state.open_at(PanelId::Search, Point::new(Px(12.0), Px(80.0)));
    assert!(state.is_open());
    assert_eq!(state.panel, PanelId::Search);
    state.close();
    assert!(!state.is_open());
}

#[test]
fn stripe_menu_bottom_right_clamps_strictly_above_status_bar() {
    use kpui::kit::DEFAULT_POPOVER_MARGIN_PX;
    use kpui::prelude::Size;
    use crate::workbench_app::chrome::tokens;
    let vp = Size::new(Px(1280.0), Px(820.0));
    let max_bottom = vp.height.0 - tokens::STATUS_HEIGHT - DEFAULT_POPOVER_MARGIN_PX;
    for hidden_count in [0_usize, 3] {
        let h = super::stripe_menu_height_px(hidden_count);
        let pt = super::clamp_stripe_menu_origin(Point::new(Px(1272.0), Px(812.0)), hidden_count, vp);
        assert!(pt.x.0 + tokens::STRIPE_CONTEXT_MENU_W.0 <= vp.width.0 - DEFAULT_POPOVER_MARGIN_PX + 0.01);
        assert!(
            pt.y.0 + h <= max_bottom + 0.01,
            "hidden={hidden_count}: y={} + h={h} > {max_bottom}",
            pt.y.0
        );
    }
}
