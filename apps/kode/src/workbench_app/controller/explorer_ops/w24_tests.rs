// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 24 tests for multi-select batch trash and non-colliding sibling Duplicate.

use std::fs;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::workspace::FileOpLifecycle;
use kpui::TrashOutcome;
use kpui::prelude::WindowId;

use super::{
    ExplorerBatchTrashOutcome, ExplorerMenuAction, ExplorerMenuDispatch, ExplorerOpError,
    ExplorerOpsController,
};
use crate::workbench_app::controller::KodeWorkbench;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempWs(PathBuf);

impl TempWs {
    fn new(tag: &str) -> Self {
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-w24-explorer-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(root)
    }
}

impl Drop for TempWs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_window() -> WindowId {
    WindowId::new(1, NonZeroU32::MIN)
}

#[test]
fn batch_trash_drains_all_selected_items_and_reports_unavailable_cleanly() {
    let ws = TempWs::new("batch-trash");
    fs::write(ws.0.join("a.rs"), "a").unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws.0.join("b.rs"), "b").unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws.0.join("c.rs"), "c").unwrap_or_else(|e| panic!("{e}"));
    let mut wb = KodeWorkbench::new(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    let ws_gen = wb.workspace_gen();
    let batch = vec!["a.rs".to_owned(), "b.rs".to_owned(), "c.rs".to_owned()];
    wb.explorer_ops_mut()
        .request_trash_batch(&batch, ws_gen)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut seen = Vec::new();
    let outcome = wb.attempt_explorer_trash_batch_with(ws_gen, |path| {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            seen.push(name.to_owned());
        }
        TrashOutcome::Trashed
    });
    assert_eq!(outcome, ExplorerBatchTrashOutcome::Trashed(batch.clone()));
    assert_eq!(seen, vec!["a.rs", "b.rs", "c.rs"]);
    assert!(wb.explorer_ops_mut().take_pending_trash_batch().is_empty());

    // Mid-batch Unavailable reports remaining count and leaves pending queue empty.
    wb.explorer_ops_mut()
        .request_trash_batch(&batch, ws_gen)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut calls = 0_usize;
    let partial = wb.attempt_explorer_trash_batch_with(ws_gen, |_| {
        calls += 1;
        if calls == 2 {
            TrashOutcome::Unavailable
        } else {
            TrashOutcome::Trashed
        }
    });
    assert_eq!(
        partial,
        ExplorerBatchTrashOutcome::Unavailable {
            trashed: vec!["a.rs".to_owned()],
            path: "b.rs".to_owned(),
            is_dir: false,
            remaining: 1,
        }
    );
    assert!(wb.explorer_ops_mut().take_pending_trash_batch().is_empty());
}

#[test]
fn duplicate_creates_non_colliding_sibling_copies_for_files_dotfiles_and_dirs() {
    let ws = TempWs::new("duplicate");
    let canonical = fs::canonicalize(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    fs::write(canonical.join("foo.rs"), "pub fn x() {}\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(canonical.join(".gitignore"), "/target\n").unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(canonical.join("v1.0/sub")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(canonical.join("v1.0/sub/item.txt"), "hi").unwrap_or_else(|e| panic!("{e}"));

    let mut ctrl = ExplorerOpsController::new(canonical.clone(), 1);
    let ops = FileOpLifecycle::new(canonical.clone());

    ctrl.state_mut()
        .open_context_menu("foo.rs", false, 1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        ctrl.execute_menu_action(&ops, test_window(), ExplorerMenuAction::Duplicate, 1)
            .unwrap_or_else(|e| panic!("{e}")),
        ExplorerMenuDispatch::Duplicated("foo_copy.rs".to_owned())
    );
    assert_eq!(
        fs::read_to_string(canonical.join("foo_copy.rs")).unwrap_or_else(|e| panic!("{e}")),
        "pub fn x() {}\n"
    );

    ctrl.state_mut()
        .open_context_menu("foo.rs", false, 1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        ctrl.execute_menu_action(&ops, test_window(), ExplorerMenuAction::Duplicate, 1)
            .unwrap_or_else(|e| panic!("{e}")),
        ExplorerMenuDispatch::Duplicated("foo_copy_2.rs".to_owned())
    );

    ctrl.state_mut()
        .open_context_menu(".gitignore", false, 1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        ctrl.execute_menu_action(&ops, test_window(), ExplorerMenuAction::Duplicate, 1)
            .unwrap_or_else(|e| panic!("{e}")),
        ExplorerMenuDispatch::Duplicated(".gitignore_copy".to_owned())
    );

    ctrl.state_mut()
        .open_context_menu("v1.0", true, 1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        ctrl.execute_menu_action(&ops, test_window(), ExplorerMenuAction::Duplicate, 1)
            .unwrap_or_else(|e| panic!("{e}")),
        ExplorerMenuDispatch::Duplicated("v1.0_copy".to_owned())
    );
    assert_eq!(
        fs::read_to_string(canonical.join("v1.0_copy/sub/item.txt"))
            .unwrap_or_else(|e| panic!("{e}")),
        "hi"
    );

    ctrl.state_mut()
        .open_context_menu("", true, 1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(
        ctrl.execute_menu_action(&ops, test_window(), ExplorerMenuAction::Duplicate, 1),
        Err(ExplorerOpError::RootProtected)
    ));
}

#[test]
fn duplicate_handles_dotless_files_env_and_nested_folder_collisions() {
    let ws = TempWs::new("duplicate-extra");
    let canonical = fs::canonicalize(&ws.0).unwrap_or_else(|e| panic!("{e}"));
    fs::write(canonical.join("Makefile"), "all:\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(canonical.join(".env"), "KEY=1\n").unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(canonical.join("utils/nested")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(canonical.join("utils/nested/mod.txt"), "u").unwrap_or_else(|e| panic!("{e}"));

    let mut ctrl = ExplorerOpsController::new(canonical.clone(), 1);
    let ops = FileOpLifecycle::new(canonical.clone());

    let mut dup = |path: &str, is_dir: bool| {
        ctrl.state_mut()
            .open_context_menu(path, is_dir, 1)
            .unwrap_or_else(|e| panic!("{e}"));
        ctrl.execute_menu_action(&ops, test_window(), ExplorerMenuAction::Duplicate, 1)
            .unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(dup("Makefile", false), ExplorerMenuDispatch::Duplicated("Makefile_copy".to_owned()));
    assert_eq!(dup("Makefile", false), ExplorerMenuDispatch::Duplicated("Makefile_copy_2".to_owned()));
    assert_eq!(dup(".env", false), ExplorerMenuDispatch::Duplicated(".env_copy".to_owned()));
    assert_eq!(dup("utils", true), ExplorerMenuDispatch::Duplicated("utils_copy".to_owned()));
    assert_eq!(dup("utils", true), ExplorerMenuDispatch::Duplicated("utils_copy_2".to_owned()));
    assert_eq!(
        fs::read_to_string(canonical.join("utils_copy_2/nested/mod.txt"))
            .unwrap_or_else(|e| panic!("{e}")),
        "u"
    );
}
