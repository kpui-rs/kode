// @author kongweiguang
#![cfg(test)]

//! Headless navigation cardinality and history regression tests.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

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
    for (name, text) in [
        ("a.rs", "fn origin() {}\n"),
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
