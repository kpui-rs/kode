// @author kongweiguang
#![deny(unsafe_code)]
//! `EventCtx` bridge for editor/terminal pointer selection, `Shift` gestures, and IME alignment.
use super::editor::pointer::{
    PointerSelectionState, handle_pointer_cancel_escape, handle_pointer_cancel_or_blur,
    handle_pointer_down_with_mods, handle_pointer_move, handle_pointer_up,
    resolve_pointer_target_with_state, scrollbar, session,
};
use super::focus::editor_document_active;
use super::ime;
use super::pointer_input::{resolve_tab_hit, visible_editor_line_numbers};
use super::pointer_terminal::{
    handle_editor_secondary_down, resolve_terminal_hit, try_open_terminal_link,
};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;
use kpui::platform::{PlatformCommand, PlatformEvent, PointerButton};
use kpui::prelude::{CaptureRequest, EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect};
const EDITOR_SURFACE_KEY: NodeKey = NodeKey::from_str("kode/editor/surface");
mod wheel_route;
/// Returns `true` if `pos` lands inside `card_key`'s bounds or hit-test subtree.
fn point_inside_card(ctx: &EventCtx<'_>, pos: Point<Px>, card_key: NodeKey) -> bool {
    let key = LocalNodeKey::semantic(card_key);
    ctx.node_bounds(key).is_some_and(|r| {
        pos.x.0 >= r.origin.x.0
            && pos.x.0 < r.origin.x.0 + r.size.width.0
            && pos.y.0 >= r.origin.y.0
            && pos.y.0 < r.origin.y.0 + r.size.height.0
    }) || ctx.hit_test(pos).is_some_and(|hit| {
        hit.local_key() == key || ctx.ancestors(hit).any(|a| a.local_key() == key)
    })
}
/// Guards every open popup/context-menu card so primary-down never dismisses or steals capture
/// before pointer-up dispatches the clicked item's `on_click` route.
fn keep_open_menu_card_on_primary_down(state: &WorkbenchState, ctx: &EventCtx<'_>, pos: Point<Px>) -> bool {
    use crate::workbench_app::emit::overlays::gutter_menu;
    use crate::workbench_app::emit::project::explorer::new_popup;
    let (term_open, commit_open, reset_open, branch_open) = state.controller.try_borrow().ok().map_or((false, false, false, false), |c| {
        let log = c.git_log();
        (c.terminal_slot().is_menu_open(), log.commit_menu().is_some(), log.reset_modal().is_some(), log.has_active_popup())
    });
    let cards: &[(bool, NodeKey)] = &[
        (state.shell.w6.editor_context_menu.is_some(), NodeKey::from_str("kode/editor_menu/menu")), (state.shell.w6.explorer_menu_target.is_some(), NodeKey::from_str("kode/explorer_menu/menu")),
        (state.shell.w6.tab_menu.is_open(), NodeKey::from_str("kode/editor/tab-menu/card")), (term_open, NodeKey::from_str("kode/overlay/terminal_menu")),
        (commit_open, NodeKey::from_str("kode/git_log/commit_menu_overlay").child(1)), (reset_open, NodeKey::from_str("kode/git_log/reset_modal_overlay").child(1)),
        (branch_open, NodeKey::from_str("kode/git_log/branch_menu_overlay").child(1)), (state.shell.w6.compare_branch.open, NodeKey::from_str("kode/compare_branch/card")),
        (state.shell.breadcrumb_dropdown.open, NodeKey::from_str("kode/overlay/breadcrumb_popup/card")), (new_popup::snapshot_new_popup().is_some(), NodeKey::from_str("kode/explorer_new/menu")), (state.lsp_bridge.intel().code_actions.open, NodeKey::from_str("kode/lsp/actions/card")), (state.shell.statusbar_picker.open.is_some(), NodeKey::from_str("kode/statusbar/picker")),
    ];
    gutter_menu::keep_open_on_primary_down(state, ctx, pos)
        || crate::workbench_app::emit::overlays::blame_popover::keep_open_on_primary_down(state, ctx, pos)
        || crate::workbench_app::emit::editor::gutter_diff_popup::keep_open_on_primary_down(state, ctx, pos)
        || cards.iter().any(|&(open, key)| open && point_inside_card(ctx, pos, key))
}
/// Tracks transient pointer gesture state owned by `WorkbenchApp`.
#[derive(Clone, Debug, Default)]
pub(crate) struct PointerBridgeState {
    pub(crate) editor: PointerSelectionState,
    pub(super) shift_held: bool,
    pub(super) ctrl_held: bool,
    pub(super) alt_held: bool,
    terminal_dragging: bool,
    terminal_capture_view_raw: Option<u64>,
    terminal_visible_rows: usize,
    term_divider_drag: Option<wheel_route::TermDividerDrag>,
    middle_down_tab: Option<u64>,
}
impl PointerBridgeState {
    /// Creates an idle pointer bridge state.
    pub(crate) fn new() -> Self {
        Self {
            terminal_visible_rows: 24,
            ..Self::default()
        }
    }
}
/// Returns the active editor view raw id, if a tab is open.
fn active_view_raw(state: &WorkbenchState) -> Option<u64> {
    state
        .controller
        .try_borrow()
        .ok()
        .and_then(|controller| controller.active_view_id())
        .map(|view| view.raw())
}
/// Cancels editor/terminal capture when a tab switch changes the active view owner.
fn reconcile_capture_owner(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
) -> Option<CaptureRequest> {
    let mut released = None;
    if super::editor::pointer::state::capture_owner_changed(state, &bridge.editor) {
        let cap = session::cancel_capture_if_view_changed(state, &mut bridge.editor);
        if cap == CaptureRequest::Release {
            released = Some(CaptureRequest::Release);
        }
    }
    if bridge.terminal_dragging && bridge.terminal_capture_view_raw != active_view_raw(state) {
        bridge.terminal_dragging = false;
        bridge.terminal_capture_view_raw = None;
        let _ = clear_terminal_selection(state);
        released = Some(CaptureRequest::Release);
    }
    released
}
/// Cancels any active pointer capture on `Escape` before normal overlay/key routing.
fn cancel_capture_on_escape(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
) -> Option<CaptureRequest> {
    if !bridge.editor.has_active_capture() && !bridge.terminal_dragging {
        return None;
    }
    let mut release = false;
    if bridge.terminal_dragging {
        bridge.terminal_dragging = false;
        bridge.terminal_capture_view_raw = None;
        let _ = clear_terminal_selection(state);
        release = true;
    }
    let (cancelled, cap) = handle_pointer_cancel_escape(state, &mut bridge.editor);
    if cancelled || cap == CaptureRequest::Release {
        release = true;
    }
    session::sync_scroll_mirrors(state, &mut bridge.editor);
    release.then_some(CaptureRequest::Release)
}
/// Routes one platform event with committed-frame `EventCtx` geometry and IME tracking.
#[allow(
    clippy::too_many_lines,
    reason = "Flat event dispatch with early unified input routing and overlay geometry gates"
)]
pub(crate) fn handle_event_with_ctx(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    last_ime_area: &mut Option<Rect<Px>>,
    event: &PlatformEvent,
    ctx: &EventCtx<'_>,
    now_ms: u64,
) -> (bool, CaptureRequest) {
    let owner_capture = reconcile_capture_owner(state, bridge);
    if let PlatformEvent::KeyInput { virtual_key: 0x1B, pressed: true, .. } = event
        && let Some(cap) = cancel_capture_on_escape(state, bridge)
    {
        return (true, cap);
    }
    if matches!(event, PlatformEvent::KeyInput { pressed: true, .. }) { state.w10.tooltip.dismiss(); }
    if matches!(
        event,
        PlatformEvent::KeyInput { .. } | PlatformEvent::TextInput { .. }
            | PlatformEvent::ImeComposition { .. } | PlatformEvent::ImeCompositionUpdate { .. }
    ) {
        let (rebuild, capture) = super::pointer_input::handle_input_event_routed(state, bridge, event, ctx);
        let ctrl_hover = matches!(event, PlatformEvent::KeyInput { virtual_key: 0x11 | 0xA2 | 0xA3, .. })
            && super::editor::hover::handle_event(state, bridge.ctrl_held, event, ctx).0;
        let term_hover = super::pointer_terminal::sync_hover_for_event(state, ctx, event, bridge.ctrl_held);
        let changed_owner = reconcile_capture_owner(state, bridge);
        session::sync_scroll_mirrors(state, &mut bridge.editor);
        if state.window_id.is_defined() {
            super::ime_area::sync_ime_cursor_area(state, ctx, state.window_id, last_ime_area);
        }
        let capture = if changed_owner.is_some() || owner_capture.is_some() { CaptureRequest::Release } else { capture };
        return (rebuild || ctrl_hover || term_hover || changed_owner.is_some(), capture);
    }
    let overlay_changed = super::notification_pointer::sync_notification_overlay_pointer(state, event, ctx);
    let (link_changed, link_consumed) = super::editor::hover::handle_event(state, bridge.ctrl_held, event, ctx);
    let link_changed = link_changed || (!link_consumed && super::pointer_terminal::sync_hover_for_event(state, ctx, event, bridge.ctrl_held));
    if link_consumed { return (true, CaptureRequest::Keep); }
    let down = matches!(event, PlatformEvent::PointerButton { button: PointerButton::Primary, pressed: true, .. });
    let had_tip = down && state.w10.tooltip.current_target().is_some();
    let mut tip_gone = false;
    if let Some((rebuild, cap)) = super::chrome_shortcuts::try_handle_w10_event(state, Some(ctx), event) {
        let reset = state.w10.splitter_drag.take_pending_reset().is_some_and(|p| { state.w10.layout_prefs = p; true });
        // Tooltip dismissal on primary press must mark redraw without swallowing the click.
        if down && had_tip && cap == CaptureRequest::Keep && state.w10.splitter_drag.active_drag().is_none() {
            tip_gone = rebuild || reset;
        } else {
            session::sync_scroll_mirrors(state, &mut bridge.editor);
            return (rebuild || reset || link_changed || overlay_changed, cap);
        }
    }
    let overlay_changed = overlay_changed || tip_gone;
    let w10_idle = matches!(event, PlatformEvent::IdleTimeout | PlatformEvent::WakeRequested)
        && super::chrome_shortcuts::poll_w10_idle(state)
        || matches!(event, PlatformEvent::IdleTimeout)
            && (wheel_route::poll_explorer_drag_idle(state, ctx)
                || session::poll_wheel_inertia(state, &mut bridge.editor, now_ms)
                || session::poll_edge_scroll(state, &mut bridge.editor, ctx, now_ms));
    if let Some(handled) = super::diff_lsp_events::try_handle_w9_event(state, Some(ctx), event, bridge.shift_held) {
        session::sync_scroll_mirrors(state, &mut bridge.editor);
        return (handled || w10_idle || link_changed || overlay_changed, CaptureRequest::Keep);
    }
    if let Some(handled) = super::dialog_events::try_handle_w8_event(state, event) {
        session::sync_scroll_mirrors(state, &mut bridge.editor);
        return (handled || w10_idle || link_changed || overlay_changed, CaptureRequest::Keep);
    }
    let mut capture = CaptureRequest::Keep;
    let rebuild = match event {
        PlatformEvent::PointerButton { button: PointerButton::Primary, pressed: true, position, .. } if !super::has_blocking_overlay(state) => {
            if keep_open_menu_card_on_primary_down(state, ctx, *position) { return (false, CaptureRequest::Keep); }
            state.shell.w6.editor_context_menu = None;
            let _ = crate::workbench_app::emit::overlays::gutter_menu::close_gutter_menu(state);
            let closed_blame = crate::workbench_app::emit::overlays::blame_popover::handle_outside_primary_down(state, ctx, *position);
            handle_primary_down(state, bridge, ctx, now_ms, *position, &mut capture) || closed_blame
        }
        PlatformEvent::PointerButton { button: PointerButton::Secondary, pressed: true, position, .. } if !super::has_blocking_overlay(state) && !super::notification_pointer::pointer_over_notification_overlay(ctx, *position) => {
            state.shell.w6.last_pointer_pos = Some(*position); super::pointer_terminal::record_terminal_secondary_anchor(state, ctx, *position);
            handle_editor_secondary_down(state, ctx, *position, &visible_editor_line_numbers(state))
        }
        PlatformEvent::PointerMoved { position, .. } => {
            handle_pointer_moved(state, bridge, ctx, now_ms, *position, &mut capture)
        }
        PlatformEvent::PointerButton { button: PointerButton::Primary, pressed: false, position, .. } => handle_primary_up(state, bridge, ctx, *position, &mut capture),
        PlatformEvent::PointerButton { button: PointerButton::Middle, pressed: true, position, .. } if !super::has_blocking_overlay(state) => {
            bridge.middle_down_tab = resolve_tab_hit(state, ctx, *position);
            bridge.middle_down_tab.is_some()
        }
        PlatformEvent::PointerButton { button: PointerButton::Middle, pressed: false, position, .. } => {
            bridge.middle_down_tab.take().filter(|&id| resolve_tab_hit(state, ctx, *position) == Some(id))
                .is_some_and(|id| super::tabs::handle_middle_click_close(state, kode_core::services::ViewId::new(id)))
        }
        PlatformEvent::PointerCaptureLost { .. }
        | PlatformEvent::Focused { focused: false, .. } => {
            *last_ime_area = None;
            handle_capture_lost_or_blur(state, bridge, event, &mut capture)
        }
        PlatformEvent::Focused { focused: true, .. } => {
            *last_ime_area = None;
            false
        }
        PlatformEvent::PointerWheel { delta, .. } if !super::has_blocking_overlay(state) => {
            wheel_route::handle_wheel(state, bridge, ctx, delta.x.0, delta.y.0, now_ms)
        }
        _ => super::handle_platform_event_without_w9(state, event),
    };
    session::sync_scroll_mirrors(state, &mut bridge.editor);
    if owner_capture.is_some() && capture == CaptureRequest::Keep {
        capture = CaptureRequest::Release;
    }
    if state.window_id.is_defined() {
        super::ime_area::sync_ime_cursor_area(state, ctx, state.window_id, last_ime_area);
    }
    (
        rebuild || w10_idle || link_changed || overlay_changed || owner_capture.is_some(),
        capture,
    )
}
/// Routes key, text, and IME events through the single unified input entry.
/// Clears transient pointer gestures on blur and delegates non-input cleanup.
fn handle_capture_lost_or_blur(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    event: &PlatformEvent,
    capture: &mut CaptureRequest,
) -> bool {
    bridge.shift_held = false;
    bridge.ctrl_held = false;
    bridge.alt_held = false;
    bridge.middle_down_tab = None;
    ime::clear_ime_state(state, Some(&mut bridge.editor));
    let (w10_rebuild, w10_cap) = super::chrome_shortcuts::cancel_w10_on_blur(state);
    let ed_cap = handle_pointer_cancel_or_blur(state, &mut bridge.editor);
    bridge.editor.capture_view_raw = None;
    bridge.terminal_dragging = false;
    bridge.terminal_capture_view_raw = None;
    bridge.term_divider_drag = None;
    let term_cap = clear_terminal_drag(state, bridge);
    session::sync_scroll_mirrors(state, &mut bridge.editor);
    *capture = if [w10_cap, ed_cap, term_cap].contains(&CaptureRequest::Release) {
        CaptureRequest::Release
    } else {
        CaptureRequest::Keep
    };
    let base = super::handle_platform_event_without_w9(state, event);
    base || w10_rebuild || *capture != CaptureRequest::Keep
}
/// Routes primary pointer down into the Find bar, terminal drag, or editor caret selection.
fn handle_primary_down(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    ctx: &EventCtx<'_>,
    now_ms: u64,
    position: Point<Px>,
    capture: &mut CaptureRequest,
) -> bool {
    let canceled_rename = super::pointer_terminal::cancel_rename_if_outside(state, ctx, position);
    if super::routing::focus_find_bar_from_pointer(state, ctx, position) {
        return true;
    }
    if super::notification_pointer::pointer_over_notification_overlay(ctx, position) { return canceled_rename; }
    if wheel_route::try_handle_terminal_divider_down(state, bridge, ctx, position) {
        *capture = CaptureRequest::Start; return true;
    }
    if let Some((row_idx, col, visible_rows)) = resolve_terminal_hit(state, ctx, position) {
        state.shell.active_input = ActiveInput::Terminal;
        if bridge.ctrl_held
            && try_open_terminal_link(state, ctx, position, row_idx, col, visible_rows)
        {
            return true;
        }
        bridge.terminal_dragging = true;
        bridge.terminal_capture_view_raw = active_view_raw(state);
        bridge.terminal_visible_rows = visible_rows;
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            *capture = c
                .terminal_slot_mut()
                .begin_selection_drag(row_idx, col, visible_rows);
        }
        return true;
    }
    if !super::has_blocking_overlay(state) && editor_document_active(state) {
        if let Some(sb_cap) =
            scrollbar::handle_scrollbar_down(state, &mut bridge.editor, ctx, position)
        {
            state.shell.focus_editor();
            *capture = sb_cap;
            return true;
        }
        if let Some(sp_cap) = wheel_route::try_handle_split_pane_down(state, bridge, ctx, now_ms, position) {
            *capture = sp_cap; return true;
        }
        crate::workbench_app::emit::overlays::blame_popover::record_pointer_down_handled_line(0);
        if crate::workbench_app::emit::editor::blame_gutter::try_handle_blame_primary_click(state, ctx, position) { return true; }
        let visible = visible_editor_line_numbers(state);
        if crate::workbench_app::emit::editor::gutter_diff_popup::is_git_hunk_bar_hit(state, ctx, position, &visible) { return canceled_rename; }
        let target = resolve_pointer_target_with_state(state, ctx, position, &visible);
        return try_editor_primary_target(state, bridge, now_ms, position, target, capture)
            || canceled_rename;
    }
    canceled_rename
}

/// Applies an already-resolved primary-click target inside the editor after transferring focus.
///
/// A miss (`Outside`) leaves every focus owner untouched so clicks on blank chrome or the
/// Explorer never steal keyboard focus into the editor. On a real hit the editor becomes the
/// active input before the caret/drag gesture runs, guaranteeing `editor_owns_input` holds for
/// the follow-up gesture even when the Explorer or a terminal previously owned focus.
pub(crate) fn try_editor_primary_target(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    now_ms: u64,
    position: Point<Px>,
    target: super::editor::EditorPointerTarget,
    capture: &mut CaptureRequest,
) -> bool {
    if matches!(target, super::editor::EditorPointerTarget::Outside) {
        return false;
    }
    state.shell.focus_editor();
    let p7_mods = session::PointerModKeys {
        shift: bridge.shift_held,
        ctrl: bridge.ctrl_held,
        alt: bridge.alt_held,
    };
    if let Some(c) =
        session::try_p7_primary_down(state, &mut bridge.editor, now_ms, position, p7_mods, target)
    {
        if c == CaptureRequest::Start {
            session::mark_capture_owner(state, &mut bridge.editor);
        }
        session::sync_scroll_mirrors(state, &mut bridge.editor);
        *capture = c;
        return true;
    }
    let mods = kode_editor::selection_gesture::PointerGestureModifiers {
        shift: bridge.shift_held,
        alt: bridge.alt_held,
    };
    *capture =
        handle_pointer_down_with_mods(state, &mut bridge.editor, now_ms, position, mods, target);
    session::sync_scroll_mirrors(state, &mut bridge.editor);
    true
}
/// Extends active terminal or editor drag selection on pointer movement.
fn handle_pointer_moved(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    ctx: &EventCtx<'_>,
    now_ms: u64,
    position: Point<Px>,
    capture: &mut CaptureRequest,
) -> bool {
    state.shell.w6.last_pointer_pos = Some(position);
    wheel_route::sync_settings_dropdown_rects(state, ctx);
    super::wheel::track_hover_region_from_ctx(state, ctx, position);
    session::update_tab_width_lock_on_move(state, ctx, position);
    if wheel_route::update_explorer_drag_move(state, bridge, position) { return true; }
    if bridge.editor.scrollbar_drag.is_some() { *capture = scrollbar::handle_scrollbar_move(state, &mut bridge.editor, position); return true; }
    if let Some(drag) = bridge.term_divider_drag {
        *capture = CaptureRequest::Keep; return wheel_route::handle_terminal_divider_move(state, drag, position);
    }
    if bridge.terminal_dragging {
        if let Some((row_idx, col, visible_rows)) = resolve_terminal_hit(state, ctx, position)
            && let Ok(mut controller) = state.controller.try_borrow_mut()
        {
            *capture = controller.terminal_slot_mut().update_selection_drag(row_idx, col, visible_rows);
        }
        return true;
    }
    if bridge.editor.column_selection.is_some() || bridge.editor.move_text_drag.is_some() {
        let visible = visible_editor_line_numbers(state);
        let target = resolve_pointer_target_with_state(state, ctx, position, &visible);
        if let Some(c) = session::try_p7_pointer_move(state, &mut bridge.editor, position, target) {
            *capture = c;
            return true;
        }
    }
    if bridge.editor.active_drag().is_some() {
        let visible = visible_editor_line_numbers(state);
        let target = resolve_pointer_target_with_state(state, ctx, position, &visible);
        let bounds = ctx.node_bounds(LocalNodeKey::semantic(EDITOR_SURFACE_KEY));
        *capture = handle_pointer_move(state, &mut bridge.editor, now_ms, position, target, bounds);
        return true;
    }
    false
}
/// Finishes active terminal or editor drag selection and releases pointer capture.
fn handle_primary_up(state: &mut WorkbenchState, bridge: &mut PointerBridgeState, ctx: &EventCtx<'_>, position: Point<Px>, capture: &mut CaptureRequest) -> bool {
    if bridge.term_divider_drag.take().is_some() { *capture = CaptureRequest::Release; return true; }
    if bridge.terminal_dragging {
        bridge.terminal_dragging = false;
        bridge.terminal_capture_view_raw = None;
        let (row_idx, col, visible_rows) = resolve_terminal_hit(state, ctx, position).unwrap_or((
            0,
            0,
            bridge.terminal_visible_rows,
        ));
        let mut copied = None;
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            *capture = c
                .terminal_slot_mut()
                .end_selection_drag(row_idx, col, visible_rows);
            // Copy-on-select mirrors terminal/xterm ergonomics when drag completes non-empty.
            copied = c.terminal_slot().selected_text();
        }
        if let Some(text) = copied {
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
        }
        return true;
    }
    if bridge.editor.scrollbar_drag.is_some() {
        *capture = scrollbar::handle_scrollbar_up(&mut bridge.editor);
        return true;
    }
    if let Some(c) = session::try_p7_pointer_up(state, &mut bridge.editor, bridge.ctrl_held) {
        if !bridge.editor.has_active_capture() {
            bridge.editor.capture_view_raw = None;
        }
        *capture = c;
        return true;
    }
    if bridge.editor.active_drag().is_some() {
        *capture = handle_pointer_up(state, &mut bridge.editor);
        bridge.editor.capture_view_raw = None;
        return true;
    }
    false
}
/// Cancels any active terminal selection drag on blur or capture loss.
fn clear_terminal_drag(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
) -> CaptureRequest {
    if !bridge.terminal_dragging {
        return CaptureRequest::Keep;
    }
    bridge.terminal_dragging = false;
    bridge.terminal_capture_view_raw = None;
    clear_terminal_selection(state)
}
/// Clears terminal selection and always requests capture release for a cancelled drag.
fn clear_terminal_selection(state: &mut WorkbenchState) -> CaptureRequest {
    state
        .controller
        .try_borrow_mut()
        .map_or(CaptureRequest::Release, |mut controller| {
            controller.terminal_slot_mut().clear_selection()
        })
}
#[cfg(test)]
pub(super) use super::pointer_input::{handle_key_event_for_test, handle_text_with_ime_for_test};
#[cfg(test)]
#[path = "tests_pointer_bridge.rs"]
mod tests_pointer_bridge;
