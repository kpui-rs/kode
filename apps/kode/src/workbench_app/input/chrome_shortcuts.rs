// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 10 event bridge: committed-bounds splitter drag, hover tooltips, and `Ctrl+K Ctrl+S`.
use super::splitters::{SplitterDragConstraints, SplitterDragState};
use crate::workbench_app::emit::overlays::tooltip::TooltipTargetId;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::chrome_layout::hydrate_layout_prefs;
use crate::workbench_app::shell_state::PanelId;
use kpui::platform::{PlatformEvent, PointerButton};
use kpui::prelude::{CaptureRequest, EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect};
use std::time::Instant;
const VK_BACK: u32 = 0x08;
const VK_ESCAPE: u32 = 0x1B;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const VK_K: u32 = 0x4B;
const VK_S: u32 = 0x53;
const VK_0: u32 = 0x30;
const VK_OEM_PLUS: u32 = 0xBB;
const VK_OEM_MINUS: u32 = 0xBD;
const MOD_CONTROL: u16 = 2;
const MOD_SHIFT: u16 = 1;
const MOD_ALT: u16 = 4;
const WORKBENCH_KEY: NodeKey = NodeKey::from_str("kode/workbench");
const GIT_LOG_ROOT_KEY: NodeKey = NodeKey::from_str("kode/git_log/root");
const DOCK_HEADER_KEY: NodeKey = NodeKey::from_str("kode/dock/header");
const BOTTOM_HEADER_TOOLS_KEY: NodeKey = NodeKey::from_str("kode/bottom").child(2).child(5);
const TAB_ACTIONS_KEY: NodeKey = NodeKey::from_str("kode/editor/tabbar").child(2);
const DIFF_TOOLBAR_KEY: NodeKey = NodeKey::from_str("kode/diff/toolbar");

/// Builds live `SplitterDragConstraints` from committed KPUI container bounds.
pub(super) fn current_splitter_constraints(
    state: &WorkbenchState,
    ctx: Option<&EventCtx<'_>>,
) -> SplitterDragConstraints {
    let body_width = ctx
        .and_then(|c| c.node_bounds(LocalNodeKey::semantic(WORKBENCH_KEY)))
        .map_or(state.shell.viewport_width, |r| r.size.width.0);
    let workbench_height = ctx
        .and_then(|c| c.node_bounds(LocalNodeKey::semantic(WORKBENCH_KEY)))
        .map_or(state.shell.viewport_height, |r| r.size.height.0);
    let git_body_width = ctx
        .and_then(|c| c.node_bounds(LocalNodeKey::semantic(GIT_LOG_ROOT_KEY)))
        .map_or(body_width, |r| r.size.width.0);
    SplitterDragConstraints {
        body_width,
        workbench_height,
        git_body_width,
        viewport_width: state.shell.viewport_width,
        left_open: state.shell.left.open,
        right_open: state.shell.right.open,
        git_refs_visible: !state.shell.git_tree_collapsed,
        git_details_visible: true,
    }
}

/// Polls due hover tooltips without short-circuiting async wake handlers.
pub(super) fn poll_w10_idle(state: &mut WorkbenchState) -> bool {
    hydrate_layout_prefs(state);
    state.w10.tooltip.poll_due(Instant::now()).is_some()
}

/// Cancels active Wave 10 drag/tooltip/chord state on blur or capture loss without short-circuiting.
pub(super) fn cancel_w10_on_blur(state: &mut WorkbenchState) -> (bool, CaptureRequest) {
    let had_tooltip = state.w10.tooltip.active().is_some();
    state.w10.tooltip.dismiss();
    state.w10.chord_k_armed = false;
    if state.w10.splitter_drag.active_drag().is_some() {
        (true, state.w10.splitter_drag.cancel_drag())
    } else {
        (had_tooltip, CaptureRequest::Keep)
    }
}

/// Handles Wave 10 splitter drags, shortcut-modal input, `Ctrl+K Ctrl+S`, and tooltip hover.
pub(super) fn try_handle_w10_event(
    state: &mut WorkbenchState,
    ctx: Option<&EventCtx<'_>>,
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
            handle_w10_pointer(state, ctx, event)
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
            let had_tooltip = state.w10.tooltip.active().is_some();
            state.w10.tooltip.dismiss();
            had_tooltip.then_some((true, CaptureRequest::Keep))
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

pub(super) fn handle_shortcuts_text(
    state: &mut WorkbenchState,
    text: &str,
) -> Option<(bool, CaptureRequest)> {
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
    ctx: Option<&EventCtx<'_>>,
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
            let event_ctx = ctx?;
            let id = SplitterDragState::hit_test_committed(*position, event_ctx)?;
            state.w10.tooltip.dismiss();
            let cap = state
                .w10
                .splitter_drag
                .begin_drag(id, *position, state.w10.layout_prefs);
            Some((true, cap))
        }
        PlatformEvent::PointerMoved { position, .. } => {
            if state.w10.splitter_drag.active_drag().is_some() {
                let constraints = current_splitter_constraints(state, ctx);
                let changed = state
                    .w10
                    .splitter_drag
                    .update_drag_with_constraints(*position, &constraints, &state.w10.layout_prefs)
                    .map(|updated| state.w10.layout_prefs = updated)
                    .is_some();
                return Some((changed, CaptureRequest::Keep));
            }
            let dismissed = update_hover_tooltip(state, ctx, *position);
            dismissed.then_some((true, CaptureRequest::Keep))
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

pub(super) fn handle_w10_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<(bool, CaptureRequest)> {
    if state.shell.w6.floating_picker.recorder.active {
        return None;
    }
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
    if super::idea_shortcuts::handle_settings_chord(state, virtual_key, modifiers) {
        return Some((true, CaptureRequest::Keep));
    }
    if state.w10.chord_k_armed {
        state.w10.chord_k_armed = false;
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
        state.w10.chord_k_armed = true;
    }
    if exact == MOD_CONTROL && !super::has_blocking_overlay(state) {
        let action = match virtual_key {
            VK_OEM_PLUS => Some(crate::workbench_app::window_domain::UiZoomAction::ZoomIn),
            VK_OEM_MINUS => Some(crate::workbench_app::window_domain::UiZoomAction::ZoomOut),
            VK_0 => Some(crate::workbench_app::window_domain::UiZoomAction::Reset),
            _ => None,
        };
        if let Some(zoom_action) = action {
            apply_global_ui_zoom(state, zoom_action);
            return Some((true, CaptureRequest::Keep));
        }
    }
    None
}

/// Applies `Ctrl+=` / `Ctrl+-` / `Ctrl+0` global UI zoom without cumulative rounding drift.
fn apply_global_ui_zoom(
    state: &mut WorkbenchState,
    action: crate::workbench_app::window_domain::UiZoomAction,
) {
    use crate::workbench_app::window_domain::{UI_ZOOM_DEFAULT_PCT, apply_ui_zoom, ui_zoom_factor};
    let cur = state.shell.w6.ui_zoom_pct.unwrap_or(UI_ZOOM_DEFAULT_PCT);
    let base = *state
        .shell
        .w6
        .base_font_size
        .get_or_insert(state.shell.settings.font_size);
    let next = apply_ui_zoom(cur, action);
    state.shell.w6.ui_zoom_pct = (next != UI_ZOOM_DEFAULT_PCT).then_some(next);
    if next == UI_ZOOM_DEFAULT_PCT {
        state.shell.w6.base_font_size = None;
        state.shell.settings.font_size = base;
    } else {
        let scaled = (f32::from(base) * ui_zoom_factor(next))
            .round()
            .clamp(9.0, 28.0);
        state.shell.settings.font_size = scaled as u8;
    }
    state.shell.suppress_ctrl_char = Some(match action {
        crate::workbench_app::window_domain::UiZoomAction::ZoomIn => '=',
        crate::workbench_app::window_domain::UiZoomAction::ZoomOut => '-',
        crate::workbench_app::window_domain::UiZoomAction::Reset => '0',
    });
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "common-ui-zoom",
        &[("pct", kode_core::i18n::ArgValue::Int(i64::from(next)))],
    ));
}

pub(super) fn handle_shortcuts_modal_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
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

/// Updates hover tooltip state using committed KPUI node bounds; returns `true` if dismissed.
fn update_hover_tooltip(
    state: &mut WorkbenchState,
    ctx: Option<&EventCtx<'_>>,
    pos: Point<Px>,
) -> bool {
    let had_tooltip = state.w10.tooltip.active().is_some();
    if super::has_blocking_overlay(state) {
        state.w10.tooltip.dismiss();
        return had_tooltip;
    }
    let Some((target, anchor)) = ctx.and_then(|c| hit_test_tooltip_target_ctx(state, c, pos))
    else {
        let current = state.w10.tooltip.current_gen();
        state.w10.tooltip.on_hover_leave(current);
        return had_tooltip && state.w10.tooltip.active().is_none();
    };
    if state.w10.tooltip.current_target() == Some(target) {
        return false;
    }
    let _ = state
        .w10
        .tooltip
        .on_hover_enter(target, anchor, Instant::now());
    had_tooltip && state.w10.tooltip.active().is_none()
}

/// Resolves hovered tooltip target directly from committed KPUI control bounds.
fn hit_test_tooltip_target_ctx(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> Option<(TooltipTargetId, Rect<Px>)> {
    const TOPBAR_TARGETS: [(NodeKey, TooltipTargetId); 5] = [
        (
            NodeKey::from_str("kode/topbar/menu"),
            TooltipTargetId::TopbarMenu,
        ),
        (
            NodeKey::from_str("kode/topbar/search"),
            TooltipTargetId::TopbarSearch,
        ),
        (
            NodeKey::from_str("kode/topbar/settings"),
            TooltipTargetId::TopbarSettings,
        ),
        (
            NodeKey::from_str("kode/topbar/window").child(0),
            TooltipTargetId::WindowMinimize,
        ),
        (
            NodeKey::from_str("kode/topbar/window").child(2),
            TooltipTargetId::WindowClose,
        ),
    ];
    if let Some(hit) = find_hit_in_table(ctx, pos, &TOPBAR_TARGETS) {
        return Some(hit);
    }
    let tab_targets = [
        (TAB_ACTIONS_KEY.child(4), TooltipTargetId::EditorNewTab),
        (TAB_ACTIONS_KEY.child(5), TooltipTargetId::EditorSplit),
    ];
    if let Some(hit) = find_hit_in_table(ctx, pos, &tab_targets) {
        return Some(hit);
    }
    if state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.is_diff_toolbar_active())
        && let Some(hit) = hit_test_diff_toolbar_ctx(ctx, pos)
    {
        return Some(hit);
    }
    hit_test_panel_tooltips_ctx(state, ctx, pos)
}

fn hit_test_diff_toolbar_ctx(
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> Option<(TooltipTargetId, Rect<Px>)> {
    let nav = DIFF_TOOLBAR_KEY.child(1);
    let lay = DIFF_TOOLBAR_KEY.child(9);
    let diff_targets = [
        (nav.child(1), TooltipTargetId::DiffPrevHunk),
        (nav.child(2), TooltipTargetId::DiffNextHunk),
        (nav.child(3), TooltipTargetId::DiffPrevFile),
        (nav.child(4), TooltipTargetId::DiffNextFile),
        (lay.child(1), TooltipTargetId::DiffLayoutSideBySide),
        (lay.child(2), TooltipTargetId::DiffLayoutTopBottom),
        (lay.child(3), TooltipTargetId::DiffLayoutUnified),
        (lay.child(4), TooltipTargetId::DiffIgnoreWhitespace),
        (lay.child(6), TooltipTargetId::DiffJumpToSource),
        (lay.child(7), TooltipTargetId::DiffClose),
    ];
    find_hit_in_table(ctx, pos, &diff_targets)
}

fn hit_test_panel_tooltips_ctx(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> Option<(TooltipTargetId, Rect<Px>)> {
    for panel in PanelId::ALL {
        if !state.shell.placement(panel).hidden {
            let key = NodeKey::from_str("kode/panel").child(panel.raw());
            if let Some(rect) = hit_rect(ctx, key, pos) {
                return Some((TooltipTargetId::StripePanel(panel), rect));
            }
        }
    }
    if state.shell.left.open && state.shell.left.active == PanelId::Project {
        let tools = DOCK_HEADER_KEY.child(2);
        let explorer_targets = [
            (tools.child(10), TooltipTargetId::ExplorerNewFile),
            (tools.child(11), TooltipTargetId::ExplorerNewFolder),
            (tools.child(12), TooltipTargetId::ExplorerRefresh),
            (tools.child(13), TooltipTargetId::ExplorerCollapseAll),
            (tools.child(14), TooltipTargetId::ExplorerLocateActive),
            (tools.child(30), TooltipTargetId::ExplorerMore),
        ];
        if let Some(hit) = find_hit_in_table(ctx, pos, &explorer_targets) {
            return Some(hit);
        }
    }
    if state.shell.bottom.open && state.shell.bottom.active == PanelId::Terminal {
        let terminal_targets = [
            (
                BOTTOM_HEADER_TOOLS_KEY.child(7),
                TooltipTargetId::TerminalNew,
            ),
            (
                BOTTOM_HEADER_TOOLS_KEY.child(8),
                TooltipTargetId::TerminalClose,
            ),
            (BOTTOM_HEADER_TOOLS_KEY.child(9), TooltipTargetId::DockMore),
        ];
        if let Some(hit) = find_hit_in_table(ctx, pos, &terminal_targets) {
            return Some(hit);
        }
    }
    if state.shell.bottom.open
        && state.shell.bottom.active == PanelId::Git
        && !state.shell.git_console
    {
        let rail = GIT_LOG_ROOT_KEY.child(1);
        let rail_targets = [
            (rail.child(1), TooltipTargetId::GitLogToggleTreeCollapse),
            (rail.child(2), TooltipTargetId::GitLogBranchPopup),
            (rail.child(3), TooltipTargetId::GitLogFetch),
            (rail.child(4), TooltipTargetId::GitLogClearFilters),
            (rail.child(5), TooltipTargetId::GitLogLocateHead),
            (rail.child(6), TooltipTargetId::GitLogToggleOptions),
            (rail.child(7), TooltipTargetId::GitLogExpandAll),
            (rail.child(8), TooltipTargetId::GitLogCollapseAll),
        ];
        if let Some(hit) = find_hit_in_table(ctx, pos, &rail_targets) {
            return Some(hit);
        }
    }
    None
}

fn find_hit_in_table(
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
    table: &[(NodeKey, TooltipTargetId)],
) -> Option<(TooltipTargetId, Rect<Px>)> {
    for &(key, target) in table {
        if let Some(rect) = hit_rect(ctx, key, pos) {
            return Some((target, rect));
        }
    }
    None
}

fn hit_rect(ctx: &EventCtx<'_>, key: NodeKey, pos: Point<Px>) -> Option<Rect<Px>> {
    let rect = ctx.node_bounds(LocalNodeKey::semantic(key))?;
    (pos.x.0 >= rect.origin.x.0
        && pos.x.0 < rect.origin.x.0 + rect.size.width.0
        && pos.y.0 >= rect.origin.y.0
        && pos.y.0 < rect.origin.y.0 + rect.size.height.0)
        .then_some(rect)
}
#[cfg(test)]
#[path = "w10_bridge_tests.rs"]
mod tests;
