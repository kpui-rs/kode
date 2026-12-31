// @author kongweiguang
#![deny(unsafe_code)]

//! Route payload codecs and reducer dispatch for Explorer drag-and-drop moves.

use std::path::PathBuf;

use kode_core::i18n::ArgValue;
use kode_core::workspace::FileOpLifecycle;

use super::WorkbenchState;
use crate::explorer::ops::DropRejectReason;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::project::explorer as ex_ui;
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
#[cfg(test)]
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

/// Encodes explicitly selecting Explorer sibling sort mode (`Name` or `Type`).
pub(crate) const fn encode_set_sort_mode(
    mode: crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode,
) -> u64 {
    24 | ((mode as u64) << 8)
}

/// Encodes toggling whether Explorer keeps folders grouped above files.
pub(crate) const fn encode_toggle_folders_first() -> u64 {
    25
}

/// Encodes selecting an Explorer row without reusing a directory toggle action.
pub(crate) const fn encode_row_click(path_id: u64, directory: bool) -> u64 {
    (if directory { 14 } else { 15 }) | (path_id << 8)
}

/// Updates pointer coordinates for a pending or active Explorer drag (4px arming threshold).
pub(crate) fn update_drag_pointer(state: &mut WorkbenchState, x: f32, y: f32, copy_mode: bool) -> bool {
    let Ok(mut c) = state.controller.try_borrow_mut() else { return false; };
    let armed = c.explorer_ops_mut().drag_mut().update_pointer(x, y, copy_mode);
    let copy_active = armed && c.explorer_ops().drag().is_copy_mode();
    let mut hover_invalid = false;
    ex_ui::set_drag_copy_mirror(copy_active);
    if let Some(hover) = c.explorer_ops().drag_hover_dir() {
        hover_invalid = !is_drop_target_valid(c.explorer_ops().drag_sources(), hover, copy_active);
        ex_ui::set_drag_hover_invalid_mirror(hover_invalid);
    }
    let ghost = armed
        .then(|| {
            ex_ui::DragGhostSnapshot::from_sources(
                c.explorer_ops().drag_sources(),
                ex_ui::DragGhostMode::from_copy_flag(copy_active),
                Some((x, y)),
                ex_ui::DropHoverValidity::from_invalid_flag(hover_invalid),
            )
        })
        .flatten();
    ex_ui::set_drag_ghost_mirror(ghost);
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
    if tag == 21 { let _ = ex_ui::new_popup::close_new_popup(); return Ok(()); }
    if tag == 22 { let _ = ex_ui::new_popup::select_item(path_id as usize); return Ok(()); }
    if matches!(tag, 10..=13 | 19 | 20 | 23..=25) {
        return reduce_explorer_filter_action(state, tag, path_id);
    }
    if let Some(handled) = dispatch_click_or_mode(state, tag, path_id)? {
        return Ok(handled);
    }
    if tag == 0 {
        state.shell.w6.explorer_drag_hover = None;
        helpers::clear_drag_mirrors();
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
    let (next_hover, outcome) = apply_drag_tag(state, tag, path, origin)?;
    if tag == 1 {
        ex_ui::set_drag_active_mirror(true);
        ex_ui::set_drag_hover_invalid_mirror(false);
    } else if matches!(tag, 3 | 4) {
        helpers::clear_drag_mirrors();
    }
    state.shell.w6.explorer_drag_hover = next_hover;
    match outcome {
        DragTagOutcome::None => {}
        DragTagOutcome::Committed(feedback) => helpers::notify_drag_committed(state, feedback),
        DragTagOutcome::Rejected(detail) => helpers::notify_drag_rejected(state, &detail),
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
        16 => { ex_ui::set_drag_copy_mirror(path_id != 0); super::reduce::with_controller(state, |c| { c.explorer_ops_mut().drag_mut().set_copy_mode(path_id != 0); Ok(()) }).map(Some) }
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

/// Side-effect feedback emitted after applying one Explorer drag lifecycle tag.
enum DragTagOutcome {
    None,
    Committed(helpers::DragCommitFeedback),
    Rejected(String),
}

/// Applies one drag lifecycle tag inside a scoped controller borrow.
fn apply_drag_tag(
    state: &mut WorkbenchState,
    tag: u64,
    path: Option<String>,
    pointer_origin: Option<(f32, f32)>,
) -> Result<(Option<String>, DragTagOutcome), String> {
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
                    ex_ui::set_drag_ghost_mirror(None);
                } else {
                    let _ = c.explorer_ops_mut().begin_drag(sources, ws_gen);
                    ex_ui::set_drag_ghost_mirror(ex_ui::DragGhostSnapshot::from_sources(
                        c.explorer_ops().drag_sources(),
                        ex_ui::DragGhostMode::Move,
                        None,
                        ex_ui::DropHoverValidity::Valid,
                    ));
                }
            }
            Ok((None, DragTagOutcome::None))
        }
        2 => {
            if let Some(dir) = path && c.explorer_ops().drag().is_active() {
                let copy_mode = c.explorer_ops().drag().is_copy_mode();
                let valid = is_drop_target_valid(c.explorer_ops().drag_sources(), &dir, copy_mode);
                ex_ui::set_drag_hover_invalid_mirror(!valid);
                ex_ui::set_drag_ghost_invalid(!valid);
                let collapsed = valid && c.explorer_is_collapsed_dir(&dir);
                c.explorer_ops_mut().drag_mut().update_hover_timed(Some(dir), collapsed, std::time::Instant::now());
            }
            Ok((c.explorer_ops().drag_hover_dir().map(str::to_owned), DragTagOutcome::None))
        }
        3 => path.map_or(Ok((None, DragTagOutcome::None)), |target| commit_or_cancel_self(&mut c, &target)),
        4 => {
            if !c.explorer_ops().drag().is_armed() {
                c.explorer_ops_mut().cancel_drag();
                return Ok((None, DragTagOutcome::None));
            }
            match c.explorer_ops().drag_hover_dir().map(str::to_owned) {
                Some(target) => commit_or_cancel_self(&mut c, &target),
                None => { c.explorer_ops_mut().cancel_drag(); Ok((None, DragTagOutcome::None)) }
            }
        }
        5 => {
            if let Some(dir) = path && c.explorer_ops().drag_hover_dir() == Some(dir.as_str()) {
                c.explorer_ops_mut().hover_drop_target(None);
                ex_ui::set_drag_hover_invalid_mirror(false);
                ex_ui::set_drag_ghost_invalid(false);
            }
            Ok((c.explorer_ops().drag_hover_dir().map(str::to_owned), DragTagOutcome::None))
        }
        _ => Ok((None, DragTagOutcome::None)),
    }
}

/// Cancels silently when clicking a single folder; commits moves/copies and reports feedback.
fn commit_or_cancel_self(
    c: &mut KodeWorkbench,
    target_dir: &str,
) -> Result<(Option<String>, DragTagOutcome), String> {
    let copy_mode = c.explorer_ops().drag().is_copy_mode();
    if !copy_mode && c.explorer_ops().drag_sources() == [target_dir] {
        c.explorer_ops_mut().cancel_drag();
        return Ok((None, DragTagOutcome::None));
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
            let feedback = helpers::format_drag_commit_feedback(&outcome, target_dir, copy_mode);
            Ok((None, feedback.map_or(DragTagOutcome::None, DragTagOutcome::Committed)))
        }
        Err(DropRejectReason::NoActiveDrag) => Ok((None, DragTagOutcome::None)),
        Err(reason) => Ok((None, DragTagOutcome::Rejected(helpers::format_drop_reject_reason(&reason)))),
    }
}

/// Handles inline Explorer filter toggle/focus/clear/close and view-option actions without extra route slots.
fn reduce_explorer_filter_action(state: &mut WorkbenchState, tag: u64, payload: u64) -> Result<(), String> {
    use crate::workbench_app::shell_state::PopupKind;
    if matches!(tag, 10 | 19 | 20 | 23..=25) && state.shell.open_popup == Some(PopupKind::ExplorerMore) {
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
        19 | 20 | 23..=25 => helpers::reduce_explorer_view_option(state, tag, payload)?,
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
    let res = {
        let mut c = super::reduce::controller_mut(state)?;
        let expected_gen = c.workspace_gen();
        let file_ops_clone = FileOpLifecycle::new(PathBuf::from(c.workspace_root_str()));
        c.explorer_ops_mut().state_mut().open_context_menu(&target, is_dir, expected_gen)
            .and_then(|()| c.explorer_ops_mut().execute_menu_action(&file_ops_clone, window, desc.action, expected_gen))
    };
    let dispatch = match res {
        Ok(dispatch) => dispatch,
        Err(err) => { helpers::notify_explorer_error(state, desc.action, &target, &err.to_string()); return Ok(()); }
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
    use crate::workbench_app::controller::explorer_ops::ExplorerMenuDispatch as D;
    use crate::workbench_app::emit::project::explorer::set_cut_paths_mirror;
    use crate::workbench_app::shell_state::NewEntryPrompt;
    use kpui::platform::PlatformCommand;
    match dispatch {
        D::OpenNewEntryPrompt { is_dir, base_dir } => state.shell.new_entry_prompt = Some(NewEntryPrompt {
            is_dir, base_dir, input: String::new(), error: None,
        }),
        D::RenameStarted => {
            let base_name = target.rsplit('/').next().unwrap_or(&target).to_owned();
            state.shell.w6.explorer_rename_prompt = Some((target, base_name));
            crate::workbench_app::input::explorer_view::sync_inline_name_mirror(state);
        }
        D::TrashConfirmationOpened => { ex_ui::set_trash_batch_mirror(Vec::new()); state.shell.w6.explorer_trash_confirm = Some((target, is_dir)); }
        D::ClipboardStaged(mode) => {
            let is_cut = mode == ExplorerClipboardMode::Cut;
            let key = if is_cut { "dialog-explorer-cut" } else { "dialog-explorer-copied" };
            state.shell.w6.explorer_clipboard_count = 1;
            state.shell.w6.explorer_clipboard_cut = is_cut;
            set_cut_paths_mirror(if is_cut { vec![target.clone()] } else { Vec::new() });
            state.shell.notice = Some(tr_args(key, &[("target", ArgValue::Str(&target))]));
        }
        D::PasteCompleted(outcome) => {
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
        D::Duplicated(dest) => {
            let selected = dest.clone();
            super::reduce::with_controller(state, |c| {
                c.invalidate_quick_open_index(); c.refresh_workspace()?; c.select_explorer_path(selected); Ok(())
            })?;
            state.shell.notice = Some(tr_args("dialog-explorer-duplicated", &[("path", ArgValue::Str(&dest))]));
        }
        D::CopyClipboardText(text) => {
            helpers::notify_copied_path(state, &text);
            state.pending_commands.push(PlatformCommand::SetClipboardText { text });
        }
        D::OpenTerminalAt(abs_dir) => helpers::apply_open_terminal_at(state, &abs_dir),
        D::PlatformCommand(cmd) => state.pending_commands.push(cmd),
        D::ShowFileHistory(p) => super::palette_edit_ops::show_file_history_in_git_log(state, &p),
        D::CompareWithBranch(p) => crate::workbench_app::emit::overlays::compare_branch::open_for_path(state, &p),
    }
    Ok(())
}

#[cfg(test)]
#[path = "explorer_drag/action_tests.rs"]
mod action_tests;

#[cfg(test)]
#[path = "explorer_drag/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "explorer_drag/w56_tests.rs"]
mod w56_tests;
