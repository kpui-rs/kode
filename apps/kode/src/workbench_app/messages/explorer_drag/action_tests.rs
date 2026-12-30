// @author kongweiguang
#![deny(unsafe_code)]

//! Integration tests for Explorer copy-path toasts, terminal CWD handoff, and reveal errors.

use std::cell::RefCell;
use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::workspace::FileOpLifecycle;
use kpui::platform::PlatformCommand;
use kpui::prelude::WindowId;

use super::helpers::{apply_open_terminal_at, focus_terminal_from_explorer};
use super::reduce_explorer_action;
use crate::explorer::ops::ExplorerMenuAction;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::explorer_ops::{
    ExplorerMenuDispatch, ExplorerOpsController, resolve_display_rel_path,
};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-w48-explorer-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_state(root: &Path) -> WorkbenchState {
    let controller = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("wb: {e}"));
    let win_gen = NonZeroU32::new(1).unwrap_or_else(|| panic!("nonzero"));
    WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::new(1, win_gen))
}

fn run_menu_action(state: &mut WorkbenchState, target: &str, action: ExplorerMenuAction) {
    state.shell.w6.explorer_menu_target = Some(target.to_owned());
    reduce_explorer_action(state, action as u64).unwrap_or_else(|e| panic!("action: {e}"));
}

#[test]
fn copy_path_and_relative_path_emit_exact_payloads_and_success_toasts() {
    let ws = Scratch::new("copy-paths");
    let chain = "src/main/pkg/sub pkg";
    let file_rel = "src/main/pkg/sub pkg/模块.rs";
    fs::create_dir_all(ws.0.join(chain)).unwrap_or_else(|e| panic!("mkdir chain: {e}"));
    fs::write(ws.0.join(file_rel), "pub fn ok() {}\n").unwrap_or_else(|e| panic!("write: {e}"));

    let canonical_root = fs::canonicalize(&ws.0).unwrap_or_else(|e| panic!("canon root: {e}"));
    let expected_abs_file = kode_core::format_display_path(
        &fs::canonicalize(ws.0.join(file_rel)).unwrap_or_else(|e| panic!("canon file: {e}")),
    );
    let expected_abs_dir = kode_core::format_display_path(
        &fs::canonicalize(ws.0.join(chain)).unwrap_or_else(|e| panic!("canon dir: {e}")),
    );

    let mut state = make_state(&canonical_root);

    // Nested file: Copy Path (absolute) + Success toast.
    run_menu_action(&mut state, file_rel, ExplorerMenuAction::CopyPath);
    assert!(matches!(
        state.pending_commands.pop(),
        Some(PlatformCommand::SetClipboardText { text }) if text == expected_abs_file
    ));
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert_eq!(toasts.len(), 1);
    assert_eq!(toasts[0].severity, ToastSeverity::Success);
    let expected_toast = crate::workbench_app::i18n::tr_args(
        "explorer-copied-path",
        &[("path", kode_core::i18n::ArgValue::Str(&expected_abs_file))],
    );
    assert_eq!(state.shell.notice.as_deref(), Some(expected_toast.as_str()));
    assert!(!toasts[0].body.is_empty());

    // Nested file: Copy Relative Path (forward slashes) + Success toast.
    run_menu_action(&mut state, file_rel, ExplorerMenuAction::CopyRelativePath);
    assert!(matches!(
        state.pending_commands.pop(),
        Some(PlatformCommand::SetClipboardText { text }) if text == file_rel
    ));
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(toasts.iter().any(|t| {
        t.severity == ToastSeverity::Success && t.body.contains(file_rel)
    }));

    // Compacted single-child directory chain: Copy Path and Copy Relative Path.
    run_menu_action(&mut state, chain, ExplorerMenuAction::CopyPath);
    assert!(matches!(
        state.pending_commands.pop(),
        Some(PlatformCommand::SetClipboardText { text }) if text == expected_abs_dir
    ));
    run_menu_action(&mut state, chain, ExplorerMenuAction::CopyRelativePath);
    assert!(matches!(
        state.pending_commands.pop(),
        Some(PlatformCommand::SetClipboardText { text }) if text == chain
    ));

    // Fallback relative normalization converts Windows backslashes to forward slashes.
    assert_eq!(
        resolve_display_rel_path(Path::new(r"C:\repo"), r"src\main\pkg"),
        "src/main/pkg"
    );
}

#[test]
fn open_in_terminal_resolves_parent_for_file_exact_dir_for_folder_and_transfers_focus() {
    let ws = Scratch::new("open-terminal");
    let chain = "crates/core/nested dir";
    let file_rel = "crates/core/nested dir/lib.rs";
    fs::create_dir_all(ws.0.join(chain)).unwrap_or_else(|e| panic!("mkdir: {e}"));
    fs::write(ws.0.join(file_rel), "pub fn lib() {}\n").unwrap_or_else(|e| panic!("write: {e}"));

    let canonical_root = fs::canonicalize(&ws.0).unwrap_or_else(|e| panic!("canon root: {e}"));
    let expected_dir = PathBuf::from(kode_core::format_display_path(
        &fs::canonicalize(ws.0.join(chain)).unwrap_or_else(|e| panic!("canon dir: {e}")),
    ));
    let expected_root = PathBuf::from(kode_core::format_display_path(&canonical_root));
    let ops = FileOpLifecycle::new(canonical_root.clone());
    let win = WindowId::new(1, NonZeroU32::MIN);

    let mut ctrl = ExplorerOpsController::new(canonical_root.clone(), 1);
    // Right-click on nested file resolves its parent directory (never workspace root).
    ctrl.state_mut()
        .open_context_menu(file_rel, false, 1)
        .unwrap_or_else(|e| panic!("open menu: {e}"));
    assert_eq!(
        ctrl.execute_menu_action(&ops, win, ExplorerMenuAction::OpenInTerminal, 1)
            .unwrap_or_else(|e| panic!("open terminal file: {e}")),
        ExplorerMenuDispatch::OpenTerminalAt(expected_dir.clone())
    );
    // Right-click on compacted folder resolves that exact folder.
    ctrl.state_mut()
        .open_context_menu(chain, true, 1)
        .unwrap_or_else(|e| panic!("open menu: {e}"));
    assert_eq!(
        ctrl.execute_menu_action(&ops, win, ExplorerMenuAction::OpenInTerminal, 1)
            .unwrap_or_else(|e| panic!("open terminal dir: {e}")),
        ExplorerMenuDispatch::OpenTerminalAt(expected_dir)
    );
    // Right-click on root-level file resolves workspace root.
    fs::write(canonical_root.join("Cargo.toml"), "[package]\n")
        .unwrap_or_else(|e| panic!("write cargo: {e}"));
    ctrl.state_mut()
        .open_context_menu("Cargo.toml", false, 1)
        .unwrap_or_else(|e| panic!("open menu: {e}"));
    assert_eq!(
        ctrl.execute_menu_action(&ops, win, ExplorerMenuAction::OpenInTerminal, 1)
            .unwrap_or_else(|e| panic!("open terminal root file: {e}")),
        ExplorerMenuDispatch::OpenTerminalAt(expected_root)
    );

    // Focus transfer clears Explorer keyboard flags and activates the bottom Terminal panel.
    let mut state = make_state(&canonical_root);
    state.shell.w6.explorer_tree_focused = true;
    state.shell.w6.explorer_filter_focused = true;
    focus_terminal_from_explorer(&mut state);
    assert!(!state.shell.w6.explorer_tree_focused);
    assert!(!state.shell.w6.explorer_filter_focused);
    assert_eq!(state.shell.panel_focus, Some(PanelId::Terminal));
    assert_eq!(state.shell.active_input, ActiveInput::Terminal);
    assert!(state.shell.is_active(PanelId::Terminal));

    // Missing directory emits an Error toast instead of spawning in the wrong CWD.
    state.shell.w6.explorer_tree_focused = true;
    state.shell.active_input = ActiveInput::Editor;
    let missing = canonical_root.join("does-not-exist-dir");
    apply_open_terminal_at(&mut state, &missing);
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert_eq!(toasts.len(), 1);
    assert_eq!(toasts[0].severity, ToastSeverity::Error);
    assert_eq!(state.shell.active_input, ActiveInput::Editor);
    assert!(state.shell.w6.explorer_tree_focused);
}

#[test]
fn reveal_in_file_explorer_handles_spaces_unicode_and_missing_target_error_toast() {
    let ws = Scratch::new("reveal");
    let dir_rel = "folder with spaces/中文目录";
    let file_rel = "folder with spaces/中文目录/示例 file.rs";
    fs::create_dir_all(ws.0.join(dir_rel)).unwrap_or_else(|e| panic!("mkdir: {e}"));
    fs::write(ws.0.join(file_rel), "fn hi() {}\n").unwrap_or_else(|e| panic!("write: {e}"));

    let canonical_root = fs::canonicalize(&ws.0).unwrap_or_else(|e| panic!("canon root: {e}"));
    let expected_file = kode_core::format_display_path(
        &fs::canonicalize(ws.0.join(file_rel)).unwrap_or_else(|e| panic!("canon file: {e}")),
    );
    let expected_dir = kode_core::format_display_path(
        &fs::canonicalize(ws.0.join(dir_rel)).unwrap_or_else(|e| panic!("canon dir: {e}")),
    );

    let mut state = make_state(&canonical_root);
    run_menu_action(&mut state, file_rel, ExplorerMenuAction::RevealInFileManager);
    assert!(matches!(
        state.pending_commands.pop(),
        Some(PlatformCommand::RevealInFileManager { path, .. })
            if path == expected_file && !path.starts_with(r"\\?\")
    ));

    run_menu_action(&mut state, dir_rel, ExplorerMenuAction::RevealInFileManager);
    assert!(matches!(
        state.pending_commands.pop(),
        Some(PlatformCommand::RevealInFileManager { path, .. })
            if path == expected_dir && !path.starts_with(r"\\?\")
    ));

    // Missing file produces an Error toast instead of returning an unhandled reducer error.
    run_menu_action(
        &mut state,
        "folder with spaces/missing.rs",
        ExplorerMenuAction::RevealInFileManager,
    );
    assert!(state.pending_commands.is_empty());
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert_eq!(toasts.len(), 1);
    assert_eq!(toasts[0].severity, ToastSeverity::Error);
    assert!(toasts[0].body.contains("folder with spaces/missing.rs"));
}
