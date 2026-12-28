// @author kongweiguang
#![cfg(test)]

//! Headless navigation cardinality and history regression tests.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use kode_lsp::NavLocation;
use kpui::prelude::WindowId;

use super::{NavigationKind, NavigationTarget, apply_navigation};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;

static NEXT_ROOT: AtomicU64 = AtomicU64::new(1);

/// Creates three actual files and a workbench rooted in a unique temporary directory.
fn fixture() -> (WorkbenchState, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "kode-nav-{}-{}",
        std::process::id(),
        NEXT_ROOT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let a_text = (1..=24)
        .map(|line| {
            if line == 1 {
                "fn origin() {}\n".to_owned()
            } else {
                format!("// filler line {line}\n")
            }
        })
        .collect::<String>();
    for (name, text) in [
        ("a.rs", a_text.as_str()),
        ("b.rs", "fn target() {}\n"),
        ("c.rs", "fn other() {}\n"),
    ] {
        std::fs::write(root.join(name), text).unwrap_or_else(|e| panic!("write: {e}"));
    }
    let mut controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("workbench: {e}"));
    controller
        .open_file("a.rs")
        .unwrap_or_else(|e| panic!("open origin: {e}"));
    (
        WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID),
        root,
    )
}

/// Constructs one decoded target with its picker preview.
fn target(path: &str, line: u64, col: u64) -> NavigationTarget {
    NavigationTarget {
        location: NavLocation::new(path, line, col),
        preview: format!("preview {path}"),
    }
}

/// Zero and failed targets preserve history; successful jumps support back and forward across files.
#[test]
fn cardinality_and_failed_open_preserve_history() {
    let (mut state, root) = fixture();
    assert!(apply_navigation(
        &mut state,
        NavigationKind::Definition,
        3,
        None,
        Vec::new()
    ));
    assert!(state.shell.notice.is_some());
    assert_eq!(state.lsp_bridge.navigation_checkpoint().back_len(), 0);
    assert!(apply_navigation(
        &mut state,
        NavigationKind::Definition,
        3,
        None,
        vec![target("missing.rs", 1, 1)]
    ));
    assert!(state.shell.notice.is_some());
    assert_eq!(state.lsp_bridge.navigation_checkpoint().back_len(), 0);
    assert!(apply_navigation(
        &mut state,
        NavigationKind::Definition,
        3,
        None,
        vec![target("b.rs", 1, 4)]
    ));
    assert_eq!(state.lsp_bridge.navigation_checkpoint().back_len(), 1);
    assert!(
        state
            .controller
            .borrow()
            .active_display_path()
            .is_some_and(|p| p.ends_with("b.rs"))
    );
    assert!(super::super::navigate_lsp_history(&mut state, true));
    assert!(
        state
            .controller
            .borrow()
            .active_display_path()
            .is_some_and(|p| p.ends_with("a.rs"))
    );
    assert_eq!(state.controller.borrow().active_view_state().offset, 3);
    assert!(super::super::navigate_lsp_history(&mut state, false));
    assert!(
        state
            .controller
            .borrow()
            .active_display_path()
            .is_some_and(|p| p.ends_with("b.rs"))
    );
    assert_eq!(state.controller.borrow().active_view_state().offset, 3);
    drop(state);
    let _ = std::fs::remove_dir_all(root);
}

/// Multiple targets are deduplicated, sorted with the origin file first, and committed only on selection.
#[test]
fn picker_sorts_deduplicates_and_records_only_successful_selection() {
    let (mut state, root) = fixture();
    let values = vec![
        target("c.rs", 1, 1),
        target("b.rs", 1, 1),
        target("a.rs", 1, 4),
        target("b.rs", 1, 1),
    ];
    assert!(apply_navigation(
        &mut state,
        NavigationKind::References,
        3,
        Some((300, 200)),
        values
    ));
    let peek = state.lsp_bridge.peek();
    assert!(peek.open);
    assert_eq!(peek.anchor, Some((300, 200)));
    assert_eq!(
        peek.locations
            .iter()
            .map(|p| p.path.as_str())
            .collect::<Vec<_>>(),
        vec!["a.rs", "b.rs", "c.rs"]
    );
    assert_eq!(peek.previews[1], "preview b.rs");
    assert_eq!(state.lsp_bridge.navigation_checkpoint().back_len(), 0);
    crate::workbench_app::messages::git_log_lsp::dispatch_w9_action(
        &mut state,
        crate::workbench_app::messages::git_log_lsp::W9Msg::LspJumpPeek(1),
    )
    .unwrap_or_else(|e| panic!("picker jump: {e}"));
    assert!(
        state
            .controller
            .borrow()
            .active_display_path()
            .is_some_and(|p| p.ends_with("b.rs"))
    );
    assert_eq!(state.lsp_bridge.navigation_checkpoint().back_len(), 1);
    drop(state);
    let _ = std::fs::remove_dir_all(root);
}

/// Adjacent small moves inside one file coalesce while cross-file jumps keep both frames.
#[test]
fn history_coalesces_same_file_and_preserves_cross_file() {
    let (mut state, root) = fixture();
    assert!(apply_navigation(
        &mut state,
        NavigationKind::Definition,
        3,
        None,
        vec![target("a.rs", 2, 1)]
    ));
    assert_eq!(state.lsp_bridge.navigation_checkpoint().back_len(), 1);
    assert!(apply_navigation(
        &mut state,
        NavigationKind::Definition,
        3,
        None,
        vec![target("a.rs", 3, 1)]
    ));
    assert_eq!(state.lsp_bridge.navigation_checkpoint().back_len(), 1);
    assert!(apply_navigation(
        &mut state,
        NavigationKind::Definition,
        3,
        None,
        vec![target("b.rs", 1, 4)]
    ));
    assert!(apply_navigation(
        &mut state,
        NavigationKind::Definition,
        3,
        None,
        vec![target("c.rs", 1, 4)]
    ));
    assert_eq!(state.lsp_bridge.navigation_checkpoint().back_len(), 2);
    assert!(super::super::navigate_lsp_history(&mut state, true));
    assert!(
        state
            .controller
            .borrow()
            .active_display_path()
            .is_some_and(|path| path.ends_with("b.rs"))
    );
    assert!(super::super::navigate_lsp_history(&mut state, true));
    assert!(
        state
            .controller
            .borrow()
            .active_display_path()
            .is_some_and(|path| path.ends_with("a.rs"))
    );
    drop(state);
    let _ = std::fs::remove_dir_all(root);
}

/// Back navigation restores the saved vertical scroll line of the destination file.
#[test]
fn history_back_restores_saved_scroll_line() {
    let (mut state, root) = fixture();
    {
        let mut controller = state.controller.borrow_mut();
        controller.restore_lsp_scroll_line(4);
        assert_eq!(controller.active_view_state().scroll_line, 4);
    }
    assert!(apply_navigation(
        &mut state,
        NavigationKind::Definition,
        3,
        None,
        vec![target("b.rs", 1, 4)]
    ));
    assert!(super::super::navigate_lsp_history(&mut state, true));
    let controller = state.controller.borrow();
    assert!(
        controller
            .active_display_path()
            .is_some_and(|path| path.ends_with("a.rs"))
    );
    assert_eq!(controller.active_view_state().scroll_line, 4);
    drop(controller);
    drop(state);
    let _ = std::fs::remove_dir_all(root);
}

/// Escape cancels a pending definition lookup before its delayed indicator becomes visible.
#[test]
fn escape_cancels_pending_navigation_feedback() {
    let (mut state, root) = fixture();
    state.lsp_bridge.begin_navigation_feedback(
        NavigationKind::Definition,
        Some((120, 90)),
        Instant::now(),
    );
    assert!(state.lsp_bridge.navigation_feedback_pending());
    assert!(crate::workbench_app::input::routing::handle_escape(
        &mut state
    ));
    assert!(!state.lsp_bridge.navigation_feedback_pending());
    assert!(state.lsp_bridge.active_hover().is_none());
    drop(state);
    let _ = std::fs::remove_dir_all(root);
}
