// @author kongweiguang
#![deny(unsafe_code)]

//! Zed-style `disjoint + pending` multi-cursor and drag-cancel helpers backing
//! `input/editor/pointer.rs` (`WP-ED-1a` live wiring).

use kode_editor::selection_gesture::{
    ClickGranularity, EditorPointerSession, PointerGestureModifiers,
};

use super::PointerSelectionState;
use crate::workbench_app::messages::WorkbenchState;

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

/// Clears all `Alt+Click` secondary carets from both pointer state and rendered shell state.
pub(crate) fn clear_secondary_carets(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
) {
    if !pointer.secondary_carets.is_empty() || !state.shell.w6.editor_extra_carets.is_empty() {
        pointer.secondary_carets.clear();
        state.shell.w6.editor_extra_carets.clear();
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
    let primary_offset = state
        .controller
        .try_borrow()
        .ok()
        .map_or(0, |c| c.active_view_state().offset);
    if byte_offset == primary_offset {
        return;
    }
    if let Some(pos) = pointer
        .secondary_carets
        .iter()
        .position(|&off| off == byte_offset)
    {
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
) -> Option<(bool, kpui::prelude::CaptureRequest)> {
    const VK_ESCAPE: u32 = 0x1B;
    const VK_LEFT: u32 = 0x25;
    const VK_UP: u32 = 0x26;
    const VK_RIGHT: u32 = 0x27;
    const VK_DOWN: u32 = 0x28;
    const VK_HOME: u32 = 0x24;
    const VK_END: u32 = 0x23;
    const MOD_SHIFT: u16 = 0x02;
    const MOD_CONTROL: u16 = 0x01;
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
        return Some((true, kpui::prelude::CaptureRequest::Keep));
    }
    None
}

/// Applies smooth `f64` `ScrollAnchor` pixel delta when the hovered region is the code editor.
pub(crate) fn try_smooth_editor_wheel(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    ctx: &kpui::prelude::EventCtx<'_>,
    delta_y: f32,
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
    let region = ctx
        .last_pointer_position()
        .or(state.shell.w6.last_pointer_pos)
        .map(|pos| {
            crate::workbench_app::input::wheel::resolve_scroll_region_from_ctx(
                &state.shell,
                ctx,
                pos,
                diff_active,
            )
        })
        .unwrap_or_else(|| {
            match state.shell.active_center_surface(
                crate::workbench_app::shell_state::CenterSurfaceInputs {
                    diff_active,
                    has_preview_snapshot: has_preview,
                },
            ) {
                crate::workbench_app::shell_state::ActiveCenterSurface::Diff => {
                    crate::workbench_app::shell_state::ScrollRegion::Diff
                }
                _ => crate::workbench_app::shell_state::ScrollRegion::Editor,
            }
        });
    if region != crate::workbench_app::shell_state::ScrollRegion::Editor
        || state.shell.active_center_surface(
            crate::workbench_app::shell_state::CenterSurfaceInputs {
                diff_active,
                has_preview_snapshot: has_preview,
            },
        ) == crate::workbench_app::shell_state::ActiveCenterSurface::Preview
    {
        return None;
    }
    let row_h = f64::from(crate::workbench_app::chrome::tokens::EDITOR_ACTUAL_ROW_HEIGHT_PX);
    let dy_px = if delta_y.abs() >= 40.0 {
        f64::from(-delta_y / 40.0) * row_h
    } else if delta_y > 0.0 {
        -row_h
    } else {
        row_h
    };
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return Some(false);
    };
    let visible = controller.visible_lines_count().max(1);
    let (changed, next_sub) =
        controller.scroll_active_by_px(dy_px, visible, pointer.scroll_sub_line_px);
    pointer.scroll_sub_line_px = next_sub;
    state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
    state.shell.w6.editor_scroll_sub_line_px = next_sub;
    Some(changed)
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
    }
}
