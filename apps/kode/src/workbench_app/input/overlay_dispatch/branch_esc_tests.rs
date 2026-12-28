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
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PopupKind;

const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;

fn key(vk: u32) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: vk,
        pressed: true,
        modifiers: 0,
    }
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
