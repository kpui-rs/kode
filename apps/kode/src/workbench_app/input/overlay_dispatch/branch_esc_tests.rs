// @author kongweiguang
#![deny(unsafe_code)]

//! Branch-popup keyboard discipline: Esc clears the live search before closing, and Up/Down/
//! Enter never leak into the Editor behind the open popup.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kpui::platform::PlatformEvent;
use kpui::prelude::{Px, Size, WindowId};

use crate::fixture::create_workbench_runtime;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::bottom::git_log::log_models::CommitMenuAction;
use crate::workbench_app::input::{MOD_CONTROL, MOD_SHIFT, handle_platform_event};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::shell_state::{ActiveInput, PanelId, PopupKind};

const VK_F: u32 = 0x46;
const VK_H: u32 = 0x48;
const VK_P: u32 = 0x50;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const VK_OEM_COMMA: u32 = 0xBC;

fn key_mods(vk: u32, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: vk,
        pressed: true,
        modifiers,
    }
}

fn key(vk: u32) -> PlatformEvent {
    key_mods(vk, 0)
}

/// Creates a tiny disposable workspace so this test never scans the whole crate tree.
fn tiny_workspace() -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("kode-b10-branch-esc-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    dir
}

/// Builds a live headless state with an open editor document for the leak assertions.
fn branch_state() -> (WorkbenchState, Rc<RefCell<KodeWorkbench>>) {
    let root = tiny_workspace();
    let session = create_workbench_runtime(
        &WorkbenchSettings::new(),
        kpui::prelude::HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let controller = Rc::clone(&session.controller);
    controller
        .borrow_mut()
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open doc: {e}"));
    let mut state = WorkbenchState::new(Rc::clone(&controller), WindowId::INVALID);
    state.shell.open_popup = Some(PopupKind::Branch);
    (state, controller)
}

/// First Esc clears the search and keeps the popup open; the second Esc dismisses it.
#[test]
fn branch_popup_escape_clears_search_before_closing() {
    let (mut state, controller) = branch_state();
    state.shell.branch_filter = "feature".to_owned();

    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(
        state.shell.branch_filter.is_empty(),
        "Esc must clear the search first"
    );
    assert_eq!(
        state.shell.open_popup,
        Some(PopupKind::Branch),
        "popup must stay open after the first Esc"
    );

    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert_eq!(state.shell.open_popup, None, "second Esc closes the popup");
    drop(controller);
}

/// Up/Down/Enter are consumed by the popup and never move or edit the Editor underneath.
#[test]
fn branch_popup_arrows_and_enter_do_not_leak_to_editor() {
    let (mut state, controller) = branch_state();
    let offset_before = controller.borrow().active_view_state().offset;
    let scroll_before = controller.borrow().active_view_state().scroll_line;

    for vk in [VK_DOWN, VK_UP, VK_RETURN] {
        assert!(
            handle_platform_event(&mut state, &key(vk)),
            "popup must consume key 0x{vk:02x}"
        );
    }

    let view = controller.borrow().active_view_state();
    assert_eq!(
        view.offset, offset_before,
        "Enter must not insert text into the Editor"
    );
    assert_eq!(
        view.scroll_line, scroll_before,
        "arrows must not scroll the Editor"
    );
    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));
}

/// Dismissing `BranchPopup`, `QuickOpen`, or `ExplorerMore` returns clean shortcut dispatch so
/// `Ctrl+,` opens Settings immediately — including when `PanelId::Git` owned focus beforehand.
#[test]
fn escape_from_popups_restores_global_settings_shortcut_even_with_git_log_focused() {
    let (mut state, _controller) = branch_state();
    state.shell.bottom.open = true;
    state.shell.bottom.active = PanelId::Git;
    state.shell.git_console = false;
    state.shell.git_filter_bar_open = true;
    state.shell.panel_focus = Some(PanelId::Git);
    state.shell.active_input = ActiveInput::GitLogFilter;

    // 1. BranchPopup opened over Git Log -> Escape -> Ctrl+, opens Settings immediately.
    state.shell.open_popup = Some(PopupKind::Branch);
    state.shell.active_input = ActiveInput::BranchFilter;
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert_eq!(state.shell.open_popup, None);
    assert_ne!(state.shell.active_input, ActiveInput::BranchFilter);
    assert_ne!(state.shell.active_input, ActiveInput::NewBranch);
    assert!(handle_platform_event(&mut state, &key_mods(VK_OEM_COMMA, MOD_CONTROL)));
    assert!(state.shell.settings_open, "Ctrl+, must open Settings after BranchPopup Escape");
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(!state.shell.settings_open);

    // 2. QuickOpen -> Escape -> Ctrl+, opens Settings immediately.
    state.shell.panel_focus = Some(PanelId::Git);
    state.shell.active_input = ActiveInput::GitLogFilter;
    crate::workbench_app::messages::search_quick_open::open_quick_open(
        &mut state,
        QuickOpenMode::Files,
    );
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(!state.shell.w6.quick_open.open);
    assert!(handle_platform_event(&mut state, &key_mods(VK_OEM_COMMA, MOD_CONTROL)));
    assert!(state.shell.settings_open, "Ctrl+, must open Settings after QuickOpen Escape");
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(!state.shell.settings_open);

    // 3. ExplorerMore -> Escape -> Ctrl+, opens Settings immediately.
    state.shell.panel_focus = Some(PanelId::Git);
    state.shell.active_input = ActiveInput::GitLogFilter;
    state.shell.open_popup = Some(PopupKind::ExplorerMore);
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert_eq!(state.shell.open_popup, None);
    assert!(handle_platform_event(&mut state, &key_mods(VK_OEM_COMMA, MOD_CONTROL)));
    assert!(state.shell.settings_open, "Ctrl+, must open Settings after ExplorerMore Escape");
}

/// Dismissing the Git Reset modal restores global shortcut dispatch so `Ctrl+,` opens Settings.
#[test]
fn escape_from_git_reset_modal_restores_settings_shortcut() {
    let root = tiny_workspace();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(out.status.success(), "git {args:?} failed");
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["add", "main.rs"]);
    git(&["commit", "--quiet", "-m", "init"]);

    let session = create_workbench_runtime(
        &WorkbenchSettings::new(),
        kpui::prelude::HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let controller = Rc::clone(&session.controller);
    {
        let mut c = controller.borrow_mut();
        let _ = c.git_log_mut().refresh();
        let handle = c
            .git_log()
            .selected_handle_for_ui()
            .unwrap_or_else(|| panic!("expected initial commit row"));
        c.git_log_mut()
            .open_commit_menu(handle)
            .unwrap_or_else(|e| panic!("open commit menu: {e}"));
        let _ = c
            .git_log_mut()
            .execute_commit_menu_action(CommitMenuAction::ResetBranch)
            .unwrap_or_else(|e| panic!("open reset modal: {e}"));
        assert!(c.git_log().reset_modal().is_some());
    }
    let mut state = WorkbenchState::new(Rc::clone(&controller), WindowId::INVALID);
    state.shell.bottom.open = true;
    state.shell.bottom.active = PanelId::Git;
    state.shell.git_filter_bar_open = true;
    state.shell.panel_focus = Some(PanelId::Git);
    state.shell.active_input = ActiveInput::GitLogFilter;

    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(controller.borrow().git_log().reset_modal().is_none());
    assert!(handle_platform_event(&mut state, &key_mods(VK_OEM_COMMA, MOD_CONTROL)));
    assert!(state.shell.settings_open, "Ctrl+, must open Settings after GitResetModal Escape");
    drop(state);
    drop(controller);
    let _ = fs::remove_dir_all(&root);
}

/// Global workbench shortcuts pass through `GitLogFilter` and `EditorFind` without swallowing.
#[test]
fn global_shortcuts_bypass_git_log_filter_and_find_bar_sinks() {
    for initial_sink in [ActiveInput::GitLogFilter, ActiveInput::EditorFind] {
        let (mut state, _controller) = branch_state();
        state.shell.open_popup = None;
        if initial_sink == ActiveInput::GitLogFilter {
            state.shell.bottom.open = true;
            state.shell.bottom.active = PanelId::Git;
            state.shell.git_filter_bar_open = true;
        } else {
            state.shell.w6.find_replace.open = true;
            state.shell.w6.find_open = true;
        }

        // Ctrl+Shift+P opens Command Palette.
        state.shell.active_input = initial_sink;
        assert!(handle_platform_event(
            &mut state,
            &key_mods(VK_P, MOD_CONTROL | MOD_SHIFT)
        ));
        assert!(state.shell.w6.quick_open.open, "Ctrl+Shift+P blocked by {initial_sink:?}");
        assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));

        // Ctrl+Shift+N opens Files Quick Open in the default preset.
        state.shell.active_input = initial_sink;
        assert!(handle_platform_event(
            &mut state,
            &key_mods(0x4E, MOD_CONTROL | MOD_SHIFT)
        ));
        assert!(state.shell.w6.quick_open.open, "Ctrl+Shift+N blocked by {initial_sink:?}");
        assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));

        // Ctrl+P opens Files Quick Open in the VsCode preset.
        state.shell.w6.keymap_preset = crate::workbench_app::picker::KeymapPreset::VsCode;
        state.shell.active_input = initial_sink;
        assert!(handle_platform_event(&mut state, &key_mods(VK_P, MOD_CONTROL)));
        assert!(state.shell.w6.quick_open.open, "Ctrl+P blocked by {initial_sink:?}");
        assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
        state.shell.w6.keymap_preset = crate::workbench_app::picker::KeymapPreset::IntelliJIdea;

        // Ctrl+Shift+F opens Find in Files.
        state.shell.active_input = initial_sink;
        assert!(handle_platform_event(
            &mut state,
            &key_mods(VK_F, MOD_CONTROL | MOD_SHIFT)
        ));
        assert!(state.shell.w6.find_in_files_open, "Ctrl+Shift+F blocked by {initial_sink:?}");
        assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));

        // Ctrl+Shift+H opens Replace in Files.
        state.shell.active_input = initial_sink;
        assert!(handle_platform_event(
            &mut state,
            &key_mods(VK_H, MOD_CONTROL | MOD_SHIFT)
        ));
        assert!(state.shell.w6.find_in_files_open, "Ctrl+Shift+H blocked by {initial_sink:?}");
        assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));

        // Ctrl+, opens Settings.
        state.shell.active_input = initial_sink;
        assert!(handle_platform_event(
            &mut state,
            &key_mods(VK_OEM_COMMA, MOD_CONTROL)
        ));
        assert!(state.shell.settings_open, "Ctrl+, blocked by {initial_sink:?}");
    }
}

/// Closing overlays leaves zero dangling `BranchFilter`, `NewBranch`, or `Search*` inputs.
#[test]
fn dismiss_overlay_clears_dangling_overlay_active_inputs() {
    let (mut state, _controller) = branch_state();
    state.shell.open_popup = Some(PopupKind::ExplorerMore);
    state.shell.active_input = ActiveInput::BranchFilter;
    assert!(super::dismiss_overlay(
        &mut state,
        super::TopmostOverlay::ExplorerMorePopup
    ));
    assert_eq!(state.shell.active_input, ActiveInput::Editor);

    state.shell.w6.find_in_files_open = true;
    state.shell.active_input = ActiveInput::SearchReplace;
    assert!(super::dismiss_overlay(
        &mut state,
        super::TopmostOverlay::FindInFiles
    ));
    assert_eq!(state.shell.active_input, ActiveInput::Editor);

    state.shell.w6.quick_open.open = true;
    state.shell.active_input = ActiveInput::NewBranch;
    state.shell.open_popup = None;
    assert!(super::dismiss_overlay(
        &mut state,
        super::TopmostOverlay::QuickOpen
    ));
    assert_eq!(state.shell.active_input, ActiveInput::Editor);
}
