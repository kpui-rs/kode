// @author kongweiguang
#![deny(unsafe_code)]

//! Default Windows tab keybindings (`Ctrl+F4`, `Ctrl+Tab` MRU, `Alt+Left/Right`, `Ctrl+Alt+Left/Right`).

#[path = "tabs/nav.rs"]
pub(crate) mod nav;

use kode_core::services::ViewId;

use super::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

pub(super) const VK_CONTROL: u32 = 0x11;
const VK_B: u32 = 0x42;
const VK_E: u32 = 0x45;
const VK_L: u32 = 0x4C;
const VK_T: u32 = 0x54;
const VK_F4: u32 = 0x73;
const VK_F6: u32 = 0x75;

/// Handles tab-bar key-up events (commits `Ctrl+Tab` MRU overlay on `Ctrl` release).
pub(super) fn handle_tab_key_up(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    if virtual_key == VK_CONTROL && state.shell.w6.tabs_ui.mru_overlay_open {
        return Some(commit_mru_selection(state));
    }
    None
}

/// Scrolls the overflowing tab rail horizontally when the pointer wheel moves over the tab bar.
pub(super) fn try_scroll_tabbar(state: &mut WorkbenchState, delta_x: f32, delta_y: f32) -> bool {
    let on_tabbar = state
        .shell
        .w6
        .last_pointer_pos
        .is_some_and(|p| p.y.0 >= 32.0 && p.y.0 <= 68.0);
    if !on_tabbar {
        return false;
    }
    let tab_count = state
        .controller
        .try_borrow()
        .map_or(0, |c| c.live_tab_view_ids().len());
    if tab_count <= 1 {
        return false;
    }
    let raw_delta = if delta_x.abs() > 0.01 { delta_x } else { delta_y };
    if raw_delta.abs() <= 0.01 {
        return false;
    }
    let step = if raw_delta > 0.0 { -1 } else { 1 };
    state.shell.w6.tabs_ui.scroll_tabs_by(step, tab_count);
    true
}

/// Handles default Windows tab shortcuts while leaving `Ctrl+W` free for Extend Selection.
pub(super) fn handle_tab_key_down(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    // Inline Shift+F6 rename input owns Enter/Escape when active.
    if state.shell.w6.tabs_ui.rename.is_some() {
        return match virtual_key {
            VK_ESCAPE => {
                state.shell.w6.tabs_ui.rename = None;
                Some(true)
            }
            VK_RETURN => Some(commit_tab_rename(state)),
            _ => None,
        };
    }

    // Active MRU switcher overlay intercepts Tab / Enter / Escape without mutating MRU order.
    if state.shell.w6.tabs_ui.mru_overlay_open {
        match virtual_key {
            VK_ESCAPE => {
                state.shell.w6.tabs_ui.cancel_mru_overlay();
                return Some(true);
            }
            VK_RETURN => return Some(commit_mru_selection(state)),
            VK_TAB if exact_mods == MOD_CONTROL || exact_mods == (MOD_CONTROL | MOD_SHIFT) => {
                let reverse = (exact_mods & MOD_SHIFT) != 0;
                return Some(step_mru_overlay(state, reverse));
            }
            _ => {}
        }
    }

    // Ctrl+Tab / Ctrl+Shift+Tab: open MRU tab switcher overlay.
    if virtual_key == VK_TAB
        && (exact_mods == MOD_CONTROL || exact_mods == (MOD_CONTROL | MOD_SHIFT))
    {
        let reverse = (exact_mods & MOD_SHIFT) != 0;
        return Some(step_mru_overlay(state, reverse));
    }

    // Ctrl+F4: close active tab (default preset; keeps Ctrl+W free for Extend Selection).
    if exact_mods == MOD_CONTROL && virtual_key == VK_F4 {
        return Some(close_active_tab(state));
    }

    // Ctrl+Shift+T: reopen last closed tab in the default preset (overrides & Eclipse go via live keymap).
    if let Some(handled) = try_reopen_closed_tab_shortcut(state, virtual_key, exact_mods) {
        return Some(handled);
    }

    // Alt+Left / Alt+Right and Ctrl+Alt+Left / Ctrl+Alt+Right: unified NavigationHistory back / forward.
    if (exact_mods == MOD_ALT || exact_mods == (MOD_CONTROL | MOD_ALT))
        && (virtual_key == VK_LEFT || virtual_key == VK_RIGHT)
    {
        return Some(nav::navigate_unified_history(state, virtual_key == VK_RIGHT));
    }

    // Ctrl+Shift+B: Go to Type Definition.
    if exact_mods == (MOD_CONTROL | MOD_SHIFT)
        && virtual_key == VK_B
        && nav::editor_has_rename_focus(state)
    {
        return Some(nav::trigger_type_definition(state));
    }

    // Ctrl+Alt+L: Format document or active selection (alongside Shift+Alt+F).
    if exact_mods == (MOD_CONTROL | MOD_ALT)
        && virtual_key == VK_L
        && nav::editor_has_rename_focus(state)
    {
        return Some(nav::trigger_format_shortcut(state));
    }

    // Ctrl+PageUp / Ctrl+PageDown: switch previous / next tab in the active pane.
    if exact_mods == MOD_CONTROL && (virtual_key == 0x21 || virtual_key == 0x22) {
        return Some(cycle_adjacent_tab(state, virtual_key == 0x22));
    }

    // Ctrl+Shift+Backspace: jump to the last recorded edit location.
    if exact_mods == (MOD_CONTROL | MOD_SHIFT) && virtual_key == 0x08 {
        return Some(jump_to_last_edit(state));
    }

    // Ctrl+E: open centered two-column Recent Files popup.
    if exact_mods == MOD_CONTROL && virtual_key == VK_E {
        state.shell.suppress_ctrl_char = Some('e');
        super::recent_files::open_recent_files(state);
        return Some(true);
    }

    // Shift+F6: route to LSP Rename Symbol when editor is focused; keep file/tab rename otherwise.
    if exact_mods == MOD_SHIFT && virtual_key == VK_F6 && !super::has_blocking_overlay(state) {
        return handle_shift_f6_rename(state);
    }

    None
}

/// Dispatches `Shift+F6` to symbol rename inside the editor or inline tab rename elsewhere.
fn handle_shift_f6_rename(state: &mut WorkbenchState) -> Option<bool> {
    if nav::editor_has_rename_focus(state) {
        return Some(nav::trigger_editor_rename_symbol(state));
    }
    let target = state.controller.try_borrow().ok().and_then(|c| {
        let vid = c.active_view_id()?;
        let path = c.display_path_for_view(vid)?;
        let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
        Some((vid.raw(), name))
    });
    if let Some((raw, name)) = target {
        state.shell.w6.tabs_ui.rename =
            Some(crate::workbench_app::tabs_state::TabRenameState::begin(raw, &name));
        return Some(true);
    }
    None
}

/// Handles middle-click close on a tab (ignored for pinned tabs).
pub(crate) fn handle_middle_click_close(state: &mut WorkbenchState, view_id: ViewId) -> bool {
    if state.shell.w6.tabs_ui.is_pinned(view_id.raw()) {
        return false;
    }
    crate::workbench_app::tabs_state::reopen::close_view_and_record(state, view_id, None).is_ok()
}

/// Handles double-click on blank tab-bar space by opening a new untitled tab.
#[allow(
    dead_code,
    reason = "Wired by EventCtx pointer dispatch when double-clicking blank tab rail"
)]
pub(crate) fn handle_blank_tabbar_double_click(state: &mut WorkbenchState) -> bool {
    state.shell.active_input = ActiveInput::Editor;
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        let _ = c.new_untitled();
        return true;
    }
    false
}

fn live_view_ids(state: &WorkbenchState) -> Vec<u64> {
    state
        .controller
        .try_borrow()
        .ok()
        .map(|c| {
            c.registry_view_ids()
                .into_iter()
                .map(ViewId::raw)
                .collect()
        })
        .unwrap_or_default()
}

fn step_mru_overlay(state: &mut WorkbenchState, reverse: bool) -> bool {
    let live = live_view_ids(state);
    if live.is_empty() {
        return false;
    }
    let _ = state.shell.w6.tabs_ui.step_mru_overlay(&live, reverse);
    true
}

fn commit_mru_selection(state: &mut WorkbenchState) -> bool {
    let Some(view_raw) = state.shell.w6.tabs_ui.commit_mru_overlay() else {
        return false;
    };
    state.shell.active_input = ActiveInput::Editor;
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        let _ = c.activate_view(ViewId::new(view_raw));
    }
    state.shell.w6.tabs_ui.reveal_active_tab(Some(view_raw));
    crate::workbench_app::messages::explorer_click::auto_reveal_active_file(state);
    true
}

/// Handles default preset `Ctrl+Shift+T` reopen unless overridden or under another preset.
fn try_reopen_closed_tab_shortcut(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    if exact_mods != (MOD_CONTROL | MOD_SHIFT) || virtual_key != VK_T {
        return None;
    }
    if state.shell.w6.keymap_preset != crate::workbench_app::picker::KeymapPreset::IntelliJIdea {
        return None;
    }
    if crate::workbench_app::tabs_state::reopen::reopen_shortcut_is_overridden(
        &state.shell.w6.keymap_overrides,
    ) {
        return None;
    }
    state.shell.suppress_ctrl_char = Some('t');
    Some(crate::workbench_app::tabs_state::reopen::reopen_closed_tab(state))
}

fn close_active_tab(state: &mut WorkbenchState) -> bool {
    let target = state.controller.try_borrow_mut().ok().and_then(|mut c| {
        if c.is_diff_toolbar_active() {
            c.git_log_mut().close_diff();
            c.sync_diff_active();
            return Some(None);
        }
        let vid = c.active_view_id()?;
        let group = c
            .split_layout()
            .group_for_view(vid)
            .unwrap_or(crate::workbench_app::controller::split_groups::EditorGroupId::Primary);
        Some(Some((vid, group)))
    });
    match target {
        Some(None) => true,
        Some(Some((vid, group))) => {
            let _ = crate::workbench_app::tabs_state::reopen::close_view_and_record(
                state,
                vid,
                Some(group),
            );
            true
        }
        None => false,
    }
}

fn cycle_adjacent_tab(state: &mut WorkbenchState, forward: bool) -> bool {
    let Ok(c) = state.controller.try_borrow() else {
        return false;
    };
    let views = c.registry_view_ids();
    if views.len() <= 1 {
        return false;
    }
    let current = c
        .active_view_id()
        .and_then(|active| views.iter().position(|&v| v == active))
        .unwrap_or(0);
    let next_idx = if forward {
        (current + 1) % views.len()
    } else {
        (current + views.len() - 1) % views.len()
    };
    let next_raw = views[next_idx].raw();
    drop(c);
    crate::workbench_app::messages::search_quick_open::record_current_nav_origin(state);
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        let _ = c.activate_view(views[next_idx]);
    }
    state.shell.w6.tabs_ui.reveal_active_tab(Some(next_raw));
    state.shell.w6.tabs_ui.mru.commit_active(kpui::types::ScopeId::from_raw(next_raw + 1));
    crate::workbench_app::messages::explorer_click::auto_reveal_active_file(state);
    crate::workbench_app::messages::search_quick_open::record_post_nav_location(state);
    true
}

fn jump_to_last_edit(state: &mut WorkbenchState) -> bool {
    let Some((path, line, col)) = state
        .shell
        .w6
        .tabs_ui
        .nav_history
        .last_edit_location()
        .cloned()
    else {
        return false;
    };
    crate::workbench_app::messages::search_quick_open::record_current_nav_origin(state);
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        let _ = c.open_file_at(&path.to_string_lossy(), u64::from(line) + 1, u64::from(col) + 1);
        return true;
    }
    false
}

/// Validates a single replacement filename component before touching disk.
fn validate_rename_filename(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("filename cannot be empty".to_string());
    }
    if trimmed == "." || trimmed == ".." {
        return Err("filename cannot be '.' or '..'".to_string());
    }
    if trimmed
        .chars()
        .any(|c| matches!(c, '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err("filename contains invalid path characters".to_string());
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed).to_ascii_uppercase();
    let is_reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    );
    if is_reserved {
        return Err("filename is reserved on Windows".to_string());
    }
    Ok(trimmed.to_string())
}

/// Renames `old_abs` to `new_abs`, using a temporary sibling hop for Windows case-only renames.
pub(crate) fn rename_file_preserving_case(
    old_abs: &std::path::Path,
    new_abs: &std::path::Path,
) -> Result<(), String> {
    let old_name = old_abs
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let new_name = new_abs
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if old_name == new_name {
        return Ok(());
    }
    let case_only = old_name.eq_ignore_ascii_case(&new_name);
    if !case_only && new_abs.exists() {
        return Err("a file with that name already exists".to_string());
    }
    if !case_only {
        return std::fs::rename(old_abs, new_abs).map_err(|e| e.to_string());
    }
    let Some(parent) = old_abs.parent() else {
        return Err("cannot determine parent directory".to_string());
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let temp_abs = parent.join(format!(".kode-case-rename-{}-{nanos}", std::process::id()));
    std::fs::rename(old_abs, &temp_abs).map_err(|e| e.to_string())?;
    if let Err(err) = std::fs::rename(&temp_abs, new_abs) {
        let _ = std::fs::rename(&temp_abs, old_abs);
        return Err(err.to_string());
    }
    Ok(())
}

/// Commits an active `Shift+F6` inline tab rename atomically and rewrites open document paths.
///
/// On validation or I/O failure, retains the active rename draft with its inline error message.
pub(crate) fn commit_tab_rename(state: &mut WorkbenchState) -> bool {
    let Some(rename) = state.shell.w6.tabs_ui.rename.clone() else {
        return false;
    };
    let new_name = match validate_rename_filename(&rename.draft) {
        Ok(name) => name,
        Err(msg) => {
            if let Some(active) = state.shell.w6.tabs_ui.rename.as_mut() {
                active.error = Some(msg);
            }
            return true;
        }
    };
    let target_info = state.controller.try_borrow().ok().and_then(|c| {
        let old_rel = c.display_path_for_view(ViewId::new(rename.view_raw))?;
        let root = std::path::PathBuf::from(c.workspace_root_str());
        Some((root, old_rel))
    });
    let Some((root, old_rel)) = target_info else {
        state.shell.w6.tabs_ui.rename = None;
        return true;
    };
    let old_abs = root.join(&old_rel);
    let Some(parent) = old_abs.parent() else {
        if let Some(active) = state.shell.w6.tabs_ui.rename.as_mut() {
            active.error = Some("cannot determine parent directory".to_string());
        }
        return true;
    };
    let new_abs = parent.join(&new_name);
    if let Err(err) = rename_file_preserving_case(&old_abs, &new_abs) {
        if let Some(active) = state.shell.w6.tabs_ui.rename.as_mut() {
            active.error = Some(err);
        }
        return true;
    }
    let new_rel = new_abs
        .strip_prefix(&root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| new_name.clone());
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        c.apply_path_rewrites(&[crate::explorer::ops::PathRewrite {
            old_path: old_rel,
            new_path: new_rel,
        }]);
    }
    state.shell.w6.tabs_ui.rename = None;
    true
}

#[cfg(test)]
#[path = "tabs/tests.rs"]
mod tests;
