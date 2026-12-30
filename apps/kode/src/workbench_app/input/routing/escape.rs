// @author kongweiguang
#![deny(unsafe_code)]

//! Layered `Escape` unwinding including complete `SelectionSet` multi-cursor cleanup.

use super::super::VK_ESCAPE;
use super::super::overlay_dispatch::{TopmostOverlay, dismiss_overlay, resolve_topmost};
use super::route_terminal_key;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

/// Handles Esc unwinding one layer at a time without ever stealing terminal Esc.
pub(crate) fn handle_escape(state: &mut WorkbenchState) -> bool {
    if state.ime_composing {
        return false;
    }
    // Completion unwinds before ordinary popups, while LSP pickers stacked above completion dismiss first.
    let top = resolve_topmost(state);
    if top.is_none()
        && state.shell.active_input == ActiveInput::Terminal
        && super::super::terminal_owns_input(state)
    {
        return route_terminal_key(state, VK_ESCAPE, 0);
    }
    if state.lsp_bridge.completion().is_open()
        && !matches!(
            top,
            Some(
                TopmostOverlay::LspWorkspaceSymbols
                    | TopmostOverlay::LspCodeActions
                    | TopmostOverlay::LspPeek
            )
        )
    {
        state.lsp_bridge.request_completion(Vec::new());
        return true;
    }
    if let Some(overlay) = top {
        return dismiss_overlay(state, overlay);
    }
    // Notifications drawer sits above the base workspace but below modals; dismiss it last.
    if super::super::notification_pointer::close_drawer(state) {
        return true;
    }
    // Transient find/search selection bar closes before editor selection/multi-cursor.
    if state.shell.w6.find_replace.open || state.shell.w6.find_open {
        state.shell.w6.find_replace.close();
        state.shell.w6.close_find();
        state.shell.active_input = ActiveInput::Editor;
        return true;
    }
    if state.shell.w6.find_in_files_open {
        state.shell.w6.find_in_files_open = false;
        return true;
    }
    if state.shell.diff_options_open {
        state.shell.diff_options_open = false;
        return true;
    }
    if state.shell.commit_drawers.active_menu
        != crate::workbench_app::emit::project::commit::menus::CommitMenuKind::None
    {
        crate::workbench_app::messages::menu_bar::dismiss_commit_popups(state);
        return true;
    }
    if state.shell.w6.gutter_popup_hunk.take().is_some() {
        return true;
    }
    if super::super::explorer_view::try_handle_escape(state) {
        return true;
    }
    if unwind_multicursor_or_panel_focus(state) {
        return true;
    }
    if super::super::filter::editor_owns_input(state)
        && let Some(handled) = super::super::vim::try_handle_vim_key(state, VK_ESCAPE, 0)
    {
        return handled;
    }
    if super::super::dialog_events::dismiss_overlays(state) {
        return true;
    }
    if super::super::esc_double_shift::dispatch_esc_priority(state) {
        return true;
    }
    false
}

/// Collapses multi-cursor selection, explorer filter, panel focus, or git refs filter on `Esc`.
fn unwind_multicursor_or_panel_focus(state: &mut WorkbenchState) -> bool {
    if state.shell.w6.multi_cursor_count > 1
        || !state.shell.w6.editor_extra_carets.is_empty()
        || !state.shell.w6.editor_extra_selections.is_empty()
    {
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            let _ = c.collapse_multicursor_mc();
            let offset = c.active_view_state().offset;
            c.select_byte_range(offset, offset);
        }
        state.shell.w6.multi_cursor_count = 1;
        state.shell.w6.editor_extra_carets.clear();
        state.shell.w6.editor_extra_selections.clear();
        return true;
    }
    if state.shell.w6.explorer_filter_focused || state.shell.w6.explorer_filter_open {
        state.shell.w6.close_explorer_filter();
        return true;
    }
    if state.shell.active_input != ActiveInput::Editor
        || state.shell.w6.explorer_tree_focused
        || state.shell.panel_focus.is_some()
    {
        state.shell.w6.explorer_tree_focused = false;
        state.shell.panel_focus = None;
        state.shell.active_input = ActiveInput::Editor;
        return true;
    }
    if state.shell.w6.git_log_refs_filter_focused {
        state.shell.w6.close_git_log_refs_filter();
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use kpui::platform::PlatformEvent;
    use kpui::prelude::WindowId;

    use super::super::super::{MOD_CONTROL, VK_ESCAPE, handle_platform_event};
    use crate::workbench_app::KodeWorkbench;
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::quick_open::QuickOpenMode;
    use crate::workbench_app::shell_state::ActiveInput;

    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(1);
    const VK_F: u32 = 0x46;

    fn new_state(label: &str) -> (WorkbenchState, std::path::PathBuf) {
        let seq = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-lifo-esc-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
        let mut controller = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        controller
            .open_file("main.rs")
            .unwrap_or_else(|e| panic!("open: {e}"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
        state.shell.viewport_width = 1280.0;
        state.shell.viewport_height = 820.0;
        state.shell.active_input = ActiveInput::Editor;
        (state, dir)
    }

    fn key_down(vk: u32, mods: u16) -> PlatformEvent {
        PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: vk,
            pressed: true,
            modifiers: mods,
        }
    }

    #[test]
    fn escape_unwinds_context_menu_and_modal_before_find_bar_and_restores_editor_focus() {
        let (mut state, dir) = new_state("menu-modal-find");
        // Open Find Bar via Ctrl+F.
        assert!(handle_platform_event(&mut state, &key_down(VK_F, MOD_CONTROL)));
        assert!(state.shell.w6.find_replace.open);
        assert!(state.shell.w6.find_open);
        assert_eq!(state.shell.active_input, ActiveInput::EditorFind);

        // Step 1: Context Menu opened over Find Bar; Esc closes only the menu.
        assert!(super::super::super::pointer_terminal::handle_editor_secondary_target(
            &mut state,
            super::super::super::editor::EditorPointerTarget::CodeLine {
                line_number: 1,
                byte_in_line: Some(0),
                rel_x_px: None,
                seg_idx: 0,
            },
            kpui::prelude::Point::new(kpui::prelude::Px(240.0), kpui::prelude::Px(200.0)),
        ));
        assert!(state.shell.w6.editor_context_menu.is_some());
        assert!(state.shell.w6.find_replace.open);
        assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
        assert!(state.shell.w6.editor_context_menu.is_none());
        assert!(state.shell.w6.find_replace.open);
        assert!(state.shell.w6.find_open);

        // Step 2: Settings modal opened over Find Bar; Esc closes only Settings.
        crate::workbench_app::messages::settings_h3::settings_draft::open(&mut state);
        assert!(state.shell.settings_open);
        assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
        assert!(!state.shell.settings_open);
        assert!(state.shell.w6.find_replace.open);
        assert!(state.shell.w6.find_open);

        // Step 3: Final Esc closes Find Bar and returns focus cleanly to the Editor.
        assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
        assert!(!state.shell.w6.find_replace.open);
        assert!(!state.shell.w6.find_open);
        assert_eq!(state.shell.active_input, ActiveInput::Editor);
        assert!(super::super::super::filter::editor_owns_input(&state));

        // Same invariant holds for QuickOpen stacked on top of Find Bar.
        assert!(handle_platform_event(&mut state, &key_down(VK_F, MOD_CONTROL)));
        crate::workbench_app::messages::search_quick_open::open_quick_open(
            &mut state,
            QuickOpenMode::Files,
        );
        assert!(state.shell.w6.quick_open.open);
        assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
        assert!(!state.shell.w6.quick_open.open);
        assert!(state.shell.w6.find_replace.open);
        assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
        assert!(!state.shell.w6.find_replace.open);
        assert_eq!(state.shell.active_input, ActiveInput::Editor);
        drop(state);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stacked_settings_context_menu_and_find_unwind_strictly_one_layer_per_escape() {
        let (mut state, dir) = new_state("stacked-three");
        assert!(handle_platform_event(&mut state, &key_down(VK_F, MOD_CONTROL)));
        state.shell.w6.editor_context_menu = Some((120.0, 140.0));
        state.shell.settings_open = true;

        // Paint order places Settings above ContextMenu and Find Bar beneath both.
        assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
        assert!(!state.shell.settings_open);
        assert!(state.shell.w6.editor_context_menu.is_some());
        assert!(state.shell.w6.find_replace.open);

        assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
        assert!(state.shell.w6.editor_context_menu.is_none());
        assert!(state.shell.w6.find_replace.open);

        assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
        assert!(!state.shell.w6.find_replace.open);
        assert!(!state.shell.w6.find_open);
        assert_eq!(state.shell.active_input, ActiveInput::Editor);
        assert!(super::super::super::filter::editor_owns_input(&state));
        drop(state);
        let _ = fs::remove_dir_all(&dir);
    }
}
