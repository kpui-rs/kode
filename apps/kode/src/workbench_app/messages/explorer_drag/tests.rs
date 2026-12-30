// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for Explorer drag lifecycle, reachable inline filter toggle, and view options.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use kpui::prelude::WindowId;

use super::{
    encode_drag_begin, encode_drag_drop, encode_drag_hover, encode_drag_hover_clear,
    encode_drag_release, encode_filter_toggle, encode_toggle_dotfiles, encode_toggle_sort_mode,
    reduce_explorer_drag,
};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::project::explorer::view_options::{
    ExplorerSortMode, ExplorerViewOptions,
};
use crate::workbench_app::input::dismiss_overlays;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PopupKind;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "kode-drag-msg-{tag}-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_state(root: &Path) -> WorkbenchState {
    let controller = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("{e}"));
    let win_gen = std::num::NonZeroU32::new(1).unwrap_or_else(|| panic!("nonzero"));
    WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::new(1, win_gen))
}

#[test]
fn reducer_handles_drag_move_hover_reject_and_escape_cancel() {
    let tmp = Scratch::new("lifecycle");
    let _ = fs::create_dir_all(tmp.0.join("src/nested"));
    let _ = fs::create_dir_all(tmp.0.join("dst"));
    let _ = fs::write(tmp.0.join("src/item.rs"), "fn f() {}\n");

    let mut state = make_state(&tmp.0);
    let src_id = state.paths.borrow_mut().intern("src/item.rs");
    let dir_src_id = state.paths.borrow_mut().intern("src");
    let nested_id = state.paths.borrow_mut().intern("src/nested");
    let dst_id = state.paths.borrow_mut().intern("dst");

    reduce_explorer_drag(&mut state, encode_drag_begin(dir_src_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(nested_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.w6.explorer_drag_hover.as_deref(), Some("src/nested"));
    reduce_explorer_drag(&mut state, encode_drag_release())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_drag_hover.is_none());
    assert!(state.shell.notice.is_some());

    reduce_explorer_drag(&mut state, encode_drag_begin(src_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(dst_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover_clear(dst_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_drag_hover.is_none());
    reduce_explorer_drag(&mut state, encode_drag_release())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.controller.borrow().explorer_ops().drag_is_active());
    assert!(tmp.0.join("src/item.rs").exists());

    reduce_explorer_drag(&mut state, encode_drag_begin(src_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.controller.borrow().explorer_ops().drag_is_active());
    assert!(dismiss_overlays(&mut state));
    assert!(!state.controller.borrow().explorer_ops().drag_is_active());

    reduce_explorer_drag(&mut state, encode_drag_begin(src_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(dst_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.w6.explorer_drag_hover.as_deref(), Some("dst"));
    reduce_explorer_drag(&mut state, encode_drag_release())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_drag_hover.is_none());
    assert!(tmp.0.join("dst/item.rs").exists());
    assert!(!tmp.0.join("src/item.rs").exists());
}

#[test]
fn normal_folder_click_cancels_silently_without_notice() {
    let tmp = Scratch::new("folder-click");
    let _ = fs::create_dir_all(tmp.0.join("crates"));
    let mut state = make_state(&tmp.0);
    let dir_id = state.paths.borrow_mut().intern("crates");

    reduce_explorer_drag(&mut state, encode_drag_begin(dir_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_drop(dir_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.controller.borrow().explorer_ops().drag_is_active());
    assert!(state.shell.notice.is_none());
    assert!(tmp.0.join("crates").is_dir());

    reduce_explorer_drag(&mut state, encode_drag_begin(dir_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.controller.borrow().explorer_ops().drag_is_active());
    assert!(state.shell.w6.explorer_drag_hover.is_none());
    assert!(state.shell.notice.is_none());
    assert!(tmp.0.join("crates").is_dir());
}

#[test]
fn normal_file_click_does_not_leave_sticky_drag() {
    let tmp = Scratch::new("file-click");
    let _ = fs::create_dir_all(tmp.0.join("dst"));
    let _ = fs::write(tmp.0.join("Cargo.toml"), "[package]\n");
    let mut state = make_state(&tmp.0);
    let file_id = state.paths.borrow_mut().intern("Cargo.toml");
    let dst_id = state.paths.borrow_mut().intern("dst");

    reduce_explorer_drag(&mut state, encode_drag_begin(file_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.controller.borrow().explorer_ops().drag_is_active());

    reduce_explorer_drag(&mut state, encode_drag_hover(dst_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_drag_hover.is_none());
    assert!(state.shell.notice.is_none());
    assert!(tmp.0.join("Cargo.toml").exists());
    assert!(!tmp.0.join("dst/Cargo.toml").exists());
}

#[test]
fn more_menu_toggles_filter_bar_sort_mode_and_dotfiles_and_dismisses_popup() {
    let tmp = Scratch::new("more-menu");
    let mut state = make_state(&tmp.0);
    assert_eq!(state.shell.w6.explorer_view_options, ExplorerViewOptions::default());
    assert_eq!(
        state.controller.borrow().explorer_view_options(),
        ExplorerViewOptions::default()
    );

    state.shell.open_popup = Some(PopupKind::ExplorerMore);
    reduce_explorer_drag(&mut state, encode_filter_toggle()).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_filter_open);
    assert!(state.shell.w6.explorer_filter_focused);
    assert!(state.shell.open_popup.is_none());
    reduce_explorer_drag(&mut state, encode_filter_toggle()).unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.shell.w6.explorer_filter_open);

    state.shell.open_popup = Some(PopupKind::ExplorerMore);
    reduce_explorer_drag(&mut state, encode_toggle_sort_mode()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.w6.explorer_view_options.sort_mode, ExplorerSortMode::Type);
    assert_eq!(
        state.controller.borrow().explorer_view_options().sort_mode,
        ExplorerSortMode::Type
    );
    assert!(state.shell.open_popup.is_none());
    reduce_explorer_drag(&mut state, encode_toggle_sort_mode()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.w6.explorer_view_options.sort_mode, ExplorerSortMode::Name);
    assert_eq!(
        state.controller.borrow().explorer_view_options().sort_mode,
        ExplorerSortMode::Name
    );

    state.shell.open_popup = Some(PopupKind::ExplorerMore);
    reduce_explorer_drag(&mut state, encode_toggle_dotfiles()).unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.shell.w6.explorer_view_options.show_dotfiles);
    assert!(!state.controller.borrow().explorer_view_options().show_dotfiles);
    assert!(state.shell.open_popup.is_none());
    reduce_explorer_drag(&mut state, encode_toggle_dotfiles()).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.explorer_view_options.show_dotfiles);
    assert!(state.controller.borrow().explorer_view_options().show_dotfiles);
}
