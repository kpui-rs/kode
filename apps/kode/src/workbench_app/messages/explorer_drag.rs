// @author kongweiguang
#![deny(unsafe_code)]

//! Route payload codecs and reducer dispatch for Explorer drag-and-drop moves.

use std::path::PathBuf;

use kode_core::i18n::ArgValue;
use kode_core::workspace::FileOpLifecycle;

use super::WorkbenchState;
use crate::explorer::ops::DropRejectReason;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::i18n::tr_args;

mod helpers;
use self::helpers::is_drop_target_valid;

/// Encodes starting a drag-and-drop move for `path_id`.
pub(crate) const fn encode_drag_begin(path_id: u64) -> u64 {
    1 | (path_id << 8)
}

/// Encodes hovering a candidate drop directory during an active Explorer drag.
pub(crate) const fn encode_drag_hover(path_id: u64) -> u64 {
    2 | (path_id << 8)
}

/// Encodes dropping active dragged entries onto an explicit target directory `path_id`.
#[cfg(test)]
pub(crate) const fn encode_drag_drop(path_id: u64) -> u64 {
    3 | (path_id << 8)
}

/// Encodes releasing the captured pointer row: commits onto hovered dir or cancels cleanly.
pub(crate) const fn encode_drag_release() -> u64 {
    4
}

/// Encodes leaving a candidate drop directory `path_id` so stale highlights are cleared.
pub(crate) const fn encode_drag_hover_clear(path_id: u64) -> u64 {
    5 | (path_id << 8)
}

/// Encodes toggling the inline Explorer file filter bar.
pub(crate) const fn encode_filter_toggle() -> u64 {
    10
}

/// Encodes focusing the inline Explorer file filter input box.
pub(crate) const fn encode_filter_focus() -> u64 {
    11
}

/// Encodes clearing the inline Explorer file filter query (or closing when already empty).
pub(crate) const fn encode_filter_clear() -> u64 {
    12
}

/// Encodes dismissing the inline Explorer file filter bar.
#[cfg(test)]
pub(crate) const fn encode_filter_close() -> u64 {
    13
}

/// Encodes toggling drag Copy mode (`Ctrl`/`Alt` held) mid-drag.
#[cfg(test)]
pub(crate) const fn encode_drag_copy_mode(enabled: bool) -> u64 {
    16 | ((enabled as u64) << 8)
}

/// Encodes `Ctrl+Click` multi-select toggle on `path_id`.
#[cfg(test)]
pub(crate) const fn encode_row_click_ctrl(path_id: u64) -> u64 {
    17 | (path_id << 8)
}

/// Encodes `Shift+Click` range selection to `path_id`.
#[cfg(test)]
pub(crate) const fn encode_row_click_shift(path_id: u64) -> u64 {
    18 | (path_id << 8)
}

/// Encodes toggling Explorer sibling sort mode between Name and Type.
pub(crate) const fn encode_toggle_sort_mode() -> u64 {
    19
}

/// Encodes toggling Explorer dotfile visibility.
pub(crate) const fn encode_toggle_dotfiles() -> u64 {
    20
}

/// Encodes dismissing the compact `Alt+Insert` Explorer `New` popup.
pub(crate) const fn encode_new_popup_dismiss() -> u64 {
    21
}

/// Encodes activating an entry (`0=File`, `1=Directory`, `2=Rust File`) in the `New` popup.
pub(crate) const fn encode_new_popup_select(index: u64) -> u64 {
    22 | (index << 8)
}

/// Encodes toggling Explorer `Always Select Opened File` auto-reveal sync.
pub(crate) const fn encode_toggle_auto_reveal() -> u64 {
    23
}

/// Encodes selecting an Explorer row without reusing a directory toggle action.
pub(crate) const fn encode_row_click(path_id: u64, directory: bool) -> u64 {
    (if directory { 14 } else { 15 }) | (path_id << 8)
}

/// Updates pointer coordinates for a pending or active Explorer drag (4px arming threshold).
pub(crate) fn update_drag_pointer(
    state: &mut WorkbenchState,
    x: f32,
    y: f32,
    copy_mode: bool,
) -> bool {
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return false;
    };
    let armed = c.explorer_ops_mut().drag_mut().update_pointer(x, y, copy_mode);
    let copy_active = armed && c.explorer_ops().drag().is_copy_mode();
    crate::workbench_app::emit::project::explorer::set_drag_copy_mirror(copy_active);
    if let Some(hover) = c.explorer_ops().drag_hover_dir() {
        let valid = is_drop_target_valid(c.explorer_ops().drag_sources(), hover, copy_active);
        crate::workbench_app::emit::project::explorer::set_drag_hover_invalid_mirror(!valid);
    }
    armed
}

/// Advances the 600ms auto-expand dwell timer and edge auto-scroll bands while dragging.
pub(crate) fn poll_drag_tick(
    state: &mut WorkbenchState,
    now: std::time::Instant,
    pointer_y: f32,
    tree_top_y: f32,
    tree_bottom_y: f32,
) -> Option<std::time::Duration> {
    let (auto_expand, scroll_delta, next_wake) = {
        let Ok(mut c) = state.controller.try_borrow_mut() else {
            return None;
        };
        let tick = c
            .explorer_ops_mut()
            .drag_mut()
            .poll_drag_tick(now, pointer_y, tree_top_y, tree_bottom_y);
        (tick.auto_expand_dir, tick.scroll_delta_rows, tick.next_wake)
    };
    if let Some(dir) = auto_expand {
        let _ = super::reduce::with_controller(state, |c| { c.expand_directory(&dir)?; Ok(()) });
    }
    if scroll_delta < 0 {
        state.shell.w6.scroll.explorer = state.shell.w6.scroll.explorer.saturating_sub(scroll_delta.unsigned_abs() as usize);
    } else if scroll_delta > 0 {
        state.shell.w6.scroll.explorer = state.shell.w6.scroll.explorer.saturating_add(scroll_delta as usize);
    }
    next_wake
}

/// Dispatches Explorer pointer drag begin, hover, leave, release, drop, cancel, and filter payloads.
pub(super) fn reduce_explorer_drag(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    let (tag, path_id) = (raw & 0xFF, raw >> 8);
    if tag == 21 {
        let _ = crate::workbench_app::emit::project::explorer::new_popup::close_new_popup();
        return Ok(());
    }
    if tag == 22 {
        let _ = crate::workbench_app::emit::project::explorer::new_popup::select_item(path_id as usize);
        return Ok(());
    }
    if matches!(tag, 10..=13 | 19 | 20 | 23) {
        return reduce_explorer_filter_action(state, tag);
    }
    if let Some(handled) = dispatch_click_or_mode(state, tag, path_id)? {
        return Ok(handled);
    }
    if tag == 0 {
        state.shell.w6.explorer_drag_hover = None;
        crate::workbench_app::emit::project::explorer::set_drag_active_mirror(false);
        crate::workbench_app::emit::project::explorer::set_drag_copy_mirror(false);
        crate::workbench_app::emit::project::explorer::set_drag_hover_invalid_mirror(false);
        return super::reduce::with_controller(state, |c| {
            c.explorer_ops_mut().cancel_drag();
            Ok(())
        });
    }
    let path = resolve_drag_path(state, tag, path_id);
    if tag != 4 && path.is_none() {
        return Ok(());
    }
    let origin = state.shell.w6.last_pointer_pos.map(|p| (p.x.0, p.y.0));
    let (next_hover, rejected) = apply_drag_tag(state, tag, path, origin)?;
    if tag == 1 {
        crate::workbench_app::emit::project::explorer::set_drag_active_mirror(true);
        crate::workbench_app::emit::project::explorer::set_drag_hover_invalid_mirror(false);
    } else if matches!(tag, 3 | 4) {
        crate::workbench_app::emit::project::explorer::set_drag_active_mirror(false);
        crate::workbench_app::emit::project::explorer::set_drag_copy_mirror(false);
        crate::workbench_app::emit::project::explorer::set_drag_hover_invalid_mirror(false);
    }
    state.shell.w6.explorer_drag_hover = next_hover;
    if let Some(detail) = rejected {
        helpers::notify_drag_rejected(state, &detail);
    }
    Ok(())
}

/// Dispatches row click (`Single`/`Ctrl`/`Shift`) and mid-drag copy-mode toggle tags.
fn dispatch_click_or_mode(state: &mut WorkbenchState, tag: u64, path_id: u64) -> Result<Option<()>, String> {
    use super::explorer_click::{ExplorerClickMode, select_row_with_mode};
    match tag {
        14 | 15 => {
            let m = state.shell.held_mods;
            let mode = match (m & 2 != 0, m & 1 != 0) {
                (true, false) => ExplorerClickMode::Toggle,
                (false, true) => ExplorerClickMode::Range,
                _ => ExplorerClickMode::Single { directory: tag == 14 },
            };
            select_row_with_mode(state, path_id, mode).map(Some)
        }
        16 => {
            crate::workbench_app::emit::project::explorer::set_drag_copy_mirror(path_id != 0);
            super::reduce::with_controller(state, |c| { c.explorer_ops_mut().drag_mut().set_copy_mode(path_id != 0); Ok(()) }).map(Some)
        }
        17 => select_row_with_mode(state, path_id, ExplorerClickMode::Toggle).map(Some),
        18 => select_row_with_mode(state, path_id, ExplorerClickMode::Range).map(Some),
        _ => Ok(None),
    }
}

/// Resolves `path_id` from the interner for drag tags carrying a target path.
fn resolve_drag_path(state: &WorkbenchState, tag: u64, path_id: u64) -> Option<String> {
    if tag == 4 {
        return None;
    }
    state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned))
}

/// Applies one drag lifecycle tag inside a scoped controller borrow.
fn apply_drag_tag(
    state: &mut WorkbenchState,
    tag: u64,
    path: Option<String>,
    pointer_origin: Option<(f32, f32)>,
) -> Result<(Option<String>, Option<String>), String> {
    let mut c = super::reduce::controller_mut(state)?;
    match tag {
        1 => {
            if let Some(src) = path {
                let ws_gen = c.workspace_gen();
                let selected = c.explorer_selected_paths();
                let sources = if selected.len() > 1 && selected.iter().any(|p| p == &src) {
                    c.explorer_selection_roots()
                } else {
                    vec![src]
                };
                if let Some(origin) = pointer_origin {
                    let _ = c.explorer_ops_mut().begin_drag_pending(sources, origin, false, ws_gen);
                } else {
                    let _ = c.explorer_ops_mut().begin_drag(sources, ws_gen);
                }
            }
            Ok((None, None))
        }
        2 => {
            if let Some(dir) = path {
                let copy_mode = c.explorer_ops().drag().is_copy_mode();
                let valid = is_drop_target_valid(c.explorer_ops().drag_sources(), &dir, copy_mode);
                crate::workbench_app::emit::project::explorer::set_drag_hover_invalid_mirror(!valid);
                let collapsed = valid && c.explorer_is_collapsed_dir(&dir);
                c.explorer_ops_mut().drag_mut().update_hover_timed(Some(dir), collapsed, std::time::Instant::now());
            }
            Ok((c.explorer_ops().drag_hover_dir().map(str::to_owned), None))
        }
        3 => path.map_or(Ok((None, None)), |target| commit_or_cancel_self(&mut c, &target)),
        4 => {
            if !c.explorer_ops().drag().is_armed() {
                c.explorer_ops_mut().cancel_drag();
                return Ok((None, None));
            }
            match c.explorer_ops().drag_hover_dir().map(str::to_owned) {
                Some(target) => commit_or_cancel_self(&mut c, &target),
                None => { c.explorer_ops_mut().cancel_drag(); Ok((None, None)) }
            }
        }
        5 => {
            if let Some(dir) = path && c.explorer_ops().drag_hover_dir() == Some(dir.as_str()) {
                c.explorer_ops_mut().hover_drop_target(None);
                crate::workbench_app::emit::project::explorer::set_drag_hover_invalid_mirror(false);
            }
            Ok((c.explorer_ops().drag_hover_dir().map(str::to_owned), None))
        }
        _ => Ok((None, None)),
    }
}

/// Cancels silently when moving onto the single dragged source; copies when copy mode is active.
fn commit_or_cancel_self(
    c: &mut KodeWorkbench,
    target_dir: &str,
) -> Result<(Option<String>, Option<String>), String> {
    let copy_mode = c.explorer_ops().drag().is_copy_mode();
    if !copy_mode && c.explorer_ops().drag_sources() == [target_dir] {
        c.explorer_ops_mut().cancel_drag();
        return Ok((None, None));
    }
    let ws_gen = c.workspace_gen();
    let ops = FileOpLifecycle::new(PathBuf::from(c.workspace_root_str()));
    match c.explorer_ops_mut().commit_drop(&ops, target_dir, ws_gen) {
        Ok(outcome) => {
            if !outcome.rewrites.is_empty() {
                c.note_explorer_renames(&outcome.rewrites);
                c.apply_path_rewrites(&outcome.rewrites);
            }
            c.invalidate_quick_open_index();
            c.refresh_workspace()?;
            if let Some(first_copy) = outcome.copied.first() {
                c.select_explorer_path(first_copy.clone());
            }
            Ok((None, None))
        }
        Err(DropRejectReason::SameParentNoOp { .. } | DropRejectReason::NoActiveDrag) => {
            Ok((None, None))
        }
        Err(reason) => Ok((None, Some(helpers::format_drop_reject_reason(&reason)))),
    }
}

/// Handles inline Explorer filter toggle/focus/clear/close and view-option actions without extra route slots.
fn reduce_explorer_filter_action(state: &mut WorkbenchState, tag: u64) -> Result<(), String> {
    use crate::workbench_app::shell_state::PopupKind;
    if matches!(tag, 10 | 19 | 20 | 23) && state.shell.open_popup == Some(PopupKind::ExplorerMore) {
        state.shell.open_popup = None;
    }
    match tag {
        10 => {
            let w6 = &mut state.shell.w6;
            if w6.explorer_filter_open {
                w6.close_explorer_filter();
            } else {
                w6.explorer_filter_open = true;
                w6.explorer_filter_focused = true;
            }
        }
        11 => {
            state.shell.w6.explorer_filter_open = true;
            state.shell.w6.explorer_filter_focused = true;
        }
        12 => {
            let w6 = &mut state.shell.w6;
            if w6.explorer_filter_query.is_empty() {
                w6.close_explorer_filter();
            } else {
                w6.explorer_filter_query.clear();
                w6.explorer_filter_focused = true;
            }
        }
        13 => state.shell.w6.close_explorer_filter(),
        19 => {
            let mut next = None;
            super::reduce::with_controller(state, |c| {
                next = Some(c.toggle_explorer_sort_mode());
                Ok(())
            })?;
            if let Some(options) = next {
                state.shell.w6.explorer_view_options = options;
            }
        }
        20 => {
            let mut next = None;
            super::reduce::with_controller(state, |c| { next = Some(c.toggle_explorer_dotfiles()); Ok(()) })?;
            if let Some(options) = next { state.shell.w6.explorer_view_options = options; }
        }
        23 => {
            let next = !state.shell.settings.explorer_auto_reveal;
            let lit = if next { "true" } else { "false" };
            if let Err(err) = state.shell.settings.apply_jsonc_update("explorer.autoReveal", lit) { state.shell.notice = Some(err); }
            state.shell.settings.explorer_auto_reveal = next;
            if next { super::explorer_click::auto_reveal_active_file(state); }
        }
        _ => {}
    }
    Ok(())
}

/// Dispatches an Explorer context-menu item through `ExplorerOpsController`.
pub(super) fn reduce_explorer_action(state: &mut WorkbenchState, action_raw: u64) -> Result<(), String> {
    use crate::explorer::ops::EXPLORER_CONTEXT_MENU;
    let Some(target) = state.shell.w6.explorer_menu_target.take() else { return Ok(()); };
    let Some(desc) = EXPLORER_CONTEXT_MENU.iter().find(|d| d.action as u64 == action_raw) else { return Ok(()); };
    let is_root = target.trim().trim_matches('/').is_empty();
    let has_clipboard = state.shell.w6.explorer_clipboard_count > 0;
    if (desc.requires_non_root && is_root) || (desc.requires_clipboard && !has_clipboard) {
        return Ok(());
    }
    let window = state.window_id;
    let is_dir = state.controller.try_borrow().ok().is_some_and(|c| {
        std::path::Path::new(&c.workspace_root_str()).join(&target).is_dir()
    });
    let dispatch = {
        let mut c = super::reduce::controller_mut(state)?;
        let expected_gen = c.workspace_gen();
        let file_ops_clone = FileOpLifecycle::new(PathBuf::from(c.workspace_root_str()));
        c.explorer_ops_mut().state_mut().open_context_menu(&target, is_dir, expected_gen)
            .map_err(|e| e.to_string())?;
        c.explorer_ops_mut().execute_menu_action(&file_ops_clone, window, desc.action, expected_gen)
            .map_err(|e| e.to_string())?
    };
    apply_explorer_dispatch(state, dispatch, target, is_dir)
}

/// Applies the typed outcome returned by `ExplorerOpsController::execute_menu_action`.
fn apply_explorer_dispatch(
    state: &mut WorkbenchState,
    dispatch: crate::workbench_app::controller::explorer_ops::ExplorerMenuDispatch,
    target: String,
    is_dir: bool,
) -> Result<(), String> {
    use crate::explorer::ops::ExplorerClipboardMode;
    use crate::workbench_app::controller::explorer_ops::ExplorerMenuDispatch;
    use crate::workbench_app::emit::project::explorer::set_cut_paths_mirror;
    use crate::workbench_app::shell_state::{ActiveInput, NewEntryPrompt, PanelId};
    use kpui::platform::PlatformCommand;
    match dispatch {
        ExplorerMenuDispatch::OpenNewEntryPrompt { is_dir, base_dir } => {
            state.shell.new_entry_prompt = Some(NewEntryPrompt {
                is_dir, base_dir, input: String::new(), error: None,
            });
        }
        ExplorerMenuDispatch::RenameStarted => {
            let base_name = target.rsplit('/').next().unwrap_or(&target).to_owned();
            state.shell.w6.explorer_rename_prompt = Some((target, base_name));
            crate::workbench_app::input::explorer_view::sync_inline_name_mirror(state);
        }
        ExplorerMenuDispatch::TrashConfirmationOpened => {
            state.shell.w6.explorer_trash_confirm = Some((target, is_dir));
        }
        ExplorerMenuDispatch::ClipboardStaged(mode) => {
            let is_cut = mode == ExplorerClipboardMode::Cut;
            let key = if is_cut { "dialog-explorer-cut" } else { "dialog-explorer-copied" };
            state.shell.w6.explorer_clipboard_count = 1;
            state.shell.w6.explorer_clipboard_cut = is_cut;
            set_cut_paths_mirror(if is_cut { vec![target.clone()] } else { Vec::new() });
            state.shell.notice = Some(tr_args(key, &[("target", ArgValue::Str(&target))]));
        }
        ExplorerMenuDispatch::PasteCompleted(outcome) => {
            let rewrites = outcome.rewrites.clone();
            super::reduce::with_controller(state, |c| {
                c.note_explorer_renames(&rewrites);
                c.apply_path_rewrites(&rewrites);
                c.invalidate_quick_open_index();
                c.refresh_workspace()
            })?;
            if state.shell.w6.explorer_clipboard_cut && !outcome.applied.is_empty() {
                state.shell.w6.explorer_clipboard_cut = false;
                set_cut_paths_mirror(Vec::new());
            }
            helpers::notify_paste_outcome(state, &outcome);
        }
        ExplorerMenuDispatch::Duplicated(dest) => {
            let selected = dest.clone();
            super::reduce::with_controller(state, |c| {
                c.invalidate_quick_open_index();
                c.refresh_workspace()?;
                c.select_explorer_path(selected);
                Ok(())
            })?;
            state.shell.notice = Some(tr_args("dialog-explorer-duplicated", &[("path", ArgValue::Str(&dest))]));
        }
        ExplorerMenuDispatch::CopyClipboardText(text) => {
            state.pending_commands.push(PlatformCommand::SetClipboardText { text });
        }
        ExplorerMenuDispatch::OpenTerminalAt(abs_dir) => {
            let cmd = state.shell.settings.terminal_shell.command();
            state.shell.activate_panel(PanelId::Terminal);
            state.shell.active_input = ActiveInput::Terminal;
            crate::workbench_app::sync_terminal_geometry_for_state(state);
            let _ = super::reduce::with_controller(state, |c| {
                c.terminal_slot_mut().open_in_directory_preserving_root(cmd, &abs_dir).map(|_| ())
            });
        }
        ExplorerMenuDispatch::PlatformCommand(cmd) => state.pending_commands.push(cmd),
        ExplorerMenuDispatch::ShowFileHistory(p) => super::palette_edit_ops::show_file_history_in_git_log(state, &p),
        ExplorerMenuDispatch::CompareWithBranch(p) => crate::workbench_app::emit::overlays::compare_branch::open_for_path(state, &p),
    }
    Ok(())
}

#[cfg(test)]
#[path = "explorer_drag/tests.rs"]
mod tests;
