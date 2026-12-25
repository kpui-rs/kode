// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 10 event bridge: splitter drag/persistence, 350ms hover tooltips, and `Ctrl+K Ctrl+S`.

use std::time::Instant;

use kpui::platform::{PlatformEvent, PointerButton};
use kpui::prelude::{CaptureRequest, Point, Px, Rect};

use super::splitters::{SplitterDragState, SplitterLayoutMetrics};
use crate::workbench_app::emit::overlays::tooltip::TooltipTargetId;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::reduce_w10::hydrate_layout_prefs;
use crate::workbench_app::shell_state::{
    DrawerMode, PanelId, SideDockVisibility, StripeZone, TOPBAR_HEIGHT_PX, effective_side_docks,
};

const VK_BACK: u32 = 0x08;
const VK_ESCAPE: u32 = 0x1B;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const VK_K: u32 = 0x4B;
const VK_S: u32 = 0x53;
const MOD_CONTROL: u16 = 2;
const MOD_SHIFT: u16 = 1;
const MOD_ALT: u16 = 4;
const ICON_STRIDE_PX: f32 = 30.0;

/// Builds live `SplitterLayoutMetrics` from shell state and active center diff status.
pub(super) fn current_splitter_metrics(state: &WorkbenchState) -> SplitterLayoutMetrics {
    let diff_active = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.is_diff_toolbar_active());
    let drawer_mode = state
        .shell
        .drawer_mode_with_diff(state.shell.viewport_height, diff_active);
    let git_panel_active = state.shell.bottom.active == PanelId::Git && !state.shell.git_console;
    SplitterLayoutMetrics {
        viewport_width: state.shell.viewport_width,
        viewport_height: state.shell.viewport_height,
        drawer_mode,
        diff_toolbar_active: diff_active,
        left_open: state.shell.left.open,
        right_open: state.shell.right.open,
        git_panel_active,
        git_refs_visible: !state.shell.git_tree_collapsed,
        git_details_visible: true,
        prefs: state.w10.layout_prefs,
    }
}

/// Polls due 350ms hover tooltips without short-circuiting async wake handlers.
pub(super) fn poll_w10_idle(state: &mut WorkbenchState) -> bool {
    hydrate_layout_prefs(state);
    state.w10.tooltip.poll_due(Instant::now()).is_some()
}

/// Cancels active Wave 10 drag/tooltip/chord state on blur or capture loss without short-circuiting.
pub(super) fn cancel_w10_on_blur(state: &mut WorkbenchState) -> (bool, CaptureRequest) {
    state.w10.tooltip.dismiss();
    state.w10.chord_k_armed = false;
    if state.w10.splitter_drag.active_drag().is_some() {
        (true, state.w10.splitter_drag.cancel_drag())
    } else {
        (false, CaptureRequest::Keep)
    }
}

/// Handles Wave 10 splitter drags, shortcut-modal input, `Ctrl+K Ctrl+S`, and tooltip hover.
pub(super) fn try_handle_w10_event(
    state: &mut WorkbenchState,
    event: &PlatformEvent,
) -> Option<(bool, CaptureRequest)> {
    hydrate_layout_prefs(state);
    match event {
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            modifiers,
            ..
        } => handle_w10_key(state, *virtual_key, *modifiers),
        PlatformEvent::TextInput { text, .. } => {
            state.w10.chord_k_armed = false;
            if state.w10.shortcuts_modal.is_open() {
                handle_shortcuts_text(state, text)
            } else {
                None
            }
        }
        PlatformEvent::PointerButton { .. } | PlatformEvent::PointerMoved { .. } => {
            handle_w10_pointer(state, event)
        }
        PlatformEvent::PointerWheel { delta, .. } if state.w10.shortcuts_modal.is_open() => {
            let steps = if delta.y.0 > 0.0 {
                -3
            } else if delta.y.0 < 0.0 {
                3
            } else {
                0
            };
            let changed = steps != 0 && state.w10.shortcuts_modal.scroll_by(steps);
            Some((changed, CaptureRequest::Keep))
        }
        PlatformEvent::PointerLeft { .. } => {
            state.w10.tooltip.dismiss();
            None
        }
        _ => None,
    }
}

/// Dismisses the topmost Wave 10 overlay if one is active.
pub(super) fn dismiss_top_w10_overlay(state: &mut WorkbenchState) -> bool {
    if state.w10.shortcuts_modal.is_open() {
        state.w10.shortcuts_modal.close();
        return true;
    }
    if state.w10.stripe_menu.is_open() {
        state.w10.stripe_menu.close();
        return true;
    }
    false
}

fn handle_shortcuts_text(state: &mut WorkbenchState, text: &str) -> Option<(bool, CaptureRequest)> {
    let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
    if filtered.is_empty() {
        return Some((false, CaptureRequest::Keep));
    }
    let mut next = state.w10.shortcuts_modal.query.clone();
    next.push_str(&filtered);
    state.w10.shortcuts_modal.set_query(next);
    Some((true, CaptureRequest::Keep))
}

fn handle_w10_pointer(
    state: &mut WorkbenchState,
    event: &PlatformEvent,
) -> Option<(bool, CaptureRequest)> {
    match event {
        PlatformEvent::PointerButton {
            button: PointerButton::Primary,
            pressed: true,
            position,
            ..
        } => {
            state.w10.chord_k_armed = false;
            if super::has_blocking_overlay(state) {
                return None;
            }
            let metrics = current_splitter_metrics(state);
            let id = SplitterDragState::hit_test(*position, &metrics)?;
            state.w10.tooltip.dismiss();
            let cap = state
                .w10
                .splitter_drag
                .begin_drag(id, *position, state.w10.layout_prefs);
            Some((true, cap))
        }
        PlatformEvent::PointerMoved { position, .. } => {
            if state.w10.splitter_drag.active_drag().is_some() {
                let metrics = current_splitter_metrics(state);
                let changed = state
                    .w10
                    .splitter_drag
                    .update_drag_with_metrics(*position, &metrics, &state.w10.layout_prefs)
                    .map(|updated| state.w10.layout_prefs = updated)
                    .is_some();
                return Some((changed, CaptureRequest::Keep));
            }
            update_hover_tooltip(state, *position);
            None
        }
        PlatformEvent::PointerButton {
            button: PointerButton::Primary,
            pressed: false,
            ..
        } if state.w10.splitter_drag.active_drag().is_some() => {
            let (cap, committed) = state.w10.splitter_drag.end_drag();
            if let Some(prefs) = committed
                && let Err(err) = prefs.save_to_settings_state(&mut state.shell.settings)
            {
                state.shell.notice = Some(err);
            }
            Some((true, cap))
        }
        _ => None,
    }
}

fn handle_w10_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<(bool, CaptureRequest)> {
    let exact = modifiers & (MOD_CONTROL | MOD_SHIFT | MOD_ALT);
    if state.w10.shortcuts_modal.is_open() {
        state.w10.chord_k_armed = false;
        return Some((
            handle_shortcuts_modal_key(state, virtual_key),
            CaptureRequest::Keep,
        ));
    }
    if state.w10.stripe_menu.is_open() && virtual_key == VK_ESCAPE {
        state.w10.chord_k_armed = false;
        state.w10.stripe_menu.close();
        return Some((true, CaptureRequest::Keep));
    }
    if state.w10.chord_k_armed {
        state.w10.chord_k_armed = false;
        // Require exact Ctrl+S so plain typing of 's' never triggers the shortcuts modal.
        if virtual_key == VK_S && exact == MOD_CONTROL {
            state.shell.suppress_ctrl_char = Some('s');
            state.shell.close_popup();
            state.shell.settings_open = false;
            state.w10.tooltip.dismiss();
            state.w10.shortcuts_modal.open();
            return Some((true, CaptureRequest::Keep));
        }
    }
    if virtual_key == VK_K && exact == MOD_CONTROL && !super::has_blocking_overlay(state) {
        // Arm the chord without swallowing Ctrl+K so standalone Commit activation keeps working.
        state.w10.chord_k_armed = true;
    }
    None
}

fn handle_shortcuts_modal_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        VK_ESCAPE => {
            state.w10.shortcuts_modal.close();
            true
        }
        VK_UP => state.w10.shortcuts_modal.scroll_by(-1),
        VK_DOWN => state.w10.shortcuts_modal.scroll_by(1),
        VK_PRIOR => state.w10.shortcuts_modal.scroll_by(-8),
        VK_NEXT => state.w10.shortcuts_modal.scroll_by(8),
        VK_BACK => {
            let mut next = state.w10.shortcuts_modal.query.clone();
            let popped = next.pop().is_some();
            if popped {
                state.w10.shortcuts_modal.set_query(next);
            }
            popped
        }
        _ => false,
    }
}

/// Schedules a 350ms `tooltip_gen`-fenced tooltip when hovering known pure-icon chrome zones.
fn update_hover_tooltip(state: &mut WorkbenchState, pos: Point<Px>) {
    if super::has_blocking_overlay(state) {
        state.w10.tooltip.dismiss();
        return;
    }
    let Some(target) = hit_test_tooltip_target(state, pos) else {
        let current = state.w10.tooltip.current_gen();
        state.w10.tooltip.on_hover_leave(current);
        return;
    };
    if state.w10.tooltip.current_target() == Some(target) {
        return;
    }
    let anchor = Rect::from_xywh(pos.x.0 - 10.0, pos.y.0 - 10.0, 20.0, 20.0);
    let _ = state
        .w10
        .tooltip
        .on_hover_enter(target, anchor, Instant::now());
}

fn hit_test_tooltip_target(state: &WorkbenchState, pos: Point<Px>) -> Option<TooltipTargetId> {
    let (vw, vh) = (state.shell.viewport_width, state.shell.viewport_height);
    let (x, y) = (pos.x.0, pos.y.0);
    if (0.0..=TOPBAR_HEIGHT_PX).contains(&y) {
        return hit_test_topbar(x, vw);
    }
    if x <= 38.0 && y > TOPBAR_HEIGHT_PX && y < vh - 26.0 {
        return hit_test_stripe_zone(state, true, y, vh);
    }
    if x >= vw - 38.0 && y > TOPBAR_HEIGHT_PX && y < vh - 26.0 {
        return hit_test_stripe_zone(state, false, y, vh);
    }
    let docks = effective_side_docks(
        vw,
        SideDockVisibility {
            left: state.shell.left.open,
            right: state.shell.right.open,
        },
    );
    let left_edge = 38.0
        + if docks.left {
            6.0 + state.w10.layout_prefs.effective_left_width(vw, docks) + 10.0
        } else {
            6.0
        };
    if docks.left && state.shell.left.active == PanelId::Project && (46.0..=78.0).contains(&y) {
        let dock_right = 44.0 + state.w10.layout_prefs.effective_left_width(vw, docks);
        return hit_test_explorer_header(dock_right - 10.0 - x);
    }
    let right_edge = vw
        - 38.0
        - if docks.right {
            6.0 + state.w10.layout_prefs.effective_right_width(vw, docks) + 10.0
        } else {
            6.0
        };
    let diff_active = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.is_diff_toolbar_active());
    let drawer = state.shell.drawer_mode_with_diff(vh, diff_active);
    if drawer != DrawerMode::FullBody && x > left_edge && x < right_edge {
        if (46.0..=80.0).contains(&y) {
            return hit_test_editor_tab_actions(right_edge - 10.0 - x);
        }
        if diff_active && (80.0..=114.0).contains(&y) {
            return hit_test_diff_toolbar(left_edge + 10.0, right_edge - 10.0, x);
        }
    }
    if drawer != DrawerMode::Hidden {
        let bottom_top = match drawer {
            DrawerMode::FullBody => TOPBAR_HEIGHT_PX,
            DrawerMode::Split => {
                vh - 26.0
                    - state
                        .w10
                        .layout_prefs
                        .effective_bottom_height(vh, diff_active)
            }
            DrawerMode::Hidden => vh,
        };
        if state.shell.bottom.active == PanelId::Terminal
            && (bottom_top..=bottom_top + 32.0).contains(&y)
        {
            return hit_test_terminal_header(vw - 38.0 - 10.0 - x);
        }
        if state.shell.bottom.active == PanelId::Git
            && !state.shell.git_console
            && (38.0..=68.0).contains(&x)
            && y > bottom_top + 32.0
            && y < vh - 26.0
        {
            return hit_test_git_log_rail(((y - (bottom_top + 38.0)) / 26.0).floor() as isize);
        }
    }
    None
}

fn hit_test_topbar(x: f32, vw: f32) -> Option<TooltipTargetId> {
    if (0.0..=34.0).contains(&x) {
        Some(TooltipTargetId::TopbarMenu)
    } else if x >= vw - 46.0 {
        Some(TooltipTargetId::WindowClose)
    } else if x >= vw - 92.0 {
        Some(TooltipTargetId::WindowMaximize)
    } else if x >= vw - 138.0 {
        Some(TooltipTargetId::WindowMinimize)
    } else if x >= vw - 178.0 && x < vw - 146.0 {
        Some(TooltipTargetId::TopbarSettings)
    } else if x >= vw - 210.0 && x < vw - 178.0 {
        Some(TooltipTargetId::TopbarSearch)
    } else {
        None
    }
}

fn hit_test_explorer_header(from_right: f32) -> Option<TooltipTargetId> {
    if from_right < 0.0 {
        return None;
    }
    match (from_right / ICON_STRIDE_PX).floor() as isize {
        0 => Some(TooltipTargetId::ExplorerMore),
        1 => Some(TooltipTargetId::ExplorerLocateActive),
        2 => Some(TooltipTargetId::ExplorerCollapseAll),
        3 => Some(TooltipTargetId::ExplorerRefresh),
        4 => Some(TooltipTargetId::ExplorerNewFolder),
        5 => Some(TooltipTargetId::ExplorerNewFile),
        _ => None,
    }
}

fn hit_test_editor_tab_actions(from_right: f32) -> Option<TooltipTargetId> {
    if from_right < 0.0 {
        return None;
    }
    match (from_right / ICON_STRIDE_PX).floor() as isize {
        0 => Some(TooltipTargetId::EditorSplit),
        1 => Some(TooltipTargetId::EditorNewTab),
        _ => None,
    }
}

fn hit_test_diff_toolbar(left: f32, right: f32, x: f32) -> Option<TooltipTargetId> {
    if x >= left {
        match ((x - left) / ICON_STRIDE_PX).floor() as isize {
            0 => return Some(TooltipTargetId::DiffPrevHunk),
            1 => return Some(TooltipTargetId::DiffNextHunk),
            2 => return Some(TooltipTargetId::DiffPrevFile),
            3 => return Some(TooltipTargetId::DiffNextFile),
            _ => {}
        }
    }
    if x <= right {
        match ((right - x) / ICON_STRIDE_PX).floor() as isize {
            0 => return Some(TooltipTargetId::DiffClose),
            1 => return Some(TooltipTargetId::DiffJumpToSource),
            2 => return Some(TooltipTargetId::DiffIgnoreWhitespace),
            3 => return Some(TooltipTargetId::DiffLayoutUnified),
            4 => return Some(TooltipTargetId::DiffLayoutTopBottom),
            5 => return Some(TooltipTargetId::DiffLayoutSideBySide),
            _ => {}
        }
    }
    None
}

fn hit_test_terminal_header(from_right: f32) -> Option<TooltipTargetId> {
    if from_right < 0.0 {
        return None;
    }
    match (from_right / ICON_STRIDE_PX).floor() as isize {
        0 => Some(TooltipTargetId::DockMore),
        1 => Some(TooltipTargetId::TerminalClose),
        2 => Some(TooltipTargetId::TerminalNew),
        _ => None,
    }
}

fn hit_test_git_log_rail(idx: isize) -> Option<TooltipTargetId> {
    match idx {
        0 => Some(TooltipTargetId::GitLogToggleTreeCollapse),
        1 => Some(TooltipTargetId::GitLogBranchPopup),
        2 => Some(TooltipTargetId::GitLogFetch),
        3 => Some(TooltipTargetId::GitLogClearFilters),
        4 => Some(TooltipTargetId::GitLogLocateHead),
        5 => Some(TooltipTargetId::GitLogToggleOptions),
        6 => Some(TooltipTargetId::GitLogExpandAll),
        7 => Some(TooltipTargetId::GitLogCollapseAll),
        _ => None,
    }
}

fn hit_test_stripe_zone(
    state: &WorkbenchState,
    left: bool,
    y: f32,
    vh: f32,
) -> Option<TooltipTargetId> {
    let body_top = TOPBAR_HEIGHT_PX;
    let body_h = (vh - TOPBAR_HEIGHT_PX - 26.0).max(0.0);
    let mid = body_top + body_h * 0.5;
    let is_top = y < mid;
    let zone = match (left, is_top) {
        (true, true) => StripeZone::LeftTop,
        (true, false) => StripeZone::LeftBottom,
        (false, true) => StripeZone::RightTop,
        (false, false) => StripeZone::RightBottom,
    };
    let panels: Vec<PanelId> = PanelId::ALL
        .into_iter()
        .filter(|p| {
            let pl = state.shell.placement(*p);
            pl.zone == zone && !pl.hidden
        })
        .collect();
    let idx = if is_top {
        ((y - body_top - 6.0) / 32.0).floor() as isize
    } else {
        let bottom_edge = body_top + body_h - 6.0;
        let from_bottom = ((bottom_edge - y) / 32.0).floor() as isize;
        panels.len() as isize - 1 - from_bottom
    };
    if idx < 0 {
        return None;
    }
    panels
        .get(idx as usize)
        .map(|p| TooltipTargetId::StripePanel(*p))
}
