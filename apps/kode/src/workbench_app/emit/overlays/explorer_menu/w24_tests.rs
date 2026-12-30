// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 24 tests for disabled context-menu items, right-click mirrors, and Ctrl+Shift+E filter.

use std::fs;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kpui::prelude::{Px, SemanticRole, Size, WindowId};

use super::{MenuEnableContext, is_menu_action_enabled, is_root_target};
use crate::explorer::ops::{EXPLORER_CONTEXT_MENU, ExplorerMenuAction};
use crate::workbench_app::emit::project::explorer::{
    has_cut_path_mirror_for_test, has_inline_name_mirror_for_test, set_cut_paths_mirror,
    set_inline_name_mirror,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::PanelId;

const TEST_MOD_SHIFT: u16 = 1;
const TEST_MOD_CONTROL: u16 = 2;

fn temp_ws(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "kode-w24-menu-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    fs::write(dir.join("sample.rs"), "pub fn s() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
    dir
}

#[test]
fn enable_rules_disable_paste_when_empty_and_mutators_on_root() {
    assert!(is_root_target(""));
    assert!(is_root_target(" / "));
    assert!(!is_root_target("src/main.rs"));

    for desc in EXPLORER_CONTEXT_MENU {
        let on_root_empty = is_menu_action_enabled(
            desc,
            MenuEnableContext { is_root: true, has_clipboard: false },
        );
        let on_file_empty = is_menu_action_enabled(
            desc,
            MenuEnableContext { is_root: false, has_clipboard: false },
        );
        let on_file_clip = is_menu_action_enabled(
            desc,
            MenuEnableContext { is_root: false, has_clipboard: true },
        );
        match desc.action {
            ExplorerMenuAction::Paste => {
                assert!(!on_root_empty);
                assert!(!on_file_empty);
                assert!(on_file_clip);
            }
            ExplorerMenuAction::Rename
            | ExplorerMenuAction::Trash
            | ExplorerMenuAction::Cut
            | ExplorerMenuAction::Copy
            | ExplorerMenuAction::Duplicate
            | ExplorerMenuAction::CopyRelativePath
            | ExplorerMenuAction::CopyAsPrompt
            | ExplorerMenuAction::CompareWithBranch => {
                assert!(!on_root_empty, "{:?} must be disabled on root", desc.action);
                assert!(on_file_empty, "{:?} must be enabled on file", desc.action);
            }
            ExplorerMenuAction::NewFile
            | ExplorerMenuAction::NewFolder
            | ExplorerMenuAction::CopyPath
            | ExplorerMenuAction::OpenInTerminal
            | ExplorerMenuAction::RevealInFileManager
            | ExplorerMenuAction::ShowFileHistory => {
                assert!(on_root_empty, "{:?} must stay enabled on root", desc.action);
            }
        }
    }
}

#[test]
fn emitted_menu_disables_paste_on_empty_clipboard_and_mutators_on_root() {
    let dir = temp_ws("disabled-slots");
    let host = kpui::host::HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    let root_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .paths
        .borrow_mut()
        .intern("");
    session
        .dispatch_message(WorkbenchMsg::OpenExplorerMenu(root_id))
        .unwrap_or_else(|e| panic!("open menu: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));

    let overlay = session.scopes.overlay;
    let slots = session.runtime.kernel().committed_scope_slots(overlay).unwrap_or(&[]);
    let disabled_names: Vec<String> = slots
        .iter()
        .enumerate()
        .filter_map(|(idx, slot)| {
            if slot.flags & kpui::kernel::SlotFlags::DISABLED == 0 {
                return None;
            }
            match session.runtime.kernel().committed_a11y_meta(overlay, idx as u32) {
                Some((SemanticRole::MenuItem, name, Some("disabled"), _)) => Some(name.to_owned()),
                _ => None,
            }
        })
        .collect();
    for key in [
        "explorer-menu-paste",
        "explorer-menu-rename-f2",
        "explorer-menu-trash-bin",
        "explorer-menu-cut",
        "explorer-menu-duplicate",
    ] {
        let label = crate::workbench_app::i18n::tr(key);
        assert!(
            disabled_names.iter().any(|n| n == &label),
            "expected disabled MenuItem {label:?}, got {disabled_names:?}"
        );
    }
    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn right_click_rename_and_cut_sync_mirrors_and_ctrl_shift_e_toggles_filter() {
    let dir = temp_ws("mirrors-and-filter");
    set_inline_name_mirror(None);
    set_cut_paths_mirror(Vec::new());
    let host = kpui::host::HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    let file_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .paths
        .borrow_mut()
        .intern("sample.rs");

    // Right-click Rename immediately populates inline_name_mirror on frame 1.
    session
        .dispatch_message(WorkbenchMsg::OpenExplorerMenu(file_id))
        .unwrap_or_else(|e| panic!("open menu: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ExplorerMenuAction(
            ExplorerMenuAction::Rename as u64,
        ))
        .unwrap_or_else(|e| panic!("rename action: {e}"));
    assert!(
        has_inline_name_mirror_for_test("sample.rs"),
        "right-click Rename must immediately populate inline_name_mirror"
    );
    set_inline_name_mirror(None);

    // Right-click Cut immediately populates cut_paths_mirror for row dimming.
    session
        .dispatch_message(WorkbenchMsg::OpenExplorerMenu(file_id))
        .unwrap_or_else(|e| panic!("open menu: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ExplorerMenuAction(
            ExplorerMenuAction::Cut as u64,
        ))
        .unwrap_or_else(|e| panic!("cut action: {e}"));
    let cut_state = {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        (state.0.shell.w6.explorer_clipboard_cut, state.0.shell.w6.explorer_clipboard_count)
    };
    assert_eq!(cut_state, (true, 1));
    assert!(
        has_cut_path_mirror_for_test("sample.rs"),
        "right-click Cut must immediately populate cut_paths_mirror"
    );
    set_cut_paths_mirror(Vec::new());

    // Ctrl+Shift+E toggles the inline Explorer filter bar open and closed.
    let mut standalone = WorkbenchState::new(Rc::clone(&session.controller), WindowId::INVALID);
    standalone.shell.activate_panel(PanelId::Project);
    assert_eq!(
        crate::workbench_app::input::explorer_view::handle_key(
            &mut standalone,
            0x45,
            TEST_MOD_CONTROL | TEST_MOD_SHIFT,
        ),
        Some(true)
    );
    assert!(standalone.shell.w6.explorer_filter_open);
    assert_eq!(
        crate::workbench_app::input::explorer_view::handle_key(
            &mut standalone,
            0x45,
            TEST_MOD_CONTROL | TEST_MOD_SHIFT,
        ),
        Some(true)
    );
    assert!(!standalone.shell.w6.explorer_filter_open);

    drop(session);
    let _ = fs::remove_dir_all(&dir);
}
