// @author kongweiguang
#![deny(unsafe_code)]

//! Wheel routing for the topmost overlay so scroll never leaks to Editor or Explorer.

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::picker::PICKER_MAX_VISIBLE_ROWS;
use crate::workbench_app::shell_state::PaneScrollOffsets;

use super::resolve::TopmostOverlay;

/// Settings sidebar width recognized for left-pane wheel scrolling.
const SETTINGS_SIDEBAR_W_PX: f32 = 240.0;
/// Settings card maximum logical width (`grow_max(960.0)` in the shared frame style).
const SETTINGS_CARD_MAX_W_PX: f32 = 960.0;
/// Settings card maximum logical height (`grow_max(640.0)` in the shared frame style).
const SETTINGS_CARD_MAX_H_PX: f32 = 640.0;
/// Scrim padding applied by the shared centered full-viewport scrim style.
const SETTINGS_SCRIM_PAD_PX: f32 = 12.0;
/// Upper bound fallback for the Settings category/tree scroll position.
const SETTINGS_TREE_VISIBLE_ROWS: usize = 8;
/// Rows assumed visible in the floating Find in Files result list.
const FIND_IN_FILES_VISIBLE_ROWS: usize = 8;

/// Converts a signed wheel delta into smooth discrete row steps (`40px` per row).
pub(super) fn wheel_steps(delta_y: f32) -> Option<i64> {
    if !delta_y.is_finite() || delta_y == 0.0 {
        return None;
    }
    let step = (-delta_y / 40.0).round() as i64;
    Some(if step == 0 {
        if delta_y > 0.0 { -1 } else { 1 }
    } else {
        step
    })
}

/// Applies one signed step to a `usize` scroll position clamped to an inclusive `max`.
fn stepped_scroll(value: usize, step: i64, max: usize) -> usize {
    if step < 0 {
        value.saturating_sub(step.unsigned_abs() as usize).min(max)
    } else {
        value.saturating_add(step as usize).min(max)
    }
}

/// Dispatch one wheel event to the owning overlay and report whether state changed.
pub(super) fn dispatch_wheel(
    state: &mut WorkbenchState,
    overlay: TopmostOverlay,
    delta_y: f32,
) -> bool {
    let Some(step) = wheel_steps(delta_y) else {
        return false;
    };
    match overlay {
        TopmostOverlay::ShortcutsModal => {
            state.w10.shortcuts_modal.scroll_by(step.saturating_mul(3) as isize)
        }
        TopmostOverlay::Settings => scroll_settings(state, step),
        TopmostOverlay::QuickOpen => scroll_quick_open(state, step),
        TopmostOverlay::RecentFiles => state.shell.w6.recent_files.scroll_files(step),
        TopmostOverlay::FileStructure => state.shell.w6.file_structure.scroll_by(step),
        TopmostOverlay::FindInFiles => scroll_find_in_files(state, step),
        TopmostOverlay::FloatingPicker => scroll_floating_picker(state, step),
        TopmostOverlay::BranchPopup => scroll_branch_popup(state, step),
        TopmostOverlay::ProjectPopup => scroll_project_popup(state, step),
        TopmostOverlay::LspWorkspaceSymbols
        | TopmostOverlay::LspCodeActions
        | TopmostOverlay::LspPeek
        | TopmostOverlay::LspCompletion => scroll_lsp_popup(state, overlay, step),
        TopmostOverlay::ContextMenu => scroll_context_menu(state, step),
        // Blocking modals, hover cards, and signature help consume without leaking.
        _ => false,
    }
}

/// Scrolls the bounded statusbar language picker while other context menus consume inertly.
fn scroll_context_menu(state: &mut WorkbenchState, step: i64) -> bool {
    use crate::workbench_app::emit::statusbar::pickers::{
        LANGUAGE_PICKER_VISIBLE_ROWS, StatusbarPickerKind, language_options,
    };
    if state.shell.statusbar_picker.open != Some(StatusbarPickerKind::Language) {
        return false;
    }
    let total = language_options().len();
    let max_offset = total.saturating_sub(LANGUAGE_PICKER_VISIBLE_ROWS.min(total));
    let before = state.shell.statusbar_picker.language_scroll;
    state.shell.statusbar_picker.language_scroll = stepped_scroll(before, step, max_offset);
    state.shell.statusbar_picker.language_scroll != before
}

/// Settings sidebar (`240px`) scrolls the tree; the body scrolls the content, scrim is inert.
fn scroll_settings(state: &mut WorkbenchState, step: i64) -> bool {
    use crate::workbench_app::emit::overlays::settings::schema::SettingsPageId;
    use kpui::prelude::{Px, Size};

    let viewport_w = state.shell.viewport_width;
    let viewport_h = state.shell.viewport_height;
    let viewport = Size::new(Px(viewport_w), Px(viewport_h));
    let ui_px = state.shell.settings.settings_view().v5.ui_font_size;
    let page = state.shell.settings.draft_session.as_ref().map_or_else(
        || SettingsPageId::from_legacy(state.shell.settings_category),
        |session| session.navigation.current(),
    );
    let max_body = crate::workbench_app::emit::overlays::settings::scroll::max_body_scroll_lines(
        page, viewport, ui_px,
    );
    let max_tree = crate::workbench_app::emit::overlays::settings::scroll::max_tree_scroll_lines(
        SETTINGS_TREE_VISIBLE_ROWS + 1,
        viewport,
        ui_px,
    );
    let card_w = (viewport_w - SETTINGS_SCRIM_PAD_PX * 2.0).clamp(0.0, SETTINGS_CARD_MAX_W_PX);
    let card_h = (viewport_h - SETTINGS_SCRIM_PAD_PX * 2.0).clamp(0.0, SETTINGS_CARD_MAX_H_PX);
    let left = (viewport_w - card_w) * 0.5;
    let top = (viewport_h - card_h) * 0.5;
    let Some(pointer) = state.shell.w6.last_pointer_pos else {
        let before = state.shell.w6.settings_body_scroll;
        state.shell.w6.settings_body_scroll = stepped_scroll(before, step, max_body);
        return state.shell.w6.settings_body_scroll != before;
    };
    // The Settings scrim is a full-viewport centered overlay: outside its card consume inertly.
    let in_sidebar = pointer.x.0 >= left
        && pointer.x.0 < left + SETTINGS_SIDEBAR_W_PX
        && pointer.y.0 >= top
        && pointer.y.0 < top + card_h;
    let in_body = pointer.x.0 >= left + SETTINGS_SIDEBAR_W_PX
        && pointer.x.0 < left + card_w
        && pointer.y.0 >= top
        && pointer.y.0 < top + card_h;
    if in_sidebar {
        let before = state.shell.w6.settings_tree_scroll;
        state.shell.w6.settings_tree_scroll = stepped_scroll(before, step, max_tree);
        state.shell.w6.settings_tree_scroll != before
    } else if in_body {
        let before = state.shell.w6.settings_body_scroll;
        state.shell.w6.settings_body_scroll = stepped_scroll(before, step, max_body);
        state.shell.w6.settings_body_scroll != before
    } else {
        false
    }
}

/// Scrolls the Quick Open / Command Palette selection inside its bounded result window.
fn scroll_quick_open(state: &mut WorkbenchState, step: i64) -> bool {
    let picker = &mut state.shell.w6.quick_open;
    let total = picker.items.len();
    if total == 0 {
        return false;
    }
    let next = stepped_scroll(picker.selected, step, total - 1);
    if next == picker.selected {
        return false;
    }
    picker.selected = next;
    let cap = picker.max_visible.max(1);
    if picker.selected < picker.scroll_offset {
        picker.scroll_offset = picker.selected;
    } else if picker.selected >= picker.scroll_offset.saturating_add(cap) {
        picker.scroll_offset = picker.selected + 1 - cap;
    }
    true
}

/// Scrolls the floating Find in Files result viewport through the shared search scroll offset.
fn scroll_find_in_files(state: &mut WorkbenchState, step: i64) -> bool {
    let total = state
        .controller
        .try_borrow()
        .map_or(0, |c| c.search_hit_count());
    PaneScrollOffsets::step(
        &mut state.shell.w6.scroll.search,
        step,
        total,
        FIND_IN_FILES_VISIBLE_ROWS,
    )
}

/// Scrolls the floating picker selection and keeps its visible window aligned.
fn scroll_floating_picker(state: &mut WorkbenchState, step: i64) -> bool {
    let picker = &mut state.shell.w6.floating_picker;
    let total = picker.rows.len();
    if total == 0 {
        return false;
    }
    let before_selected = picker.selected;
    let before_offset = picker.scroll_offset;
    picker.selected = stepped_scroll(picker.selected, step, total - 1);
    let cap = PICKER_MAX_VISIBLE_ROWS.max(1);
    let max_offset = total.saturating_sub(cap);
    if picker.selected < picker.scroll_offset {
        picker.scroll_offset = picker.selected;
    } else if picker.selected >= picker.scroll_offset.saturating_add(cap) {
        picker.scroll_offset = picker.selected + 1 - cap;
    }
    picker.scroll_offset = picker.scroll_offset.min(max_offset);
    picker.selected != before_selected || picker.scroll_offset != before_offset
}

/// Scrolls the Branch popup offset clamped to the live branch inventory size.
fn scroll_branch_popup(state: &mut WorkbenchState, step: i64) -> bool {
    let total = branch_count(state);
    let before = state.shell.w6.branch_popup_scroll;
    let next = stepped_scroll(before, step, total);
    state.shell.w6.branch_popup_scroll = next;
    state.shell.w6.branch_scroll_offset = next;
    next != before
}

/// Scrolls the Project Switcher offset clamped to the recent workspace count.
fn scroll_project_popup(state: &mut WorkbenchState, step: i64) -> bool {
    let total = state
        .controller
        .try_borrow()
        .map_or(0, |c| c.explorer_ops().recent().entries().len());
    let before = state.shell.w6.project_popup_scroll;
    state.shell.w6.project_popup_scroll = stepped_scroll(before, step, total);
    state.shell.w6.project_popup_scroll != before
}

/// Counts local and remote branches exactly as the Branch popup list projects them.
fn branch_count(state: &WorkbenchState) -> usize {
    state
        .controller
        .try_borrow()
        .map_or(0, |c| c.git_branch_count())
}

/// Scrolls one LSP picker/palette overlay and mirrors the offset into shared picker state.
fn scroll_lsp_popup(state: &mut WorkbenchState, overlay: TopmostOverlay, step: i64) -> bool {
    let (total, selected_changed) = match overlay {
        TopmostOverlay::LspWorkspaceSymbols => {
            let symbols = &mut state.lsp_bridge.intel_mut().workspace_symbols;
            let total = symbols.items.len();
            let before = symbols.selected;
            symbols.selected = stepped_scroll(before, step, total.saturating_sub(1));
            (total, symbols.selected != before)
        }
        TopmostOverlay::LspCodeActions => {
            let actions = &mut state.lsp_bridge.intel_mut().code_actions;
            let total = actions.items.len();
            let before = actions.selected;
            actions.selected = stepped_scroll(before, step, total.saturating_sub(1));
            (total, actions.selected != before)
        }
        TopmostOverlay::LspPeek => {
            let peek = state.lsp_bridge.peek_mut();
            let total = peek.locations.len();
            let before = peek.selected;
            peek.selected = stepped_scroll(before, step, total.saturating_sub(1));
            (total, peek.selected != before)
        }
        TopmostOverlay::LspCompletion => {
            let total = state.lsp_bridge.completion().visible_items().len();
            let before = state.lsp_bridge.completion().selected_index();
            if total > 0 {
                state
                    .lsp_bridge
                    .select_completion_row(stepped_scroll(before, step, total - 1));
            }
            (total, state.lsp_bridge.completion().selected_index() != before)
        }
        _ => return false,
    };
    let before_scroll = state.shell.w6.lsp_picker_scroll;
    state.shell.w6.lsp_picker_scroll = stepped_scroll(before_scroll, step, total.saturating_sub(1));
    selected_changed || state.shell.w6.lsp_picker_scroll != before_scroll
}
