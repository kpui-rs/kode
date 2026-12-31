// @author kongweiguang
#![deny(unsafe_code)]

//! Two-stage `disjoint + pending` multi-cursor helpers, scroll-session sync, wheel inertia,
//! continuous edge auto-scroll, and keyboard pointer interception.

use kode_editor::selection_gesture::{
    ClickGranularity, EditorPointerSession, PointerGestureModifiers,
};
use kpui::prelude::CaptureRequest;

use super::PointerSelectionState;
use crate::workbench_app::messages::WorkbenchState;

pub(crate) use super::p7_gesture::{
    PointerModKeys, try_p7_pointer_move, try_p7_pointer_up, try_p7_primary_down,
};

/// Snapshot of committed primary selection and caret captured before starting a drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CommittedSelectionSnapshot {
    pub(crate) offset: u64,
    pub(crate) selection_anchor: Option<u64>,
}

/// Synchronizes `pointer.secondary_carets` into `state.shell.w6` for multi-cursor rendering.
pub(crate) fn sync_secondary_carets_to_shell(
    state: &mut WorkbenchState,
    pointer: &PointerSelectionState,
) {
    state.shell.w6.editor_extra_carets = pointer.secondary_carets.clone();
    state.shell.w6.multi_cursor_count = 1 + pointer.secondary_carets.len();
}

/// Clears all `Alt+Click` secondary carets and column fills from pointer and rendered shell state.
pub(crate) fn clear_secondary_carets(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
) {
    if !pointer.secondary_carets.is_empty()
        || !state.shell.w6.editor_extra_carets.is_empty()
        || !state.shell.w6.editor_extra_selections.is_empty()
    {
        pointer.secondary_carets.clear();
        state.shell.w6.editor_extra_carets.clear();
        state.shell.w6.editor_extra_selections.clear();
        state.shell.w6.multi_cursor_count = 1;
    }
}

/// Toggles a secondary document-byte caret (`Alt+Click`) while preventing duplication with the
/// primary caret.
pub(crate) fn toggle_alt_click_caret(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    byte_offset: u64,
) {
    // Escape unwinds shell.w6 without calling into PointerBridgeState; reconcile before toggling
    // so a previously collapsed secondary caret is never resurrected on the next Alt+Click.
    if state.shell.w6.editor_extra_carets.is_empty() && !pointer.secondary_carets.is_empty() {
        pointer.secondary_carets.clear();
    }
    let mc_proj = state.controller.try_borrow_mut().ok().and_then(|mut c| {
        c.ensure_active_selection_set(&pointer.secondary_carets, &state.shell.w6.editor_extra_selections);
        c.toggle_cursor_mc(byte_offset).ok()
    });
    if let Some(proj) = mc_proj {
        pointer.secondary_carets = proj.extra_carets.clone();
        state.shell.w6.multi_cursor_count = proj.count.max(1);
        state.shell.w6.editor_extra_carets = proj.extra_carets;
        state.shell.w6.editor_extra_selections = proj.extra_selections;
        return;
    }
    let primary_offset = state.controller.try_borrow().ok().map_or(0, |c| c.active_view_state().offset);
    if byte_offset == primary_offset { return; }
    if let Some(pos) = pointer.secondary_carets.iter().position(|&off| off == byte_offset) {
        pointer.secondary_carets.remove(pos);
    } else {
        pointer.secondary_carets.push(byte_offset);
        pointer.secondary_carets.sort_unstable();
        pointer.secondary_carets.dedup();
    }
    sync_secondary_carets_to_shell(state, pointer);
}

/// Initializes `pointer.session` for one in-flight drag, keeping `disjoint` isolated from
/// `pending` preview until commit.
pub(crate) fn begin_pending_session(
    pointer: &mut PointerSelectionState,
    line_text: &str,
    local_byte: usize,
    click_count: u8,
    mods: PointerGestureModifiers,
) {
    let mut session = EditorPointerSession::new(local_byte.min(line_text.len()));
    session.pointer_down(
        line_text,
        local_byte,
        click_count,
        PointerGestureModifiers {
            shift: mods.shift,
            alt: false,
        },
    );
    pointer.session = session;
}

/// Updates the active pending drag session with a new local byte offset.
pub(crate) fn update_pending_session(
    pointer: &mut PointerSelectionState,
    line_text: &str,
    local_byte: usize,
) {
    let _ = pointer.session.pointer_move(line_text, local_byte);
}

/// Commits the active pending drag into `disjoint` on pointer release.
pub(crate) fn commit_pending_session(pointer: &mut PointerSelectionState) {
    let _ = pointer.session.pointer_up("");
}

/// Maps `ClickGranularity` cleanly into the controller's drag granularity discriminant.
pub(crate) const fn granularity_code(granularity: ClickGranularity) -> u8 {
    match granularity {
        ClickGranularity::Grapheme => 0,
        ClickGranularity::Word => 1,
        ClickGranularity::Line => 2,
    }
}

/// Mirrors the controller's authoritative per-view scroll value into legacy pointer/shell caches.
pub(crate) fn sync_scroll_mirrors(state: &mut WorkbenchState, pointer: &mut PointerSelectionState) {
    let Ok(controller) = state.controller.try_borrow() else {
        return;
    };
    let view = controller.active_view_state();
    pointer.scroll_sub_line_px = view.scroll_sub_line_px;
    state.shell.editor_scroll_line = view.scroll_line;
    state.shell.w6.editor_scroll_sub_line_px = view.scroll_sub_line_px;
}

/// Records the current active view as the capture owner when a pointer gesture starts.
pub(crate) fn mark_capture_owner(state: &WorkbenchState, pointer: &mut PointerSelectionState) {
    pointer.capture_view_raw = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|controller| controller.active_view_id())
        .map(|view| view.raw());
}

/// Cancels pointer capture if the active tab changed while a gesture owned implicit capture.
pub(crate) fn cancel_capture_if_view_changed(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
) -> CaptureRequest {
    if !super::state::capture_owner_changed(state, pointer) {
        return CaptureRequest::Keep;
    }
    state.shell.w6.editor_dragging = false;
    let _ = super::p7_gesture::cancel_p7_gesture(state, pointer);
    let cap = pointer.cancel_on_ime_or_blur();
    pointer.capture_view_raw = None;
    cap
}

/// Tracks tab-rail exit to release `locked_tab_width_px` once the pointer leaves the rail.
pub(crate) fn update_tab_width_lock_on_move(
    state: &mut WorkbenchState,
    ctx: &kpui::prelude::EventCtx<'_>,
    pos: kpui::prelude::Point<kpui::prelude::Px>,
) {
    if state.shell.w6.tabs_ui.scroll.locked_tab_width_px.is_none() {
        return;
    }
    let key = kpui::prelude::LocalNodeKey::semantic(kpui::prelude::NodeKey::from_str(
        "kode/editor/tabbar",
    ));
    let inside = ctx.node_bounds(key).is_some_and(|r| {
        pos.x.0 >= r.origin.x.0
            && pos.x.0 < r.origin.x.0 + r.size.width.0
            && pos.y.0 >= r.origin.y.0
            && pos.y.0 < r.origin.y.0 + r.size.height.0
    });
    if !inside {
        state.shell.w6.tabs_ui.scroll.unlock_width_on_exit();
    }
}

/// Tracks modifier keys (`Shift`/`Alt`), `Escape` pending-drag cancel, and sticky `RowXLayout`
/// vertical navigation (`Up`/`Down`/`Shift+Up`/`Shift+Down`) for the pointer bridge.
pub(crate) fn intercept_editor_key(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    virtual_key: u32,
    modifiers: u16,
    mods: PointerGestureModifiers,
) -> Option<(bool, CaptureRequest)> {
    const VK_ESCAPE: u32 = 0x1B;
    const VK_LEFT: u32 = 0x25;
    const VK_UP: u32 = 0x26;
    const VK_RIGHT: u32 = 0x27;
    const VK_DOWN: u32 = 0x28;
    const VK_HOME: u32 = 0x24;
    const VK_END: u32 = 0x23;
    // Canonical PlatformEvent::KeyInput::modifiers bitmask (SHIFT=1, CTRL=2, ALT=4).
    const MOD_SHIFT: u16 = 0x01;
    const MOD_CONTROL: u16 = 0x02;
    const MOD_ALT: u16 = 0x04;
    if virtual_key == VK_ESCAPE {
        let (cancelled, cap) = super::handle_pointer_cancel_escape(state, pointer);
        if cancelled {
            return Some((true, cap));
        }
        return None;
    }
    if matches!(virtual_key, VK_LEFT | VK_RIGHT | VK_HOME | VK_END) {
        pointer.reset_preferred_x();
        state.shell.w6.editor_preferred_x_px = None;
        return None;
    }
    let only_optional_shift = (modifiers & (MOD_CONTROL | MOD_ALT)) == 0 && !mods.alt;
    if only_optional_shift
        && matches!(virtual_key, VK_UP | VK_DOWN)
        && crate::workbench_app::input::filter::editor_owns_input(state)
    {
        let extend = mods.shift || (modifiers & MOD_SHIFT) != 0;
        let delta = if virtual_key == VK_UP { -1 } else { 1 };
        let wrap_cols = state.shell.settings.word_wrap.then(|| {
            crate::workbench_app::emit::editor_columns_for(
                state.shell.viewport_width,
                crate::workbench_app::shell_state::SideDockVisibility {
                    left: state.shell.left.open,
                    right: state.shell.right.open,
                },
            )
        });
        if let Ok(mut controller) = state.controller.try_borrow_mut() {
            let metrics = controller.editor_row_metrics(wrap_cols);
            controller.move_or_extend_vertical_with_goal(
                delta,
                extend,
                metrics,
                &mut pointer.preferred_x_px,
            );
            state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
            state.shell.w6.editor_preferred_x_px = pointer.preferred_x_px;
        }
        return Some((true, CaptureRequest::Keep));
    }
    None
}

/// Applies smooth `f64` wheel/touchpad delta, time-based inertia, and reversal cancellation.
pub(crate) fn try_smooth_editor_wheel(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    ctx: &kpui::prelude::EventCtx<'_>,
    delta_y: f32,
    now_ms: u64,
) -> Option<bool> {
    if !delta_y.is_finite() || delta_y == 0.0 {
        return None;
    }
    let diff_active = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.is_diff_toolbar_active());
    let has_preview = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.has_preview_snapshot());
    let hovered_pos = ctx
        .last_pointer_position()
        .or(state.shell.w6.last_pointer_pos);
    // In Markdown Split mode, hovering the right preview pane must scroll Preview, not Source.
    if hovered_pos.is_some_and(|p| crate::workbench_app::input::wheel::is_pointer_over_preview(ctx, p)) {
        return None;
    }
    let region = hovered_pos
        .map(|pos| crate::workbench_app::input::wheel::resolve_scroll_region_from_ctx(&state.shell, ctx, pos, diff_active))
        .unwrap_or_else(|| match state.shell.active_center_surface(crate::workbench_app::shell_state::CenterSurfaceInputs { diff_active, has_preview_snapshot: has_preview }) {
            crate::workbench_app::shell_state::ActiveCenterSurface::Diff => crate::workbench_app::shell_state::ScrollRegion::Diff,
            _ => crate::workbench_app::shell_state::ScrollRegion::Editor,
        });
    if region != crate::workbench_app::shell_state::ScrollRegion::Editor
        || state.shell.active_center_surface(crate::workbench_app::shell_state::CenterSurfaceInputs { diff_active, has_preview_snapshot: has_preview })
            == crate::workbench_app::shell_state::ActiveCenterSurface::Preview
    {
        return None;
    }
    let row_h = state
        .controller
        .try_borrow()
        .ok()
        .map_or(20.0, |c| f64::from(c.editor_row_height_px()));
    let dy_px = super::wheel_inertia::smooth_wheel_delta_px(delta_y, row_h);
    if dy_px == 0.0 {
        return None;
    }
    let continuous = pointer.inertia.is_continuous(delta_y, now_ms);
    if continuous {
        // Touchpad/OS inertial events already carry precision momentum; never add synthetic carry.
        pointer.inertia.cancel();
    } else {
        if pointer.inertia.is_active() && pointer.inertia.direction() != dy_px.signum() {
            pointer.inertia.cancel();
        }
        pointer.inertia.add_impulse(dy_px, now_ms);
    }
    let visible = state.controller.try_borrow().ok().map_or(1, |c| c.visible_lines_count().max(1));
    let (changed, _) = scroll_active_for_mode(state, dy_px, visible);
    if !changed {
        pointer.inertia.cancel();
    }
    sync_scroll_mirrors(state, pointer);
    Some(changed)
}

/// Scrolls using visual row metrics when `word_wrap` is enabled, or physical rows otherwise.
fn scroll_active_for_mode(state: &WorkbenchState, dy_px: f64, visible: u64) -> (bool, f64) {
    let wrap_cols = state.shell.settings.word_wrap.then(|| {
        crate::workbench_app::emit::editor_columns_for(
            state.shell.viewport_width,
            crate::workbench_app::shell_state::SideDockVisibility {
                left: state.shell.left.open,
                right: state.shell.right.open,
            },
        )
    });
    let tab_width = usize::from(state.shell.settings.tab_size.max(1));
    let Ok(mut c) = state.controller.try_borrow_mut() else { return (false, 0.0); };
    let res = if wrap_cols.is_some() { c.scroll_active_by_px_for_wrap(dy_px, visible, wrap_cols, tab_width) }
    else { c.scroll_active_by_px(dy_px, visible) };
    if res.0 && !state.shell.preview_active { let _ = c.sync_preview_from_source(); }
    res
}

/// Advances inertial editor wheel scrolling on `IdleTimeout` ticks, stopping cleanly at EOF/BOF.
pub(crate) fn poll_wheel_inertia(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    now_ms: u64,
) -> bool {
    if !pointer.inertia.is_active() {
        return false;
    }
    let dy_px = pointer.inertia.step(now_ms);
    if dy_px == 0.0 {
        return false;
    }
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let visible = controller.visible_lines_count().max(1);
    let (changed, _) = controller.scroll_active_by_px(dy_px, visible);
    if !changed {
        pointer.inertia.cancel();
    } else if !state.shell.preview_active {
        let _ = controller.sync_preview_from_source();
    }
    drop(controller);
    sync_scroll_mirrors(state, pointer);
    changed
}

/// Advances viewport-edge auto-scroll during `IdleTimeout` while drag pointer sits motionless.
#[allow(
    clippy::too_many_lines,
    reason = "keeps edge-scroll retargeting linear and auditable"
)]
pub(crate) fn poll_edge_scroll(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    ctx: &kpui::prelude::EventCtx<'_>,
    now_ms: u64,
) -> bool {
    if !pointer.is_dragging_any() {
        return false;
    }
    let Some(pt) = state.shell.w6.last_pointer_pos else {
        return false;
    };
    let Some(bounds) = ctx.node_bounds(kpui::prelude::LocalNodeKey::semantic(
        super::EDITOR_SURFACE_KEY,
    )) else {
        return false;
    };
    let row_h = state
        .controller
        .try_borrow()
        .ok()
        .map_or(20.0, |c| c.editor_row_height_px());
    let delta_px = pointer.edge_scroll_delta_px(
        now_ms,
        pt.y.0,
        bounds.origin.y.0,
        bounds.origin.y.0 + bounds.size.height.0,
        row_h,
    );
    if delta_px == 0.0 {
        return false;
    }
    let Some((mode, anchor_range)) = pointer.active_drag() else {
        return false;
    };
    let visible_lines = state
        .controller
        .try_borrow()
        .ok()
        .map_or(24, |c| c.visible_lines_count().max(1));
    let visible: Vec<u64> = {
        let Ok(controller) = state.controller.try_borrow() else {
            return false;
        };
        let total = controller.active_line_count();
        let start = controller
            .active_view_state()
            .scroll_line
            .min(total.saturating_sub(1));
        (start..total.min(start.saturating_add(visible_lines)))
            .map(|line| line.saturating_add(1))
            .collect()
    };
    let old_target = super::resolve_pointer_target_with_state(state, ctx, pt, &visible);
    let old_state = {
        let Ok(controller) = state.controller.try_borrow() else {
            return false;
        };
        controller.active_view_state()
    };
    let changed = {
        let Ok(mut controller) = state.controller.try_borrow_mut() else {
            return false;
        };
        let row_h_f64 = f64::from(row_h);
        let old_top = old_state.scroll_line as f64 * row_h_f64 + old_state.scroll_sub_line_px;
        let (changed, _) = controller.scroll_active_by_px(delta_px, visible_lines);
        let new_state = controller.active_view_state();
        let new_top = new_state.scroll_line as f64 * row_h_f64 + new_state.scroll_sub_line_px;
        drop(controller);
        if changed {
            let line_shift = ((new_top - old_top) / row_h_f64).floor() as i64;
            let retarget = match old_target {
                super::EditorPointerTarget::CodeLine {
                    line_number,
                    rel_x_px,
                    seg_idx,
                    ..
                } => {
                    let next_line = (line_number as i64 + line_shift).max(1) as u64;
                    super::EditorPointerTarget::CodeLine {
                        line_number: next_line,
                        byte_in_line: None,
                        rel_x_px,
                        seg_idx,
                    }
                }
                other => other,
            };
            if let Some(byte_offset) = super::resolve_doc_byte(state, retarget)
                && let Ok(mut controller) = state.controller.try_borrow_mut()
            {
                update_pending_session(pointer, "", byte_offset as usize);
                controller.extend_drag_selection_by_mode(byte_offset, mode.code(), anchor_range);
            }
        }
        changed
    };
    if changed {
        sync_scroll_mirrors(state, pointer);
    }
    changed
}

/// Restores the committed selection snapshot captured before an in-flight drag when cancelled
/// by `Escape` or `PointerCaptureLost`.
pub(crate) fn restore_pre_drag_snapshot(
    state: &mut WorkbenchState,
    snapshot: CommittedSelectionSnapshot,
) {
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        if let Some(anchor) = snapshot.selection_anchor {
            controller.select_byte_range(anchor, snapshot.offset);
        } else {
            controller.place_cursor_at_byte(snapshot.offset, false);
        }
        state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
        state.shell.w6.editor_scroll_sub_line_px =
            controller.active_view_state().scroll_sub_line_px;
    }
}
