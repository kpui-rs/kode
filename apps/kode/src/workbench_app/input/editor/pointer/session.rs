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

/// Applies smooth `f64` `ScrollAnchor` pixel delta + inertia impulse when hovering the code editor.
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
    let row_h = f64::from(crate::workbench_app::shell_state::code_font_line_height_px(
        state.shell.settings.v5.font_config.size_px,
    ));
    let dy_px = super::wheel_inertia::smooth_wheel_delta_px(delta_y, row_h);
    pointer.inertia.add_impulse(dy_px, now_ms);
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return Some(false);
    };
    let visible = controller.visible_lines_count().max(1);
    let (changed, next_sub) =
        controller.scroll_active_by_px(dy_px, visible, pointer.scroll_sub_line_px);
    if !changed {
        pointer.inertia.cancel();
    }
    pointer.scroll_sub_line_px = next_sub;
    state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
    state.shell.w6.editor_scroll_sub_line_px = next_sub;
    Some(changed)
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
    let (changed, next_sub) =
        controller.scroll_active_by_px(dy_px, visible, pointer.scroll_sub_line_px);
    if !changed {
        pointer.inertia.cancel();
    }
    pointer.scroll_sub_line_px = next_sub;
    state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
    state.shell.w6.editor_scroll_sub_line_px = next_sub;
    changed
}

/// Advances viewport-edge auto-scroll during `IdleTimeout` while drag pointer sits motionless.
pub(crate) fn poll_edge_scroll(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    ctx: &kpui::prelude::EventCtx<'_>,
    now_ms: u64,
) -> bool {
    if !pointer.is_dragging_any() { return false; }
    let Some(pt) = state.shell.w6.last_pointer_pos else { return false; };
    let Some(bounds) = ctx.node_bounds(kpui::prelude::LocalNodeKey::semantic(super::EDITOR_SURFACE_KEY)) else {
        return false;
    };
    let row_h = f32::from(crate::workbench_app::shell_state::code_font_line_height_px(
        state.shell.settings.v5.font_config.size_px,
    ));
    let delta = pointer.edge_scroll_step_with_row_h(now_ms, pt.y.0, bounds.origin.y.0, bounds.origin.y.0 + bounds.size.height.0, row_h);
    if delta == 0 { return false; }
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.scroll_active_vertical(delta);
        state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
        return true;
    }
    false
}

/// Handles Phase 7 `Ctrl+Click` multi-cursor, `Alt+Drag` column/box selection, and
/// `MoveText` drag-and-drop selected text arming before standard pointer selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PointerModKeys {
    pub(crate) shift: bool,
    pub(crate) ctrl: bool,
    pub(crate) alt: bool,
}

/// Attempts Phase 7 specialized press modes (`Ctrl+Click`, `Alt+Drag` box select, `MoveText`).
pub(crate) fn try_p7_primary_down(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    now_ms: u64,
    pt: kpui::prelude::Point<kpui::prelude::Px>,
    mods: PointerModKeys,
    target: super::EditorPointerTarget,
) -> Option<kpui::prelude::CaptureRequest> {
    pointer.inertia.cancel();
    let super::EditorPointerTarget::CodeLine { line_number, .. } = target else {
        return None;
    };
    let byte_offset = super::hit::resolve_doc_byte(state, target)?;
    // Ctrl+Click (or Alt+Click without drag) toggles secondary carets.
    if (mods.ctrl || mods.alt) && !mods.shift {
        if mods.ctrl && !mods.alt && crate::workbench_app::navigation::links::try_open_ctrl_click_link(state, line_number, byte_offset) {
            return Some(kpui::prelude::CaptureRequest::Keep);
        }
        pointer.reset_click_streak();
        toggle_alt_click_caret(state, pointer, byte_offset);
        if mods.alt && let Ok(controller) = state.controller.try_borrow() {
            let (ls, _) = controller.line_byte_range_for_view(line_number).unwrap_or((0, 0));
            let text = controller.line_text_for_view(line_number).unwrap_or_default();
            let col = super::mouse_modes::byte_to_grapheme_col(
                &text,
                byte_offset.saturating_sub(ls) as usize,
            );
            pointer.column_selection = Some(super::mouse_modes::ColumnSelectionState::begin(
                pt, line_number, col,
            ));
            return Some(kpui::prelude::CaptureRequest::Start);
        }
        return Some(kpui::prelude::CaptureRequest::Keep);
    }
    // Alt+Shift+Drag immediately starts rectangular column selection.
    if mods.alt && mods.shift {
        let controller = state.controller.try_borrow().ok()?;
        let (ls, _) = controller.line_byte_range_for_view(line_number)?;
        let text = controller.line_text_for_view(line_number).unwrap_or_default();
        let col = super::mouse_modes::byte_to_grapheme_col(
            &text,
            byte_offset.saturating_sub(ls) as usize,
        );
        pointer.column_selection = Some(super::mouse_modes::ColumnSelectionState::begin(
            pt, line_number, col,
        ));
        return Some(kpui::prelude::CaptureRequest::Start);
    }
    // Pressing inside an existing single primary selection arms MoveText drag-and-drop,
    // unless this press continues a rapid multi-click chain (so triple-click selects the line).
    if !mods.shift && pointer.secondary_carets.is_empty() && !pointer.is_within_click_chain(now_ms, pt) {
        let sel = state
            .controller
            .try_borrow()
            .ok()
            .and_then(|c| c.active_view_state().selection_range());
        if let Some((sel_start, sel_end)) = sel
            && byte_offset >= sel_start
            && byte_offset < sel_end
        {
            pointer.move_text_drag = Some(super::mouse_modes::MoveTextDragState::begin(
                pt,
                byte_offset,
                sel_start,
                sel_end,
            ));
            return Some(kpui::prelude::CaptureRequest::Start);
        }
    }
    None
}

/// Updates active `Alt+Drag` column selection or `MoveText` drag-and-drop target.
pub(crate) fn try_p7_pointer_move(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    pt: kpui::prelude::Point<kpui::prelude::Px>,
    target: super::EditorPointerTarget,
) -> Option<kpui::prelude::CaptureRequest> {
    if let Some(mut col_sel) = pointer.column_selection {
        if let super::EditorPointerTarget::CodeLine { line_number, .. } = target
            && let Some(byte_offset) = super::hit::resolve_doc_byte(state, target)
        {
            let col = state.controller.try_borrow().ok().map(|controller| {
                let (ls, _) = controller.line_byte_range_for_view(line_number).unwrap_or((0, 0));
                let text = controller.line_text_for_view(line_number).unwrap_or_default();
                super::mouse_modes::byte_to_grapheme_col(
                    &text,
                    byte_offset.saturating_sub(ls) as usize,
                )
            });
            if let Some(col) = col {
                if col_sel.update(pt, line_number, col) {
                    super::mouse_modes::apply_column_selection_to_state(state, col_sel);
                }
                pointer.column_selection = Some(col_sel);
            }
        }
        return Some(kpui::prelude::CaptureRequest::Keep);
    }
    if let Some(mut drag) = pointer.move_text_drag {
        let was_moving = drag.moving;
        if let Some(byte_offset) = super::hit::resolve_doc_byte(state, target) {
            let _ = drag.update(pt, byte_offset);
            if !was_moving && drag.moving && state.window_id.is_defined() {
                state.pending_commands.push(
                    kpui::platform::PlatformCommand::SetCursor {
                        window: state.window_id,
                        cursor: kpui::prelude::CursorIcon::Grabbing,
                    },
                );
            }
        }
        pointer.move_text_drag = Some(drag);
        return Some(kpui::prelude::CaptureRequest::Keep);
    }
    None
}

/// Finalizes active `Alt+Drag` column selection or commits `MoveText` move / `Ctrl`-copy.
pub(crate) fn try_p7_pointer_up(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    copy_modifier: bool,
) -> Option<kpui::prelude::CaptureRequest> {
    if pointer.column_selection.take().is_some() {
        return Some(kpui::prelude::CaptureRequest::Release);
    }
    if let Some(drag) = pointer.move_text_drag.take() {
        super::mouse_modes::commit_move_text_drag(state, drag, copy_modifier);
        if drag.moving && state.window_id.is_defined() {
            state.pending_commands.push(
                kpui::platform::PlatformCommand::SetCursor {
                    window: state.window_id,
                    cursor: kpui::prelude::CursorIcon::Text,
                },
            );
        }
        return Some(kpui::prelude::CaptureRequest::Release);
    }
    None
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
