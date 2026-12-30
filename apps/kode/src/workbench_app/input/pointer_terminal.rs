// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal pointer link-open, split-pane hit resolution, and chord dispatch.

mod hover;
mod keys;

use kpui::platform::PlatformCommand;
use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Point, Px};

pub(super) use self::hover::sync_hover_for_event;
use self::keys::{handle_terminal_find_key, handle_terminal_modal_or_rename_key};
pub(super) use self::keys::{cancel_rename_if_outside, record_terminal_secondary_anchor};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use crate::workbench_app::terminal::links::{ResolvedLinkAction, open_safe_url};

const TERMINAL_GRID_KEY: NodeKey = NodeKey::from_str("kode/terminal/root").child(2);
const TERMINAL_DIVIDER_KEY_BASE: u64 = 450;
const TERMINAL_PANE_KEY_BASE: u64 = 500;
const TERMINAL_ROW_KEY_BASE: u64 = 100;
const VK_F: u32 = 0x46;

/// Routes text input into rename, find bar, or the active PTY (suppressed while modals are open).
pub(super) fn handle_terminal_text_input(state: &mut WorkbenchState, text: &str) -> bool {
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        let slot = controller.terminal_slot_mut();
        if slot.pending_close().is_some() || slot.pending_paste().is_some() {
            return true;
        }
        if slot.rename_state().is_some() {
            let _ = slot.rename_insert_text(text);
            return true;
        }
        if slot.is_find_open() {
            slot.append_find_query(text);
            return true;
        }
    }
    let Ok(controller) = state.controller.try_borrow() else {
        return false;
    };
    super::terminal::send_text(controller.terminal_slot(), text).is_ok()
}

/// Handles modal confirms, inline tab rename, find navigation/editing, OSC-133 jumps, and chords.
pub(super) fn handle_terminal_chord(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<bool> {
    let diff = super::diff_toolbar_active(state);
    if !state
        .shell
        .is_panel_effectively_visible(PanelId::Terminal, diff)
    {
        return None;
    }
    let exact = modifiers & 0x0F;
    if let Some(handled) = handle_terminal_modal_or_rename_key(state, virtual_key, exact) {
        return Some(handled);
    }
    if (exact == super::MOD_CONTROL || exact == (super::MOD_CONTROL | super::MOD_SHIFT))
        && virtual_key == VK_F
    {
        let mut controller = state.controller.try_borrow_mut().ok()?;
        let slot = controller.terminal_slot_mut();
        let query = slot.selected_text().unwrap_or_else(|| {
            if slot.is_find_open() {
                slot.screen_view(0).find_query
            } else {
                String::new()
            }
        });
        slot.open_find_with_query(query);
        return Some(true);
    }
    if exact == super::MOD_CONTROL && (virtual_key == super::VK_UP || virtual_key == super::VK_DOWN)
    {
        let mut controller = state.controller.try_borrow_mut().ok()?;
        let jumped = if virtual_key == super::VK_UP {
            controller.terminal_slot_mut().jump_prev_command()
        } else {
            controller.terminal_slot_mut().jump_next_command()
        };
        return jumped.is_some().then_some(true);
    }
    if let Some(handled) = handle_terminal_find_key(state, virtual_key, exact) {
        return Some(handled);
    }
    let outcome = {
        let mut controller = state.controller.try_borrow_mut().ok()?;
        super::terminal::handle_terminal_key(controller.terminal_slot_mut(), virtual_key, modifiers)
    };
    match outcome {
        super::terminal::TerminalKeyOutcome::Unhandled => None,
        super::terminal::TerminalKeyOutcome::SentBytes
        | super::terminal::TerminalKeyOutcome::ClearedScrollback
        | super::terminal::TerminalKeyOutcome::ScrolledScrollback
        | super::terminal::TerminalKeyOutcome::FocusedPane => Some(true),
        super::terminal::TerminalKeyOutcome::NewTab => Some(open_new_terminal_tab(state)),
        super::terminal::TerminalKeyOutcome::CloseTab => Some(sync_focus_after_terminal_close(state)),
        super::terminal::TerminalKeyOutcome::Copy(Some(text)) => {
            state.pending_commands.push(PlatformCommand::SetClipboardText { text });
            Some(true)
        }
        super::terminal::TerminalKeyOutcome::Copy(None) => Some(true),
        super::terminal::TerminalKeyOutcome::PasteRequest => {
            if state.window_id.is_defined() {
                state.pending_commands.push(PlatformCommand::RequestClipboardText {
                    window: state.window_id,
                });
            }
            Some(true)
        }
    }
}

/// Opens a new terminal tab using the configured shell and focuses it (`Ctrl+Shift+T`).
fn open_new_terminal_tab(state: &mut WorkbenchState) -> bool {
    let command = state.shell.settings.terminal_shell.command();
    state.shell.activate_panel(PanelId::Terminal);
    state.shell.active_input = ActiveInput::Terminal;
    crate::workbench_app::sync_terminal_geometry_for_state(state);
    let _ = state
        .controller
        .try_borrow_mut()
        .is_ok_and(|mut c| c.open_terminal(command).is_ok());
    true
}

/// Restores editor focus when closing the last terminal tab via `Ctrl+Shift+W`.
fn sync_focus_after_terminal_close(state: &mut WorkbenchState) -> bool {
    let empty = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.terminal_slot().active_session_raw().is_none());
    if empty && state.shell.active_input == ActiveInput::Terminal {
        state.shell.active_input = ActiveInput::Editor;
    }
    true
}

/// Resolves and opens a safe URL or workspace `file:line[:col]` link on `Ctrl+Click` in any pane.
pub(super) fn try_open_terminal_link(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    row_idx: usize,
    fallback_col: usize,
    visible_rows: usize,
) -> bool {
    let action = state.controller.try_borrow().ok().and_then(|c| {
        let slot = c.terminal_slot();
        let screen = slot.screen_view(visible_rows);
        let (target_id, row_key, line) = if screen.split_panes.len() >= 2 {
            let pending = slot.pending_hit_pane();
            let (pane_idx, pane) = screen
                .split_panes
                .iter()
                .enumerate()
                .find(|(_, p)| Some(p.id) == pending)
                .or_else(|| {
                    screen
                        .split_panes
                        .iter()
                        .enumerate()
                        .find(|(_, p)| p.active)
                })?;
            let rk = TERMINAL_GRID_KEY
                .child(TERMINAL_PANE_KEY_BASE + pane_idx as u64)
                .child(TERMINAL_ROW_KEY_BASE + row_idx as u64);
            let txt = pane.lines.get(row_idx).map_or("", String::as_str);
            (pane.id, rk, txt)
        } else {
            let active_id = slot
                .active_session_raw()
                .map(kode_terminal::TerminalSessionId::new)?;
            let rk = TERMINAL_GRID_KEY.child(TERMINAL_ROW_KEY_BASE + row_idx as u64);
            let txt = screen.lines.get(row_idx).map_or("", String::as_str);
            (active_id, rk, txt)
        };
        let byte_offset = ctx
            .text_hit_test(LocalNodeKey::semantic(row_key.child(2)), pt)
            .map_or_else(
                || terminal_col_to_byte(line, fallback_col),
                |caret| caret.byte_offset(),
            );
        slot.resolve_link_at_session(target_id, row_idx, byte_offset, visible_rows)
    });
    match action {
        Some(ResolvedLinkAction::OpenUrl(url)) => {
            let _ = open_safe_url(&url);
            true
        }
        Some(ResolvedLinkAction::OpenFile {
            relative_path,
            line,
            col,
        }) => {
            let opened = state.controller.try_borrow_mut().ok().is_some_and(|mut c| {
                if c.is_diff_toolbar_active() {
                    c.git_log_mut().close_diff();
                    c.sync_diff_active();
                }
                c.open_file_at(&relative_path, line, col).is_ok()
            });
            if opened {
                state.shell.preview_active = false;
                state.shell.active_input = ActiveInput::Editor;
                crate::workbench_app::controller::persist_default_session(state);
            }
            opened
        }
        None => false,
    }
}

/// Resolves a window-logical pointer position across single or split terminal panes.
///
/// Updates `TerminalSlot::pending_hit_pane` so subsequent selection drags, double-click word
/// selection, and `Ctrl+Click` link opens target the exact split leaf under the pointer. Returns
/// `None` over split dividers so interacting with a divider never initiates text selection.
pub(super) fn resolve_terminal_hit(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
) -> Option<(usize, usize, usize)> {
    let diff = super::diff_toolbar_active(state);
    if !state
        .shell
        .is_panel_effectively_visible(PanelId::Terminal, diff)
    {
        return None;
    }
    let grid_bounds = ctx.node_bounds(LocalNodeKey::semantic(TERMINAL_GRID_KEY))?;
    if !point_in_rect(pt, grid_bounds) {
        return None;
    }
    let visible_rows = super::super::emit::bottom::MAX_TERMINAL_VISIBLE_ROWS;
    let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(f32::from(
        state.shell.settings.font_size.max(8),
    ))
    .cell_width_px();
    let controller = state.controller.try_borrow().ok()?;
    let slot = controller.terminal_slot();
    let term_rows = controller.terminal_visible_rows().clamp(1, visible_rows);
    let screen = slot.screen_view(term_rows);

    if screen.split_panes.len() >= 2 {
        for div_idx in 0..screen.split_panes.len().saturating_sub(1) {
            let div_key = TERMINAL_GRID_KEY.child(TERMINAL_DIVIDER_KEY_BASE + div_idx as u64);
            if ctx
                .node_bounds(LocalNodeKey::semantic(div_key))
                .is_some_and(|b| point_in_rect(pt, b))
            {
                slot.set_pending_hit_pane(None);
                return None;
            }
        }
        for (pane_idx, pane) in screen.split_panes.iter().enumerate() {
            let pane_key = TERMINAL_GRID_KEY.child(TERMINAL_PANE_KEY_BASE + pane_idx as u64);
            let Some(pane_bounds) = ctx.node_bounds(LocalNodeKey::semantic(pane_key)) else {
                continue;
            };
            if !point_in_rect(pt, pane_bounds) {
                continue;
            }
            slot.set_pending_hit_pane(Some(pane.id));
            return resolve_row_in_container(ctx, pt, pane_key, &pane.lines, term_rows, cell_w);
        }
        slot.set_pending_hit_pane(None);
        return None;
    }

    slot.set_pending_hit_pane(None);
    resolve_row_in_container(ctx, pt, TERMINAL_GRID_KEY, &screen.lines, term_rows, cell_w)
}

/// Resolves `(row_idx, cell_col, term_rows)` inside either the single grid or one split pane node.
fn resolve_row_in_container(
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    container_key: NodeKey,
    lines: &[String],
    term_rows: usize,
    cell_w: f32,
) -> Option<(usize, usize, usize)> {
    for row_idx in 0..term_rows {
        let row_key = container_key.child(TERMINAL_ROW_KEY_BASE + row_idx as u64);
        let Some(row_bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key)) else {
            break;
        };
        if pt.y.0 >= row_bounds.origin.y.0
            && pt.y.0 < row_bounds.origin.y.0 + row_bounds.size.height.0
        {
            let text_key = LocalNodeKey::semantic(row_key.child(2));
            let row_text = lines.get(row_idx).map_or("", String::as_str);
            let col = ctx
                .text_hit_test(text_key, pt)
                .map(|caret| {
                    crate::workbench_app::terminal::byte_offset_to_cell_col(
                        row_text,
                        caret.byte_offset(),
                    )
                })
                .unwrap_or_else(|| {
                    let rel_x = (pt.x.0 - row_bounds.origin.x.0).max(0.0);
                    (rel_x / cell_w).floor() as usize
                });
            return Some((row_idx, col, term_rows));
        }
    }
    None
}

/// Returns `true` when `pt` falls inside the half-open logical pixel bounds of `rect`.
fn point_in_rect(pt: Point<Px>, rect: kpui::prelude::Rect<Px>) -> bool {
    pt.x.0 >= rect.origin.x.0
        && pt.x.0 < rect.origin.x.0 + rect.size.width.0
        && pt.y.0 >= rect.origin.y.0
        && pt.y.0 < rect.origin.y.0 + rect.size.height.0
}

/// Returns whether `position` falls inside the single-pane editor canvas surface.
///
/// Right-clicks must open the editor context menu anywhere inside the canvas — including empty
/// space below the last line of a short file or inside an empty document — rather than requiring
/// the pointer to land directly on a committed text row.
fn point_inside_editor_surface(ctx: &EventCtx<'_>, position: Point<Px>) -> bool {
    let surface_key = LocalNodeKey::semantic(NodeKey::from_str("kode/editor/surface"));
    if let Some(hit) = ctx.hit_test(position)
        && (hit.local_key() == surface_key
            || ctx
                .ancestors(hit)
                .any(|ancestor| ancestor.local_key() == surface_key))
    {
        return true;
    }
    ctx.node_bounds(surface_key)
        .is_some_and(|bounds| point_in_rect(position, bounds))
}

/// Resolves the logical line number when secondary-clicking anywhere inside a row's gutter bounds
/// (including the fold-chevron slot and expanded blame column) even if primary hit-testing returns `Outside`.
fn resolve_gutter_line_at_point(
    ctx: &EventCtx<'_>,
    position: Point<Px>,
    visible_lines: &[u64],
) -> Option<u64> {
    let lines_key = NodeKey::from_str("kode/editor/surface").child(10);
    for &line_number in visible_lines {
        for seg_idx in 0..32_u16 {
            let row_key = kode_editor::visual_row_node_key(lines_key, line_number, seg_idx);
            let Some(gutter_bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key.child(1)))
            else {
                if seg_idx == 0 {
                    continue;
                }
                break;
            };
            if point_in_rect(position, gutter_bounds) {
                return Some(line_number);
            }
        }
    }
    None
}

/// Opens the editor right-click context menu when secondary-clicking inside a single or split pane.
pub(super) fn handle_editor_secondary_down(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    position: Point<Px>,
    visible_lines: &[u64],
) -> bool {
    if state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.split_layout().split_active)
    {
        return handle_split_editor_secondary_down(state, ctx, position);
    }
    let target = super::editor::pointer::resolve_pointer_target(ctx, position, visible_lines);
    if !matches!(target, super::editor::EditorPointerTarget::Outside) {
        return handle_editor_secondary_target(state, target, position);
    }
    if let Some(line_number) = resolve_gutter_line_at_point(ctx, position, visible_lines) {
        return handle_editor_secondary_target(
            state,
            super::editor::EditorPointerTarget::Gutter { line_number },
            position,
        );
    }
    if !point_inside_editor_surface(ctx, position) || !super::focus::editor_document_active(state) {
        return false;
    }
    state.shell.focus_editor();
    state.shell.close_popup();
    crate::workbench_app::emit::overlays::gutter_menu::close_gutter_menu(state);
    state.shell.w6.editor_context_menu = Some((position.x.0, position.y.0));
    true
}

/// Focuses the right-clicked split pane and opens the editor context menu anchored at `position`.
///
/// Split panes emit per-pane surface keys (`kode/editor/split/{primary,secondary}/surface`) rather
/// than the single-pane `kode/editor/surface`, so secondary clicks must hit-test both panes and
/// activate the clicked group before opening the menu so actions target that pane's document.
fn handle_split_editor_secondary_down(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    position: Point<Px>,
) -> bool {
    use crate::workbench_app::controller::split_groups::EditorGroupId;
    use super::editor::pointer::pane_hit;
    let (p0, p1) = match state.controller.try_borrow() {
        Ok(c) => (
            c.visible_line_numbers_for_group(EditorGroupId::Primary),
            c.visible_line_numbers_for_group(EditorGroupId::Secondary),
        ),
        Err(_) => return false,
    };
    let Some(hit) = pane_hit::resolve_pane_pointer_target(ctx, position, &[(0, &p0), (1, &p1)])
    else {
        return false;
    };
    let has_doc = EditorGroupId::from_raw(u64::from(hit.pane_id)).is_some_and(|group| {
        state
            .controller
            .try_borrow()
            .is_ok_and(|c| c.split_layout().active_view_in(group).is_some())
    });
    if !has_doc {
        return false;
    }
    let _ = pane_hit::focus_pane_group(state, hit.pane_id);
    if !super::focus::editor_document_active(state) {
        return false;
    }
    state.shell.focus_editor();
    state.shell.close_popup();
    crate::workbench_app::emit::overlays::gutter_menu::close_gutter_menu(state);
    state.shell.w6.editor_context_menu = Some((position.x.0, position.y.0));
    true
}

/// Applies an already-resolved secondary-click target.
pub(crate) fn handle_editor_secondary_target(
    state: &mut WorkbenchState,
    target: super::editor::EditorPointerTarget,
    position: Point<Px>,
) -> bool {
    if matches!(target, super::editor::EditorPointerTarget::Outside) {
        return false;
    }
    if !super::focus::editor_document_active(state) {
        return false;
    }
    if let super::editor::EditorPointerTarget::Gutter { line_number } = target {
        state.shell.focus_editor();
        crate::workbench_app::emit::overlays::gutter_menu::open_gutter_menu(
            state,
            line_number,
            (position.x.0, position.y.0),
        );
        return true;
    }
    state.shell.focus_editor();
    state.shell.close_popup();
    crate::workbench_app::emit::overlays::gutter_menu::close_gutter_menu(state);
    state.shell.w6.editor_context_menu = Some((position.x.0, position.y.0));
    true
}

/// Maps a visual terminal column to its UTF-8 byte offset inside `line`.
fn terminal_col_to_byte(line: &str, target_col: usize) -> usize {
    let mut col = 0_usize;
    for (byte_idx, ch) in line.char_indices() {
        if col >= target_col {
            return byte_idx;
        }
        let mut buf = [0_u8; 4];
        col = col.saturating_add(crate::workbench_app::terminal::cluster_cell_width(
            ch.encode_utf8(&mut buf),
        ));
    }
    line.len()
}

#[cfg(test)]
mod editor_menu_tests;
#[cfg(test)]
mod tests;
