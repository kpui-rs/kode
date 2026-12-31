// @author kongweiguang
#![deny(unsafe_code)]

//! Explorer anchor reconciliation, multi-select, clipboard, Speed Search, and inline `NameInput`.

use crate::explorer::name_input::{NameInputKeyAction, NameInputMode, NameInputOutcome};
use crate::explorer::ops::ExplorerClipboardMode;
use crate::explorer::scroll_anchor::ExplorerScrollAnchor;
use crate::explorer::{ExplorerKey, ExplorerKeyOutcome};
use crate::theme::metrics::TREE_ROW;
use crate::workbench_app::emit::project::explorer::{
    InlineNameMirror, new_popup, set_cut_paths_mirror, set_inline_name_mirror,
    set_speed_search_badge_mirror,
};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PanelId;

/// Returns the initial byte selection range for inline Explorer rename (`F2` / context menu).
#[cfg(test)]
#[must_use]
pub(crate) fn rename_initial_selection(name: &str, is_dir: bool) -> (usize, usize) {
    crate::explorer::name_input::stem_selection_range(name, is_dir)
}

/// Unwinds Explorer `New` popup, inline creation, or `Ctrl+X` cut state on `Escape`.
pub(crate) fn try_handle_escape(state: &mut WorkbenchState) -> bool {
    new_popup::try_handle_escape(state)
}

/// Routes Explorer keys including `Ctrl+C/X/V/A`, `Alt+Insert`, `Shift+Up/Down`, and Speed Search.
pub(crate) fn handle_key(state: &mut WorkbenchState, vk: u32, modifiers: u16) -> Option<bool> {
    use super::{MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT};
    if !state.shell.is_active(PanelId::Project) { return None; }
    if let Some(handled) = new_popup::handle_popup_key(vk, modifiers, MOD_ALT) { return Some(handled); }
    if let Some(handled) = new_popup::handle_create_key(state, vk, modifiers) { return Some(handled); }
    if let Some(handled) = handle_inline_name_key(state, vk, modifiers) { return Some(handled); }
    let has_ctrl = (modifiers & MOD_CONTROL) != 0;
    let has_shift = (modifiers & MOD_SHIFT) != 0;
    if vk == 0x2D && modifiers == MOD_ALT && !state.shell.w6.explorer_filter_focused
        && (state.shell.w6.explorer_tree_focused || state.shell.panel_focus == Some(PanelId::Project)) {
        new_popup::open_for_state(state);
        return Some(true);
    }
    if (modifiers & (MOD_ALT | MOD_META)) != 0 { return None; }
    // Ctrl+Shift+E toggles the inline Explorer file filter bar whenever Project dock is active.
    if vk == 0x45 && has_ctrl && has_shift {
        if state.shell.w6.explorer_filter_open {
            state.shell.w6.close_explorer_filter();
        } else {
            state.shell.w6.explorer_filter_open = true;
            state.shell.w6.explorer_filter_focused = true;
        }
        let _ = reconcile(state);
        return Some(true);
    }
    if !state.shell.w6.explorer_tree_focused || state.shell.w6.explorer_filter_focused { return None; }
    if !has_ctrl && let Some(handled) = handle_speed_search_key(state, vk) { return Some(handled); }
    if vk == 0x1B && try_handle_escape(state) { return Some(true); }
    let key = match (vk, has_ctrl, has_shift) {
        (0x43, true, false) => ExplorerKey::Copy,
        (0x58, true, false) => ExplorerKey::Cut,
        (0x56, true, false) => ExplorerKey::Paste,
        (0x41, true, false) => ExplorerKey::SelectAll,
        (0x26, false, true) => ExplorerKey::ShiftUp,
        (0x28, false, true) => ExplorerKey::ShiftDown,
        (0x26, false, false) => ExplorerKey::Up,
        (0x28, false, false) => ExplorerKey::Down,
        (0x25, false, false) => ExplorerKey::Left,
        (0x27, false, false) => ExplorerKey::Right,
        (0x24, false, false) => ExplorerKey::Home,
        (0x23, false, false) => ExplorerKey::End,
        (0x0D, false, false) => ExplorerKey::Enter,
        (0x20, false, false) => ExplorerKey::Space,
        (0x71, false, false) => ExplorerKey::F2,
        (0x2E, false, false) => ExplorerKey::Delete,
        _ => return None,
    };
    if has_ctrl {
        state.shell.suppress_ctrl_char = match vk {
            0x43 => Some('c'), 0x58 => Some('x'), 0x56 => Some('v'), 0x41 => Some('a'), _ => None,
        };
    }
    state.shell.w6.explorer_click.reset();
    let _ = reconcile(state);
    let filter = state.shell.w6.active_explorer_filter().to_owned();
    let outcome = state.controller.try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| c.navigate_explorer(&filter, key));
    apply_explorer_key_outcome(state, outcome);
    if vk == 0x20 && !has_ctrl { state.shell.suppress_ctrl_char = Some(' '); }
    let _ = reconcile(state);
    Some(true)
}

/// Applies the outcome emitted by `KodeWorkbench::navigate_explorer`.
fn apply_explorer_key_outcome(state: &mut WorkbenchState, outcome: Result<ExplorerKeyOutcome, String>) {
    match outcome {
        Ok(ExplorerKeyOutcome::SelectionChanged(_)) => {
            state.shell.w6.pending_explorer_reveal = true;
            let _ = super::reconcile_explorer_reveal(state);
        }
        Ok(ExplorerKeyOutcome::ToggleExpand(_)) | Ok(ExplorerKeyOutcome::Noop) => {}
        Ok(ExplorerKeyOutcome::OpenFile(path)) => {
            let res = state.controller.try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_string())
                .and_then(|mut c| c.open_file_routed(&path));
            match res {
                Ok(preview) => {
                    state.shell.preview_active = preview.is_some();
                    // Enter explicitly opens the file for editing and transfers focus to Editor.
                    state.shell.focus_editor();
                    crate::workbench_app::controller::persist_default_session(state);
                }
                Err(error) => state.shell.notice = Some(error),
            }
        }
        Ok(ExplorerKeyOutcome::StartRename(path)) => {
            if let Err(error) = begin_explorer_rename(state, &path) { state.shell.notice = Some(error); }
        }
        Ok(ExplorerKeyOutcome::RequestTrash(path)) => {
            if let Err(error) = begin_explorer_trash(state, &path) { state.shell.notice = Some(error); }
        }
        Ok(ExplorerKeyOutcome::RequestTrashBatch(paths)) => {
            if let Err(error) = begin_explorer_trash_batch(state, &paths) { state.shell.notice = Some(error); }
        }
        Ok(ExplorerKeyOutcome::CopyPaths(paths)) => stage_explorer_clipboard(state, &paths, false),
        Ok(ExplorerKeyOutcome::CutPaths(paths)) => stage_explorer_clipboard(state, &paths, true),
        Ok(ExplorerKeyOutcome::PasteInto(dest)) => {
            if let Err(error) = paste_explorer_clipboard(state, &dest) { state.shell.notice = Some(error); }
        }
        Err(error) => state.shell.notice = Some(error),
    }
}

/// Stages deduplicated paths for `Ctrl+C` (`cut=false`) or `Ctrl+X` (`cut=true`).
fn stage_explorer_clipboard(state: &mut WorkbenchState, paths: &[String], cut: bool) {
    let mode = if cut { ExplorerClipboardMode::Cut } else { ExplorerClipboardMode::Copy };
    let res = state.controller.try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| {
            let expected_gen = c.workspace_gen();
            c.explorer_ops_mut().stage_clipboard_roots(mode, paths, expected_gen).map_err(|e| e.to_string())
        });
    match res {
        Ok(count) => {
            state.shell.w6.explorer_clipboard_count = count;
            state.shell.w6.explorer_clipboard_cut = cut;
            set_cut_paths_mirror(if cut { paths.to_vec() } else { Vec::new() });
            state.shell.notice = Some(format!("{} {count} item(s)", if cut { "Cut" } else { "Copied" }));
        }
        Err(error) => state.shell.notice = Some(error),
    }
}

/// Pastes staged clipboard entries into `dest_dir`, rewriting open paths on moves.
fn paste_explorer_clipboard(state: &mut WorkbenchState, dest_dir: &str) -> Result<(), String> {
    let outcome = {
        let mut c = state.controller.try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_string())?;
        let expected_gen = c.workspace_gen();
        let ops = kode_core::workspace::FileOpLifecycle::new(std::path::PathBuf::from(c.workspace_root_str()));
        let outcome = c.explorer_ops_mut().paste_clipboard_into(&ops, dest_dir, expected_gen)
            .map_err(|e| e.to_string())?;
        if !outcome.rewrites.is_empty() {
            c.note_explorer_renames(&outcome.rewrites);
            c.apply_path_rewrites(&outcome.rewrites);
        }
        if !outcome.applied.is_empty() {
            c.invalidate_quick_open_index();
            c.refresh_workspace()?;
            if let Some(first) = outcome.applied.first() { c.select_explorer_path(first.clone()); }
        }
        outcome
    };
    if !outcome.applied.is_empty() {
        state.shell.w6.explorer_clipboard_cut = false;
        set_cut_paths_mirror(Vec::new());
        state.shell.notice = Some(format!("Pasted {} item(s)", outcome.applied.len()));
    } else if let Some(conflict) = outcome.conflicts.first() {
        state.shell.notice = Some(conflict.clone());
    }
    Ok(())
}

/// Routes committed text into inline `NameInput` or Speed Search when the tree is focused.
pub(crate) fn try_handle_speed_search_text(state: &mut WorkbenchState, text: &str) -> Option<bool> {
    if !state.shell.is_active(PanelId::Project) { return None; }
    if let Some(handled) = new_popup::handle_create_text(text) { return Some(handled); }
    if let Some(handled) = handle_inline_name_text(state, text) { return Some(handled); }
    let held_chord = (state.shell.held_mods & (super::MOD_CONTROL | super::MOD_ALT | super::MOD_META)) != 0;
    if held_chord
        || !state.shell.w6.explorer_tree_focused
        || state.shell.w6.explorer_filter_open
        || !crate::explorer::speed_search::should_trigger_speed_search(text)
    {
        return None;
    }
    let matched = state.controller.try_borrow_mut().ok().and_then(|mut c| c.explorer_speed_search_push(text));
    sync_speed_search_mirror(state);
    if matched.is_some() {
        state.shell.w6.pending_explorer_reveal = true;
        let _ = super::reconcile_explorer_reveal(state);
    }
    let _ = reconcile(state);
    Some(true)
}

/// Syncs the Speed Search badge mirror from live controller state.
fn sync_speed_search_mirror(state: &WorkbenchState) {
    let badge = state.controller.try_borrow().ok().and_then(|c| {
        let ss = c.explorer_speed_search();
        ss.is_active().then(|| (ss.query().to_owned(), ss.current_index(), ss.matches().len()))
    });
    set_speed_search_badge_mirror(badge);
}

/// Handles `Up`/`Down`/`Back`/`Enter`/`Esc` while Speed Search is active.
fn handle_speed_search_key(state: &mut WorkbenchState, vk: u32) -> Option<bool> {
    let active = state.controller.try_borrow().ok().is_some_and(|c| c.explorer_speed_search().is_active());
    if !active { return None; }
    match vk {
        0x1B => {
            if let Ok(mut c) = state.controller.try_borrow_mut() { let _ = c.explorer_speed_search_clear(); }
            set_speed_search_badge_mirror(None);
            Some(true)
        }
        0x08 => {
            if let Ok(mut c) = state.controller.try_borrow_mut() { let _ = c.explorer_speed_search_pop(); }
            sync_speed_search_mirror(state);
            Some(true)
        }
        0x26 | 0x28 => {
            if let Ok(mut c) = state.controller.try_borrow_mut() { let _ = c.explorer_speed_search_step(vk == 0x28); }
            sync_speed_search_mirror(state);
            state.shell.w6.pending_explorer_reveal = true;
            let _ = super::reconcile_explorer_reveal(state);
            Some(true)
        }
        0x0D => {
            let target = state.controller.try_borrow_mut().ok().and_then(|mut c| {
                let hit = c.explorer_speed_search().current_path().map(str::to_owned);
                let _ = c.explorer_speed_search_clear();
                hit
            });
            set_speed_search_badge_mirror(None);
            if let Some(path) = target {
                let _ = state.controller.try_borrow_mut().map(|mut c| {
                    if std::path::Path::new(&c.workspace_root_str()).join(&path).is_dir() {
                        let _ = c.expand_directory(&path);
                    } else {
                        let _ = c.open_file_routed(&path);
                    }
                });
            }
            Some(true)
        }
        _ => None,
    }
}

/// Syncs inline `NameInput` caret, selection, and validation error into the emitter mirror.
pub(crate) fn sync_inline_name_mirror(state: &WorkbenchState) {
    let mirror = state.controller.try_borrow().ok().and_then(|c| {
        let input = c.explorer_ops().name_input()?;
        let target_path = match input.mode() {
            NameInputMode::Rename { target_path, .. } => target_path.clone(),
            #[cfg(test)]
            NameInputMode::Create { base_dir, .. } => base_dir.clone(),
        };
        let (before, selected, after) = input.selection_parts();
        Some(InlineNameMirror {
            target_path, before: before.to_owned(), selected: selected.to_owned(),
            after: after.to_owned(), error: input.error().map(str::to_owned),
        })
    });
    set_inline_name_mirror(mirror);
}

/// Handles editable keys for the inline tree `NameInput` row.
pub(crate) fn handle_inline_name_key(state: &mut WorkbenchState, vk: u32, modifiers: u16) -> Option<bool> {
    if state.shell.w6.explorer_rename_prompt.is_none() && state.shell.new_entry_prompt.is_none() {
        let had_stale = state.controller.try_borrow_mut().ok().is_some_and(|mut c| {
            let stale = c.explorer_ops().name_input().is_some();
            if stale { c.explorer_ops_mut().cancel_inline_name_input(); }
            stale
        });
        if had_stale { set_inline_name_mirror(None); }
        return None;
    }
    let action = {
        let mut c = state.controller.try_borrow_mut().ok()?;
        let input = c.explorer_ops_mut().name_input_mut()?;
        let action = input.apply_virtual_key(vk, modifiers);
        if action == NameInputKeyAction::Updated
            && let Some((_, draft)) = state.shell.w6.explorer_rename_prompt.as_mut()
        {
            *draft = input.text().to_owned();
        }
        action
    };
    match action {
        NameInputKeyAction::Ignored => None,
        NameInputKeyAction::Updated => { sync_inline_name_mirror(state); Some(true) }
        NameInputKeyAction::CopySelection => {
            let selected = state.controller.try_borrow().ok()
                .and_then(|c| c.explorer_ops().name_input().map(|i| i.selected_text().to_owned()));
            if let Some(text) = selected && !text.is_empty() {
                state.pending_commands.push(kpui::platform::PlatformCommand::SetClipboardText { text });
            }
            Some(true)
        }
        NameInputKeyAction::Cancel => {
            state.shell.w6.explorer_rename_prompt = None;
            state.shell.new_entry_prompt = None;
            if let Ok(mut c) = state.controller.try_borrow_mut() { c.explorer_ops_mut().cancel_inline_name_input(); }
            set_inline_name_mirror(None);
            Some(true)
        }
        NameInputKeyAction::Confirm => { confirm_inline_name(state); Some(true) }
    }
}

/// Validates and commits the active inline `NameInput`, retaining inline errors on failure.
fn confirm_inline_name(state: &mut WorkbenchState) {
    let res = state.controller.try_borrow_mut().ok().map(|mut c| {
        let expected_gen = c.workspace_gen();
        let ops = kode_core::workspace::FileOpLifecycle::new(std::path::PathBuf::from(c.workspace_root_str()));
        let res = c.explorer_ops_mut().confirm_inline_name_input(&ops, expected_gen);
        if let Ok(ref ok) = res {
            match ok {
                NameInputOutcome::Renamed(rw) => {
                    c.note_explorer_renames(std::slice::from_ref(rw));
                    c.apply_path_rewrites(std::slice::from_ref(rw));
                    c.invalidate_quick_open_index();
                    let _ = c.refresh_workspace();
                }
                #[cfg(test)]
                NameInputOutcome::Created { rel_path, .. } => {
                    c.invalidate_quick_open_index();
                    let _ = c.refresh_workspace();
                    c.select_explorer_path(rel_path.clone());
                }
                NameInputOutcome::NoChange => {}
            }
        }
        res
    });
    match res {
        Some(Ok(_)) => {
            state.shell.w6.explorer_rename_prompt = None;
            state.shell.new_entry_prompt = None;
            set_inline_name_mirror(None);
        }
        Some(Err(err)) => { state.shell.notice = Some(err); sync_inline_name_mirror(state); }
        None => {}
    }
}

/// Inserts committed text (including IME) into the active inline `NameInput` row.
pub(crate) fn handle_inline_name_text(state: &mut WorkbenchState, text: &str) -> Option<bool> {
    if state.shell.w6.explorer_rename_prompt.is_none() && state.shell.new_entry_prompt.is_none() {
        return None;
    }
    let updated = {
        let mut c = state.controller.try_borrow_mut().ok()?;
        let input = c.explorer_ops_mut().name_input_mut()?;
        if !input.insert_text(text) { return Some(false); }
        input.text().to_owned()
    };
    if let Some((_, draft)) = state.shell.w6.explorer_rename_prompt.as_mut() { *draft = updated; }
    sync_inline_name_mirror(state);
    Some(true)
}

/// Starts inline `F2` rename with stem pre-selection (`.gitignore` selects all).
fn begin_explorer_rename(state: &mut WorkbenchState, path: &str) -> Result<(), String> {
    let base_name = path.rsplit('/').next().unwrap_or(path).to_owned();
    {
        let mut c = state.controller.try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_string())?;
        let expected_gen = c.workspace_gen();
        let is_dir = std::path::Path::new(&c.workspace_root_str()).join(path).is_dir();
        c.explorer_ops_mut().begin_inline_rename(path, is_dir, expected_gen)
            .map_err(|e| e.to_string())?;
    }
    state.shell.w6.explorer_rename_prompt = Some((path.to_owned(), base_name));
    sync_inline_name_mirror(state);
    Ok(())
}

/// Opens batch trash confirmation for multi-selected deduplicated roots.
fn begin_explorer_trash_batch(state: &mut WorkbenchState, paths: &[String]) -> Result<(), String> {
    let (first, is_dir, roots) = {
        let mut c = state.controller.try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_string())?;
        let expected_gen = c.workspace_gen();
        let roots = c.explorer_ops_mut().request_trash_batch(paths, expected_gen)
            .map_err(|e| e.to_string())?;
        let Some(first) = roots.first().cloned() else { return Ok(()); };
        let is_dir = std::path::Path::new(&c.workspace_root_str()).join(&first).is_dir();
        (first, is_dir, roots)
    };
    let count = roots.len();
    crate::workbench_app::emit::project::explorer::set_trash_batch_mirror(roots);
    state.shell.w6.explorer_trash_confirm = Some((first, is_dir));
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "explorer-trash-confirm-batch-notice",
        &[("count", kode_core::i18n::ArgValue::Int(count as i64))],
    ));
    Ok(())
}

/// Opens the trash confirmation for `path`, resolving whether it is a directory up front.
fn begin_explorer_trash(state: &mut WorkbenchState, path: &str) -> Result<(), String> {
    let is_dir = {
        let mut c = state.controller.try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_string())?;
        let expected_gen = c.workspace_gen();
        let is_dir = std::path::Path::new(&c.workspace_root_str()).join(path).is_dir();
        c.explorer_ops_mut().state_mut().request_trash(path, is_dir, expected_gen)
            .map_err(|e| e.to_string())?;
        is_dir
    };
    crate::workbench_app::emit::project::explorer::set_trash_batch_mirror(Vec::new());
    state.shell.w6.explorer_trash_confirm = Some((path.to_owned(), is_dir));
    Ok(())
}

/// Keeps the shell offset and the row identity synchronized after a projection change.
pub(crate) fn reconcile(state: &mut WorkbenchState) -> bool {
    let Ok(controller) = state.controller.try_borrow() else { return false; };
    let diff = controller.is_diff_toolbar_active();
    let drawer = state.shell.drawer_mode_with_diff(state.shell.viewport_height, diff);
    let visible = crate::explorer::viewport::visible_rows(
        controller.pane_heights(), state.shell.viewport_height, drawer, diff,
        state.shell.w6.explorer_filter_open,
    ).max(1);
    let scroll = state.shell.w6.scroll.explorer;
    let anchor = &state.shell.w6.explorer_scroll_anchor;
    let (next, anchor) = controller.with_explorer_projected_rows(
        state.shell.w6.active_explorer_filter(),
        |rows| {
            if rows.is_empty() { return (0, ExplorerScrollAnchor::default()); }
            let (next, intra) = if anchor.anchor_key.is_none() || scroll != anchor.fallback_ordinal {
                (scroll.min(rows.len().saturating_sub(visible)), 0.0)
            } else {
                controller.resolve_explorer_anchor(anchor, rows, visible)
            };
            let mut captured = ExplorerScrollAnchor::capture(
                rows, next, intra, TREE_ROW, controller.explorer_projection_generation(),
            );
            if anchor.anchor_key == captured.anchor_key && anchor.anchor_path == captured.anchor_path {
                captured.projection_gen = anchor.projection_gen;
            }
            (next, captured)
        },
    );
    state.shell.w6.scroll.explorer = next;
    state.shell.w6.explorer_scroll_anchor = anchor;
    next != scroll
}

/// Hit-tests visible compacted or truncated Explorer rows and returns the resolved full-path tooltip.
pub(crate) fn hit_test_explorer_row_tooltip(
    state: &WorkbenchState,
    ctx: &kpui::prelude::EventCtx<'_>,
    pos: kpui::prelude::Point<kpui::prelude::Px>,
) -> Option<(crate::workbench_app::emit::overlays::tooltip::TooltipTargetId, kpui::prelude::Rect<kpui::prelude::Px>, String)> {
    use crate::workbench_app::emit::overlays::tooltip::TooltipTargetId;
    use crate::workbench_app::emit::project::explorer::explorer_row_tooltip_for_width;
    use crate::workbench_app::shell_state::SideDockVisibility;
    if !state.shell.left.open || state.shell.left.active != PanelId::Project { return None; }
    let controller = state.controller.try_borrow().ok()?;
    let diff = controller.is_diff_toolbar_active();
    let drawer = state.shell.drawer_mode_with_diff(state.shell.viewport_height, diff);
    let visible = crate::explorer::viewport::visible_rows(
        controller.pane_heights(), state.shell.viewport_height, drawer, diff,
        state.shell.w6.explorer_filter_open,
    );
    let vis = SideDockVisibility { left: state.shell.left.open, right: state.shell.right.open };
    let dock_w = state.w10.layout_prefs.effective_left_width(state.shell.viewport_width, vis);
    let offset = state.shell.w6.scroll.explorer;
    controller.with_explorer_projected_rows(state.shell.w6.active_explorer_filter(), |rows| {
        let slice = rows.get(offset..offset.saturating_add(visible).min(rows.len()))?;
        for row in slice {
            let Some(rect) = ctx.node_bounds(kpui::prelude::LocalNodeKey::row(row.key)) else { continue; };
            let inside = pos.x.0 >= rect.origin.x.0 && pos.x.0 < rect.origin.x.0 + rect.size.width.0
                && pos.y.0 >= rect.origin.y.0 && pos.y.0 < rect.origin.y.0 + rect.size.height.0;
            if inside {
                return explorer_row_tooltip_for_width(dock_w, row)
                    .map(|text| (TooltipTargetId::ExplorerRow(row.key.get().get()), rect, text));
            }
        }
        None
    })
}

#[cfg(test)]
mod tests;
